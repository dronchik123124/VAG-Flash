#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use std::time::Duration;

use support::{Reply, Server, sse_reply};
use vagflash_ai::{AiError, ApiKey, Client, ClientConfig, Finish, Message, Progress, Request};

const OK_BODY: &str = r#"{"id":"msg_1","type":"message","role":"assistant","model":"claude-haiku-5-5",
  "content":[{"type":"text","text":"OK"}],"stop_reason":"end_turn","stop_details":null,
  "usage":{"input_tokens":10,"output_tokens":2,"cache_read_input_tokens":4}}"#;

fn client(server: &Server) -> Client {
    Client::new(ClientConfig {
        base_url: server.url(),
        retry_base: Duration::from_millis(5),
        request_timeout: Duration::from_secs(5),
        stream_idle_timeout: Duration::from_secs(5),
        ..ClientConfig::default()
    })
    .unwrap()
}

fn key() -> ApiKey {
    ApiKey::new("sk-ant-test-key").unwrap()
}

fn request(model: &str) -> Request {
    Request::new(model, 64, vec![Message::user_text("hi")])
}

#[tokio::test]
async fn sends_version_key_and_body_and_reads_usage() {
    let server = Server::start(|_, _| Reply::json(200, OK_BODY)).await;
    let reply = client(&server)
        .create(&key(), &request("claude-haiku-5-5"))
        .await
        .unwrap();
    assert_eq!(reply.text(), "OK");
    assert_eq!(reply.finish, Finish::Complete);
    assert_eq!(reply.usage.output_tokens, 2);
    assert_eq!(reply.usage.cache_read_input_tokens, 4);
    let req = &server.requests()[0];
    assert_eq!(req.method, "POST");
    assert_eq!(req.path, "/v1/messages");
    assert_eq!(req.header("x-api-key"), Some("sk-ant-test-key"));
    assert_eq!(req.header("anthropic-version"), Some("2026-10-21"));
    assert_eq!(req.header("anthropic-beta"), None);
    let body = req.json();
    assert_eq!(body["model"], "claude-haiku-5-5");
    assert!(body.get("stream").is_none());
    assert!(body.get("temperature").is_none());
    assert!(body.get("fallbacks").is_none());
}

#[tokio::test]
async fn larger_models_get_the_server_side_fallback() {
    let server = Server::start(|_, _| Reply::json(200, OK_BODY)).await;
    client(&server)
        .create(&key(), &request("claude-sonnet-5-6"))
        .await
        .unwrap();
    let req = &server.requests()[0];
    assert_eq!(
        req.header("anthropic-beta"),
        Some("server-side-fallback-2026-07-01")
    );
    assert_eq!(req.json()["fallbacks"], "default");
}

async fn fails_once_with(reply: Reply) -> (AiError, usize) {
    let server = Server::start(move |_, _| reply.clone()).await;
    let err = client(&server)
        .create(&key(), &request("claude-haiku-5-5"))
        .await
        .unwrap_err();
    (err, server.requests().len())
}

#[tokio::test]
async fn client_errors_are_typed_and_never_retried() {
    let (err, hits) = fails_once_with(Reply::error(401, "authentication_error")).await;
    assert_eq!((err, hits), (AiError::InvalidKey, 1));
    let (err, hits) = fails_once_with(Reply::error(403, "permission_error")).await;
    assert_eq!((err, hits), (AiError::Permission, 1));
    let (err, hits) = fails_once_with(Reply::error(400, "invalid_request_error")).await;
    assert_eq!(
        (err, hits),
        (
            AiError::BadRequest {
                message: "m".into()
            },
            1
        )
    );
    let (err, hits) =
        fails_once_with(Reply::error(429, "rate_limit_error").header("retry-after", "17")).await;
    assert_eq!(
        (err, hits),
        (
            AiError::RateLimited {
                retry_after: Some(Duration::from_secs(17))
            },
            1
        )
    );
}

#[tokio::test]
async fn overload_and_server_errors_are_retried_three_times() {
    let (err, hits) = fails_once_with(Reply::error(529, "overloaded_error")).await;
    assert_eq!((err, hits), (AiError::Overloaded, 4));
    let (err, hits) = fails_once_with(Reply::error(503, "api_error")).await;
    assert_eq!((err, hits), (AiError::Server { status: 503 }, 4));
}

#[tokio::test]
async fn a_retry_that_succeeds_returns_the_reply() {
    let server = Server::start(|_, n| {
        if n < 2 {
            Reply::error(529, "overloaded_error").header("retry-after", "0")
        } else {
            Reply::json(200, OK_BODY)
        }
    })
    .await;
    let reply = client(&server)
        .create(&key(), &request("claude-haiku-5-5"))
        .await
        .unwrap();
    assert_eq!(reply.text(), "OK");
    assert_eq!(server.requests().len(), 3);
}

#[tokio::test]
async fn slow_answers_time_out() {
    let server = Server::start(|_, _| {
        let mut reply = Reply::json(200, OK_BODY);
        reply.pieces.insert(0, Vec::new());
        reply.delay = Duration::from_millis(400);
        reply
    })
    .await;
    let client = Client::new(ClientConfig {
        base_url: server.url(),
        request_timeout: Duration::from_millis(200),
        max_retries: 0,
        ..ClientConfig::default()
    })
    .unwrap();
    let err = client
        .create(&key(), &request("claude-haiku-5-5"))
        .await
        .unwrap_err();
    assert_eq!(err, AiError::Timeout);
}

#[tokio::test]
async fn stream_split_into_tiny_pieces_is_put_back_together() {
    // Ukrainian text: 3-byte pieces cut through two-byte characters.
    let text = "Магнітола готова. Вставте SD-карту.";
    let sse = sse_reply(text, "end_turn");
    let server = Server::start(move |_, _| Reply::sse(&sse, 3)).await;
    let mut seen = String::new();
    let reply = client(&server)
        .stream(&key(), &request("claude-haiku-5-5"), |p| {
            if let Progress::Text(t) = p {
                seen.push_str(&t);
            }
        })
        .await
        .unwrap();
    assert_eq!(seen, text);
    assert_eq!(reply.text(), text);
    assert_eq!(reply.finish, Finish::Complete);
    assert_eq!(reply.usage.output_tokens, 25);
    // The thinking block is kept for the next turn.
    assert_eq!(reply.content[0]["type"], "thinking");
    assert_eq!(reply.content[0]["signature"], "c2ln");
    assert_eq!(server.requests()[0].json()["stream"], true);
}

#[tokio::test]
async fn refusal_in_a_stream_is_reported_with_its_category() {
    let sse = sse_reply("", "refusal");
    let server = Server::start(move |_, _| Reply::sse(&sse, 64)).await;
    let reply = client(&server)
        .stream(&key(), &request("claude-haiku-5-5"), |_| {})
        .await
        .unwrap();
    assert_eq!(
        reply.finish,
        Finish::Refused {
            category: Some("cyber".into()),
            explanation: None
        }
    );
}

#[tokio::test]
async fn max_tokens_in_a_stream_is_truncated() {
    let sse = sse_reply("partial", "max_tokens");
    let server = Server::start(move |_, _| Reply::sse(&sse, 50)).await;
    let reply = client(&server)
        .stream(&key(), &request("claude-haiku-5-5"), |_| {})
        .await
        .unwrap();
    assert_eq!(reply.finish, Finish::Truncated);
    assert_eq!(reply.text(), "partial");
}

#[tokio::test]
async fn error_event_mid_stream_and_dropped_connection() {
    let body = "event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"model\":\"m\",\"usage\":{}}}\n\nevent: error\ndata: {\"type\":\"error\",\"error\":{\"type\":\"overloaded_error\",\"message\":\"Overloaded\"}}\n\n";
    let server = Server::start(move |_, _| Reply::sse(body, 20)).await;
    let err = client(&server)
        .stream(&key(), &request("claude-haiku-5-5"), |_| {})
        .await
        .unwrap_err();
    assert_eq!(err, AiError::Overloaded);

    let cut = sse_reply("never finished", "end_turn");
    let cut = cut[..cut.len() / 2].to_owned();
    let server = Server::start(move |_, _| Reply::sse(&cut, 40)).await;
    let err = client(&server)
        .stream(&key(), &request("claude-haiku-5-5"), |_| {})
        .await
        .unwrap_err();
    assert_eq!(err.code(), "ai_network");
}

#[tokio::test]
async fn stream_http_errors_are_retried_like_plain_calls() {
    let sse = sse_reply("fine", "end_turn");
    let server = Server::start(move |_, n| {
        if n == 0 {
            Reply::error(500, "api_error")
        } else {
            Reply::sse(&sse, 64)
        }
    })
    .await;
    let reply = client(&server)
        .stream(&key(), &request("claude-haiku-5-5"), |_| {})
        .await
        .unwrap();
    assert_eq!(reply.text(), "fine");
    assert_eq!(server.requests().len(), 2);
}

#[tokio::test]
async fn model_check_uses_the_models_endpoint() {
    let server = Server::start(|req, _| {
        if req.path == "/v1/models/claude-haiku-5-5" {
            Reply::json(200, r#"{"id":"claude-haiku-5-5","type":"model"}"#)
        } else {
            Reply::error(404, "not_found_error")
        }
    })
    .await;
    let c = client(&server);
    c.check_model(&key(), "claude-haiku-5-5").await.unwrap();
    let err = c.check_model(&key(), "nope").await.unwrap_err();
    assert_eq!(err.code(), "ai_not_found");
    assert_eq!(server.requests()[0].method, "GET");
}
