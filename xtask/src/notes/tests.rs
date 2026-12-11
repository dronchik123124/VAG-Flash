use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

use serde_json::json;

use super::*;

const PAGE: &str = include_str!("../../tests/fixtures/notes/driver_top.html");

#[derive(Debug, Clone)]
struct Hit {
    path: String,
    user_agent: String,
    body: String,
}

/// One-request-per-connection HTTP server for robots.txt, the page and the
/// Messages API.
struct Server {
    base: String,
    hits: Arc<Mutex<Vec<Hit>>>,
}

impl Server {
    fn start(robots: Option<&'static str>, model_text: fn(&str) -> String) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let hits = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&hits);
        let model_text = model_text(&base);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { return };
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                let path = line.split(' ').nth(1).unwrap_or("").to_owned();
                let mut length = 0;
                let mut user_agent = String::new();
                loop {
                    let mut header = String::new();
                    reader.read_line(&mut header).unwrap();
                    if header.trim().is_empty() {
                        break;
                    }
                    let (name, value) = header.split_once(':').unwrap();
                    match name.to_ascii_lowercase().as_str() {
                        "content-length" => length = value.trim().parse().unwrap(),
                        "user-agent" => user_agent = value.trim().to_owned(),
                        _ => {}
                    }
                }
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                log.lock().unwrap().push(Hit {
                    path: path.clone(),
                    user_agent,
                    body: String::from_utf8(body).unwrap(),
                });
                let (status, kind, body) = match path.as_str() {
                    "/robots.txt" => match robots {
                        Some(text) => ("200 OK", "text/plain", text.to_owned()),
                        None => ("404 Not Found", "text/plain", String::new()),
                    },
                    "/exp/1/" => ("200 OK", "text/html; charset=UTF-8", PAGE.to_owned()),
                    "/v1/messages" => (
                        "200 OK",
                        "application/json",
                        json!({
                            "id": "msg_1", "type": "message", "role": "assistant",
                            "model": "claude-haiku-5-5",
                            "content": [{ "type": "text", "text": model_text }],
                            "stop_reason": "end_turn", "stop_details": null,
                            "usage": { "input_tokens": 900, "output_tokens": 120 }
                        })
                        .to_string(),
                    ),
                    _ => ("404 Not Found", "text/plain", String::new()),
                };
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        Self { base, hits }
    }

    fn hits(&self) -> Vec<Hit> {
        self.hits.lock().unwrap().clone()
    }
}

fn catalog(base: &str, robots_allowed: bool, access: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let sources = format!(
        "- id: driver_top\n  name: \"driver.top\"\n  url: \"{base}/exp/9/\"\n  kind: community\n  \
         access: {access}\n  status: up\n  checked: 2026-12-11\n  robots_allowed: {robots_allowed}\n"
    );
    std::fs::write(dir.path().join("sources.yaml"), sources).unwrap();
    dir
}

fn args(base: &str) -> DraftArgs {
    DraftArgs {
        url: format!("{base}/exp/1/#comments"),
        applies_to: "MHI2_ER_*".to_owned(),
        id: Some("synthetic_update".to_owned()),
        model: "claude-haiku-5-5".to_owned(),
        delay: 0,
        force: false,
        api_base: base.to_owned(),
    }
}

fn key() -> ApiKey {
    ApiKey::new("sk-ant-test").unwrap()
}

fn answer(base: &str) -> String {
    json!({ "points": [
        { "en": "One user reports an empty Bluetooth list after the update; pairing again fixed it.",
          "uk": "Один користувач повідомляє про порожній список Bluetooth після оновлення; повторне сполучення це виправило.",
          "source": format!("{base}/exp/1/#comment-102") },
        { "en": "Not from this page.", "uk": "Не з цієї сторінки.", "source": "https://example.org/t/1" }
    ]})
    .to_string()
}

const ALLOW_ALL: Option<&str> = Some("User-agent: *\nAllow: /\n");

#[test]
fn writes_a_draft_from_a_recorded_page() {
    let server = Server::start(ALLOW_ALL, answer);
    let dir = catalog(&server.base, true, "auto");
    let drafted = draft(&args(&server.base), &key(), dir.path(), "2026-12-11").unwrap();

    assert_eq!(drafted.points, 1);
    assert_eq!((drafted.input_tokens, drafted.output_tokens), (900, 120));
    assert!(drafted.warnings.is_empty(), "{:?}", drafted.warnings);
    let path = drafted.path.unwrap();
    assert_eq!(path, dir.path().join("notes/drafts/synthetic_update.yaml"));
    let yaml = std::fs::read_to_string(&path).unwrap();
    assert!(yaml.starts_with(&format!("# Draft from {}/exp/1/\n", server.base)));
    let body: String = yaml
        .lines()
        .filter(|l| !l.starts_with('#'))
        .collect::<Vec<_>>()
        .join("\n");
    let note: Note = serde_yaml_ng::from_str(&body).unwrap();
    assert_eq!(note.applies_to.trains, ["MHI2_ER_*"]);
    assert_eq!(note.checked, Date::parse("2026-12-11").unwrap());
    assert_eq!(
        note.points[0].source,
        format!("{}/exp/1/#comment-102", server.base)
    );
    assert!(note.reviewed_by.is_none());

    // The draft never reaches the catalog.
    assert!(compile::load(dir.path()).content.notes.is_empty());

    let hits = server.hits();
    let paths: Vec<&str> = hits.iter().map(|h| h.path.as_str()).collect();
    assert_eq!(paths, ["/robots.txt", "/exp/1/", "/v1/messages"]);
    assert!(
        hits.iter()
            .all(|h| h.user_agent.starts_with("VAG-FIX-notes/"))
    );
    let sent = &hits[2].body;
    assert!(sent.contains(
        "[#comment-102, 13 May 2024, by the post author] [user], pairing again fixed it"
    ));
    for private in ["AuthorName", "CommenterOne", "CommenterTwo", "Kyiv"] {
        assert!(!sent.contains(private), "{private} was sent");
    }
}

#[test]
fn an_existing_draft_is_kept_without_force() {
    let server = Server::start(ALLOW_ALL, answer);
    let dir = catalog(&server.base, true, "auto");
    draft(&args(&server.base), &key(), dir.path(), "2026-12-11").unwrap();
    let error = draft(&args(&server.base), &key(), dir.path(), "2026-12-11").unwrap_err();
    assert!(error.to_string().contains("--force"), "{error}");
    let mut forced = args(&server.base);
    forced.force = true;
    draft(&forced, &key(), dir.path(), "2026-12-11").unwrap();
}

#[test]
fn nothing_is_written_when_the_page_has_nothing() {
    let server = Server::start(ALLOW_ALL, |_| json!({ "points": [] }).to_string());
    let dir = catalog(&server.base, true, "auto");
    let drafted = draft(&args(&server.base), &key(), dir.path(), "2026-12-11").unwrap();
    assert!(drafted.path.is_none());
    assert!(!dir.path().join("notes/drafts").exists());
}

#[test]
fn a_missing_robots_txt_allows_the_page() {
    let server = Server::start(None, answer);
    let dir = catalog(&server.base, true, "auto");
    assert!(draft(&args(&server.base), &key(), dir.path(), "2026-12-11").is_ok());
}

fn refused(
    robots: Option<&'static str>,
    robots_allowed: bool,
    access: &str,
    url: Option<&str>,
) -> (String, Vec<String>) {
    let server = Server::start(robots, answer);
    let dir = catalog(&server.base, robots_allowed, access);
    let mut args = args(&server.base);
    if let Some(url) = url {
        args.url = url.replace("{base}", &server.base);
    }
    let error = draft(&args, &key(), dir.path(), "2026-12-11").unwrap_err();
    assert!(!dir.path().join("notes/drafts").exists());
    let paths = server.hits().into_iter().map(|h| h.path).collect();
    (error.to_string(), paths)
}

#[test]
fn robots_txt_and_content_signals_stop_before_the_page() {
    let (error, hits) = refused(Some("User-agent: *\nDisallow: /exp/\n"), true, "auto", None);
    assert!(error.contains("disallows /exp/1/"), "{error}");
    assert_eq!(hits, ["/robots.txt"]);

    let signal = Some("User-agent: *\nContent-Signal: search=yes, ai-input=no\nAllow: /\n");
    let (error, hits) = refused(signal, true, "auto", None);
    assert!(error.contains("ai-input=no"), "{error}");
    assert_eq!(hits, ["/robots.txt"]);
}

#[test]
fn sources_the_catalog_does_not_allow_are_never_fetched() {
    let (error, hits) = refused(ALLOW_ALL, false, "auto", None);
    assert!(error.contains("robots_allowed: false"), "{error}");
    assert!(hits.is_empty());

    let (error, hits) = refused(ALLOW_ALL, true, "browser", None);
    assert!(error.contains("access: auto"), "{error}");
    assert!(hits.is_empty());

    let (error, hits) = refused(
        ALLOW_ALL,
        true,
        "auto",
        Some("https://not-in-catalog.example/t/1"),
    );
    assert!(error.contains("not under any source"), "{error}");
    assert!(hits.is_empty());
}

#[test]
fn applies_to_takes_a_family_or_a_train_pattern() {
    let content = Content::default();
    assert!(applies_to(&content, "mib2_high").is_err());
    assert_eq!(
        applies_to(&content, "MST2_EU_*").unwrap().trains,
        ["MST2_EU_*"]
    );
    assert!(applies_to(&content, "MHI2 ER").is_err());
}

#[test]
fn ids_come_from_the_url() {
    let url = Url::parse("https://www.driver.top/exp/470587/?x=1").unwrap();
    assert_eq!(id_from_url(&url), "driver_top_exp_470587");
}

#[test]
fn sources_match_by_longest_prefix_then_community_host() {
    let source = |id: &str, url: &str, kind: SourceKind| Source {
        id: id.to_owned(),
        name: id.to_owned(),
        url: url.to_owned(),
        kind,
        access: SourceAccess::Auto,
        status: vagflash_catalog::types::SourceStatus::Up,
        checked: Date::parse("2026-12-11").unwrap(),
        robots_allowed: true,
        notes: None,
    };
    let sources = [
        source(
            "forum",
            "https://www.forum.example/forums/",
            SourceKind::Community,
        ),
        source("repo_a", "https://github.com/a/one", SourceKind::Toolbox),
        source(
            "repo_a_wiki",
            "https://github.com/a/one/wiki",
            SourceKind::Toolbox,
        ),
        source("post", "https://blog.example/exp/1/", SourceKind::Community),
    ];
    let find = |url: &str| find_source(&sources, &Url::parse(url).unwrap()).map(|s| s.id.clone());
    assert_eq!(
        find("https://forum.example/forums/threads/1/").unwrap(),
        "forum"
    );
    assert_eq!(
        find("https://github.com/a/one/wiki/Page").unwrap(),
        "repo_a_wiki"
    );
    assert_eq!(find("https://blog.example/blog/2/").unwrap(), "post");
    assert!(find("https://github.com/b/other").is_err());
}
