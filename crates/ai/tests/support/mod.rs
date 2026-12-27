//! A tiny HTTP/1.1 server standing in for the Messages API. Each reply is
//! chosen by the test and may be sent in pieces, to split SSE events and
//! UTF-8 characters across reads.

#![allow(dead_code)]

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

#[derive(Debug, Clone)]
pub struct Req {
    pub method: String,
    pub path: String,
    pub headers: HashMap<String, String>,
    pub body: Vec<u8>,
}

impl Req {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).map(String::as_str)
    }

    pub fn json(&self) -> serde_json::Value {
        serde_json::from_slice(&self.body).unwrap()
    }
}

#[derive(Debug, Clone, Default)]
pub struct Reply {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    /// Written one after another with `delay` in between.
    pub pieces: Vec<Vec<u8>>,
    pub delay: Duration,
}

impl Reply {
    pub fn json(status: u16, body: &str) -> Self {
        Self {
            status,
            headers: vec![("content-type".into(), "application/json".into())],
            pieces: vec![body.as_bytes().to_vec()],
            delay: Duration::ZERO,
        }
    }

    pub fn error(status: u16, kind: &str) -> Self {
        Self::json(
            status,
            &format!(r#"{{"type":"error","error":{{"type":"{kind}","message":"m"}}}}"#),
        )
    }

    pub fn header(mut self, name: &str, value: &str) -> Self {
        self.headers.push((name.into(), value.into()));
        self
    }

    /// `body` cut every `size` bytes, ignoring character boundaries.
    pub fn sse(body: &str, size: usize) -> Self {
        Self {
            status: 200,
            headers: vec![("content-type".into(), "text/event-stream".into())],
            pieces: body.as_bytes().chunks(size).map(<[u8]>::to_vec).collect(),
            delay: Duration::from_millis(2),
        }
    }
}

type Handler = dyn Fn(&Req, usize) -> Reply + Send + Sync;

pub struct Server {
    pub addr: SocketAddr,
    requests: Arc<Mutex<Vec<Req>>>,
}

impl Server {
    pub async fn start(handler: impl Fn(&Req, usize) -> Reply + Send + Sync + 'static) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let handler: Arc<Handler> = Arc::new(handler);
        let requests = Arc::new(Mutex::new(Vec::new()));
        let seen = requests.clone();
        tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else {
                    return;
                };
                let handler = handler.clone();
                let seen = seen.clone();
                tokio::spawn(async move {
                    let Some(req) = read_request(&mut stream).await else {
                        return;
                    };
                    let n = {
                        let mut list = seen.lock().unwrap();
                        list.push(req.clone());
                        list.len() - 1
                    };
                    let reply = handler(&req, n);
                    let mut head = format!("HTTP/1.1 {} X\r\nconnection: close\r\n", reply.status);
                    for (k, v) in &reply.headers {
                        head.push_str(&format!("{k}: {v}\r\n"));
                    }
                    head.push_str("\r\n");
                    if stream.write_all(head.as_bytes()).await.is_err() {
                        return;
                    }
                    for piece in &reply.pieces {
                        if stream.write_all(piece).await.is_err() {
                            return;
                        }
                        let _ = stream.flush().await;
                        if !reply.delay.is_zero() {
                            tokio::time::sleep(reply.delay).await;
                        }
                    }
                    let _ = stream.shutdown().await;
                });
            }
        });
        Self { addr, requests }
    }

    pub fn url(&self) -> String {
        format!("http://{}", self.addr)
    }

    pub fn requests(&self) -> Vec<Req> {
        self.requests.lock().unwrap().clone()
    }
}

async fn read_request(stream: &mut tokio::net::TcpStream) -> Option<Req> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    let head_end = loop {
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos + 4;
        }
        let n = stream.read(&mut chunk).await.ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&chunk[..n]);
    };
    let text = String::from_utf8_lossy(&buf[..head_end]).into_owned();
    let mut lines = text.lines();
    let mut first = lines.next()?.split_whitespace();
    let method = first.next()?.to_owned();
    let path = first.next()?.to_owned();
    let headers: HashMap<String, String> = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_owned()))
        .collect();
    let len: usize = headers
        .get("content-length")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let mut body = buf[head_end..].to_vec();
    while body.len() < len {
        let n = stream.read(&mut chunk).await.ok()?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&chunk[..n]);
    }
    Some(Req {
        method,
        path,
        headers,
        body,
    })
}

/// SSE text for a reply with one thinking block and the given text, sent
/// in three deltas.
pub fn sse_reply(text: &str, stop_reason: &str) -> String {
    let parts: Vec<String> = {
        let chars: Vec<char> = text.chars().collect();
        let third = chars.len().div_ceil(3).max(1);
        chars.chunks(third).map(|c| c.iter().collect()).collect()
    };
    let mut out = String::new();
    let mut event = |name: &str, data: serde_json::Value| {
        out.push_str(&format!("event: {name}\ndata: {data}\n\n"));
    };
    event(
        "message_start",
        serde_json::json!({"type":"message_start","message":{"id":"msg_1","model":"claude-haiku-5-5","usage":{"input_tokens":40,"output_tokens":1}}}),
    );
    event("ping", serde_json::json!({"type":"ping"}));
    event(
        "content_block_start",
        serde_json::json!({"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":""}}),
    );
    event(
        "content_block_delta",
        serde_json::json!({"type":"content_block_delta","index":0,"delta":{"type":"signature_delta","signature":"c2ln"}}),
    );
    event(
        "content_block_stop",
        serde_json::json!({"type":"content_block_stop","index":0}),
    );
    event(
        "content_block_start",
        serde_json::json!({"type":"content_block_start","index":1,"content_block":{"type":"text","text":""}}),
    );
    for part in parts {
        event(
            "content_block_delta",
            serde_json::json!({"type":"content_block_delta","index":1,"delta":{"type":"text_delta","text":part}}),
        );
    }
    event(
        "content_block_stop",
        serde_json::json!({"type":"content_block_stop","index":1}),
    );
    let details = if stop_reason == "refusal" {
        serde_json::json!({"type":"refusal","category":"cyber","explanation":null})
    } else {
        serde_json::Value::Null
    };
    event(
        "message_delta",
        serde_json::json!({"type":"message_delta","delta":{"stop_reason":stop_reason,"stop_details":details},"usage":{"output_tokens":25}}),
    );
    event("message_stop", serde_json::json!({"type":"message_stop"}));
    out
}

/// SSE text for a reply that says `text` and then calls tools, given as
/// `(id, name, arguments as JSON)`.
pub fn sse_tools(text: &str, calls: &[(&str, &str, &str)]) -> String {
    let mut out = String::new();
    let mut event = |name: &str, data: serde_json::Value| {
        out.push_str(&format!("event: {name}\ndata: {data}\n\n"));
    };
    event(
        "message_start",
        serde_json::json!({"type":"message_start","message":{"id":"msg_1","model":"claude-haiku-5-5","usage":{"input_tokens":40,"output_tokens":1}}}),
    );
    event(
        "content_block_start",
        serde_json::json!({"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}),
    );
    event(
        "content_block_delta",
        serde_json::json!({"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":text}}),
    );
    event(
        "content_block_stop",
        serde_json::json!({"type":"content_block_stop","index":0}),
    );
    for (i, (id, name, input)) in calls.iter().enumerate() {
        let index = i + 1;
        event(
            "content_block_start",
            serde_json::json!({"type":"content_block_start","index":index,"content_block":{"type":"tool_use","id":id,"name":name,"input":{}}}),
        );
        let (a, b) = input.split_at(input.len() / 2);
        for part in [a, b] {
            event(
                "content_block_delta",
                serde_json::json!({"type":"content_block_delta","index":index,"delta":{"type":"input_json_delta","partial_json":part}}),
            );
        }
        event(
            "content_block_stop",
            serde_json::json!({"type":"content_block_stop","index":index}),
        );
    }
    event(
        "message_delta",
        serde_json::json!({"type":"message_delta","delta":{"stop_reason":"tool_use"},"usage":{"output_tokens":25}}),
    );
    event("message_stop", serde_json::json!({"type":"message_stop"}));
    out
}

/// SSE text for a reply made of whole blocks, as server tools send them.
pub fn sse_blocks(blocks: &[serde_json::Value], stop_reason: &str) -> String {
    let mut events = vec![serde_json::json!({
        "type": "message_start",
        "message": { "id": "msg_1", "model": "claude-haiku-5-5", "usage": { "input_tokens": 40, "output_tokens": 1 } }
    })];
    for (index, block) in blocks.iter().enumerate() {
        events.push(serde_json::json!({
            "type": "content_block_start", "index": index, "content_block": block
        }));
        events.push(serde_json::json!({ "type": "content_block_stop", "index": index }));
    }
    events.push(serde_json::json!({
        "type": "message_delta", "delta": { "stop_reason": stop_reason }, "usage": { "output_tokens": 25 }
    }));
    events.push(serde_json::json!({ "type": "message_stop" }));
    events
        .iter()
        .map(|e| format!("event: {}\ndata: {e}\n\n", e["type"].as_str().unwrap()))
        .collect()
}
