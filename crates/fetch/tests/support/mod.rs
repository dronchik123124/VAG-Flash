//! A tiny HTTP/1.1 server whose every reply is chosen by the test, so
//! faults like a connection dropped mid-body can be produced on purpose.

// Each test binary uses a different subset.
#![allow(dead_code)]

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

#[derive(Debug, Clone)]
pub struct Req {
    /// Path and query, as in the request line.
    pub path: String,
    pub headers: HashMap<String, String>,
}

impl Req {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).map(String::as_str)
    }
}

#[derive(Debug, Clone, Default)]
pub struct Reply {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    /// Send only this many body bytes, then close the connection.
    pub cut_after: Option<usize>,
    /// Content-Length to announce instead of the body length.
    pub declared_len: Option<u64>,
    /// Pause between 16 KiB body chunks.
    pub chunk_delay: Option<Duration>,
}

impl Reply {
    pub fn status(status: u16) -> Self {
        Self {
            status,
            ..Self::default()
        }
    }

    pub fn header(mut self, name: &str, value: impl ToString) -> Self {
        self.headers.push((name.to_owned(), value.to_string()));
        self
    }

    pub fn cut(mut self, after: usize) -> Self {
        self.cut_after = Some(after);
        self
    }
}

/// Serves `data` with standard range semantics. `etag` is sent and checked
/// against `If-Range`; `ranges` false makes the server ignore `Range`.
pub fn serve_file(req: &Req, data: &[u8], etag: &str, ranges: bool) -> Reply {
    let len = data.len() as u64;
    let if_range_ok = req.header("if-range").is_none_or(|v| v == etag);
    let range = req
        .header("range")
        .and_then(|r| r.strip_prefix("bytes="))
        .and_then(|r| r.strip_suffix('-'))
        .and_then(|r| r.parse::<u64>().ok());
    match range {
        Some(start) if ranges && if_range_ok => {
            if start >= len {
                return Reply::status(416)
                    .header("content-range", format!("bytes */{len}"))
                    .header("etag", etag);
            }
            Reply {
                body: data[start as usize..].to_vec(),
                ..Reply::status(206)
                    .header("content-range", format!("bytes {start}-{}/{len}", len - 1))
                    .header("etag", etag)
                    .header("accept-ranges", "bytes")
            }
        }
        _ => Reply {
            body: data.to_vec(),
            ..Reply::status(200).header("etag", etag)
        },
    }
}

type Handler = dyn Fn(&Req, usize) -> Reply + Send + Sync;

pub struct Server {
    pub addr: SocketAddr,
    hits: Arc<AtomicUsize>,
    requests: Arc<Mutex<Vec<Req>>>,
    max_in_flight: Arc<AtomicUsize>,
}

impl Server {
    /// `handler` gets the request and its 0-based number.
    pub async fn start(handler: impl Fn(&Req, usize) -> Reply + Send + Sync + 'static) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let handler: Arc<Handler> = Arc::new(handler);
        let hits = Arc::new(AtomicUsize::new(0));
        let requests = Arc::new(Mutex::new(Vec::new()));
        let in_flight = Arc::new(AtomicUsize::new(0));
        let max_in_flight = Arc::new(AtomicUsize::new(0));
        let server = Self {
            addr,
            hits: hits.clone(),
            requests: requests.clone(),
            max_in_flight: max_in_flight.clone(),
        };
        tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else {
                    return;
                };
                let handler = handler.clone();
                let hits = hits.clone();
                let requests = requests.clone();
                let in_flight = in_flight.clone();
                let max_in_flight = max_in_flight.clone();
                tokio::spawn(async move {
                    let Some(req) = read_request(&mut stream).await else {
                        return;
                    };
                    let n = hits.fetch_add(1, Ordering::SeqCst);
                    requests.lock().unwrap().push(req.clone());
                    let now = in_flight.fetch_add(1, Ordering::SeqCst) + 1;
                    max_in_flight.fetch_max(now, Ordering::SeqCst);
                    let reply = handler(&req, n);
                    let done = || {
                        in_flight.fetch_sub(1, Ordering::SeqCst);
                    };
                    let _ = write_reply(&mut stream, &reply, done).await;
                });
            }
        });
        server
    }

    pub fn url(&self, path: &str) -> String {
        format!("http://{}{path}", self.addr)
    }

    pub fn hits(&self) -> usize {
        self.hits.load(Ordering::SeqCst)
    }

    pub fn requests(&self) -> Vec<Req> {
        self.requests.lock().unwrap().clone()
    }

    pub fn max_in_flight(&self) -> usize {
        self.max_in_flight.load(Ordering::SeqCst)
    }
}

async fn read_request(stream: &mut tokio::net::TcpStream) -> Option<Req> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 1024];
    while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
        let n = stream.read(&mut chunk).await.ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&chunk[..n]);
    }
    let text = String::from_utf8_lossy(&buf);
    let path = text
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .unwrap_or("/")
        .to_owned();
    let headers = text
        .lines()
        .skip(1)
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_owned()))
        .collect();
    Some(Req { path, headers })
}

/// `before_last` runs before the last body bytes go out, so the client
/// cannot finish before the server stops counting the request as in flight.
async fn write_reply(
    stream: &mut tokio::net::TcpStream,
    reply: &Reply,
    before_last: impl FnOnce(),
) -> std::io::Result<()> {
    let mut head = format!("HTTP/1.1 {} X\r\n", reply.status);
    for (k, v) in &reply.headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    let len = reply.declared_len.unwrap_or(reply.body.len() as u64);
    head.push_str(&format!(
        "content-length: {len}\r\nconnection: close\r\n\r\n"
    ));
    stream.write_all(head.as_bytes()).await?;
    let body = &reply.body[..reply
        .cut_after
        .unwrap_or(reply.body.len())
        .min(reply.body.len())];
    let mut pieces = body.chunks(16 * 1024).peekable();
    let mut before_last = Some(before_last);
    while let Some(piece) = pieces.next() {
        if pieces.peek().is_none()
            && let Some(f) = before_last.take()
        {
            f();
        }
        stream.write_all(piece).await?;
        stream.flush().await?;
        if pieces.peek().is_some()
            && let Some(delay) = reply.chunk_delay
        {
            tokio::time::sleep(delay).await;
        }
    }
    if let Some(f) = before_last.take() {
        f();
    }
    stream.flush().await?;
    stream.shutdown().await
}
