//! A recipe conversation and an error explanation against a mock Messages API.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use std::time::Duration;

use support::{Reply, Server, sse_reply};
use vagflash_ai::{ApiKey, Client, ClientConfig, Finish, assistant, explain};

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

const CONTEXT: &str = r#"{"recipe":{"steps":[{"title":"Insert the card in SD1","sources":["https://example.org/guide"]}]}}"#;

#[tokio::test]
async fn a_recipe_conversation_keeps_good_turns_and_drops_refused_ones() {
    let server = Server::start(|_, n| match n {
        0 => Reply::sse(
            &sse_reply("Use SD1 ([guide](https://example.org/guide)).", "end_turn"),
            7,
        ),
        1 => Reply::sse(&sse_reply("", "refusal"), 64),
        _ => Reply::sse(&sse_reply("It takes about an hour.", "end_turn"), 64),
    })
    .await;
    let client = client(&server);
    let mut chat =
        assistant::Conversation::new(assistant::PROMPT, "claude-haiku-5-5", CONTEXT.to_owned());

    let first = "Which slot? My VIN is SAMPLEVN000000002";
    let mut streamed = String::new();
    let reply = client
        .stream(&key(), &chat.request(first), |t| streamed.push_str(t))
        .await
        .unwrap();
    assert_eq!(streamed, "Use SD1 ([guide](https://example.org/guide)).");
    assert!(chat.record(first, &reply));

    let reply = client
        .stream(&key(), &chat.request("Refused question 42"), |_| {})
        .await
        .unwrap();
    assert!(matches!(reply.finish, Finish::Refused { .. }));
    assert!(!chat.record("Refused question 42", &reply));

    let reply = client
        .stream(&key(), &chat.request("How long?"), |_| {})
        .await
        .unwrap();
    assert!(chat.record("How long?", &reply));
    assert_eq!(chat.turns(), 2);

    let sent = server.requests();
    let first_body = sent[0].json();
    assert_eq!(first_body["system"][0]["text"], assistant::PROMPT);
    assert_eq!(first_body["system"][1]["text"], CONTEXT);
    assert_eq!(
        first_body["system"][1]["cache_control"]["type"],
        "ephemeral"
    );
    assert_eq!(first_body["stream"], true);
    let body = String::from_utf8(sent[0].body.clone()).unwrap();
    assert!(!body.contains("SAMPLEVN000000002"), "the VIN was sent");

    // The third request carries the first turn but not the refused one.
    let messages = sent[2].json()["messages"].as_array().unwrap().clone();
    assert_eq!(messages.len(), 3);
    assert_eq!(messages[2]["content"][0]["text"], "How long?");
    assert!(!sent[2].json().to_string().contains("Refused question 42"));
}

#[tokio::test]
async fn an_error_explanation_uses_its_own_prompt_and_the_problem_context() {
    let server = Server::start(|_, _| {
        Reply::sse(
            &sse_reply(
                "The unit refused the map ([issue](https://example.org/i)).",
                "end_turn",
            ),
            16,
        )
    })
    .await;
    let context = r#"{"problem":{"step":"Install maps","code":"speech_check"}}"#.to_owned();
    let chat = explain::conversation("claude-haiku-5-5", context.clone());
    let reply = client(&server)
        .stream(
            &key(),
            &chat.request("What does Speech_Check mean?"),
            |_| {},
        )
        .await
        .unwrap();
    assert_eq!(reply.finish, Finish::Complete);
    let body = server.requests()[0].json();
    assert_eq!(body["system"][0]["text"], explain::PROMPT);
    assert_eq!(body["system"][1]["text"], context);
}
