//! The agent loop against a mock Messages API.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use std::sync::Mutex;
use std::time::Duration;

use serde_json::{Value, json};
use support::{Reply, Server, sse_blocks, sse_reply, sse_tools};
use vagflash_ai::agent::{Agent, MAX_ROUNDS, Outcome, Question, ToolHost, ToolOutput};
use vagflash_ai::{ApiKey, Client, ClientConfig, Tool, ToolCall, WebEvent, WebPage};

fn client(server: &Server) -> Client {
    Client::new(ClientConfig {
        base_url: server.url(),
        max_retries: 0,
        request_timeout: Duration::from_secs(5),
        stream_idle_timeout: Duration::from_secs(5),
        ..ClientConfig::default()
    })
    .unwrap()
}

fn key() -> ApiKey {
    ApiKey::new("sk-ant-test-key").unwrap()
}

#[derive(Default)]
struct Host(Mutex<Vec<ToolCall>>, Mutex<Vec<WebEvent>>);

impl ToolHost for Host {
    async fn call(&self, call: &ToolCall) -> ToolOutput {
        self.0.lock().unwrap().push(call.clone());
        ToolOutput {
            content: format!("result of {}", call.id),
            is_error: call.name == "broken",
        }
    }

    fn web(&self, event: WebEvent) {
        self.1.lock().unwrap().push(event);
    }
}

fn say(text: &str) -> Question<'_> {
    static STATE: Value = Value::Null;
    Question {
        state: &STATE,
        text,
        photos: Vec::new(),
    }
}

fn agent() -> Agent {
    Agent::new(
        "claude-haiku-5-5",
        vec![
            Tool::new("cars", "Lists cars.", json!({})),
            Tool::new("broken", "Fails.", json!({ "id": { "type": "string" } })),
        ],
    )
}

fn messages(server: &Server, n: usize) -> Vec<Value> {
    server.requests()[n].json()["messages"]
        .as_array()
        .unwrap()
        .clone()
}

#[tokio::test]
async fn tools_run_and_their_results_go_back_in_one_message() {
    let server = Server::start(|_, n| match n {
        0 => Reply::sse(
            &sse_tools(
                "Let me look.",
                &[
                    ("a", "cars", "{}"),
                    ("b", "broken", r#"{"id":"7"}"#),
                    ("c", "unknown", "{}"),
                ],
            ),
            9,
        ),
        _ => Reply::sse(&sse_reply("You have one car.", "end_turn"), 64),
    })
    .await;
    let (agent, host) = (agent(), Host::default());
    let mut text = String::new();
    let answer = agent
        .ask(
            &client(&server),
            &key(),
            Question {
                state: &json!({ "page": "garage" }),
                text: "What do I have? VIN SAMPLEVN000000002",
                photos: vec![vagflash_ai::photo::attachment("image/jpeg", "AAAA").unwrap()],
            },
            &host,
            |t| text.push_str(t),
        )
        .await
        .unwrap();
    assert_eq!(answer.outcome, Outcome::Complete);
    assert_eq!(answer.usage.input_tokens, 80);
    assert_eq!(text, "Let me look.You have one car.");
    let calls = host.0.lock().unwrap();
    assert_eq!(calls.len(), 2, "an unknown tool never reaches the app");
    assert_eq!(calls[1].input, json!({ "id": "7" }));

    let sent = messages(&server, 1);
    assert_eq!(sent.len(), 3);
    assert!(!sent[0].to_string().contains("SAMPLEVN000000002"));
    assert!(sent[0].to_string().contains("app_state"));
    assert_eq!(sent[0]["content"][1]["type"], "image");
    assert_eq!(sent[1]["content"][1]["input"], json!({}));
    let results = sent[2]["content"].as_array().unwrap();
    let ids: Vec<_> = results.iter().map(|r| r["tool_use_id"].clone()).collect();
    assert_eq!(ids, ["a", "b", "c"]);
    assert_eq!(results[0]["content"], "result of a");
    assert!(results[0].get("is_error").is_none());
    assert_eq!(results[1]["is_error"], true);
    assert_eq!(results[2]["is_error"], true);
}

#[tokio::test]
async fn the_transcript_only_grows_and_refusals_leave_it_alone() {
    let server = Server::start(|_, n| match n {
        0 => Reply::sse(&sse_tools("", &[("a", "cars", "{}")]), 64),
        1 => Reply::sse(&sse_reply("One.", "end_turn"), 64),
        2 => Reply::sse(&sse_reply("", "refusal"), 64),
        _ => Reply::sse(&sse_reply("Two.", "end_turn"), 64),
    })
    .await;
    let (agent, host, client) = (agent(), Host::default(), client(&server));
    let ask = async |q: &str| {
        agent
            .ask(&client, &key(), say(q), &host, |_| {})
            .await
            .unwrap()
            .outcome
    };
    assert_eq!(ask("first").await, Outcome::Complete);
    assert_eq!(ask("refused").await, Outcome::Refused);
    assert_eq!(ask("third").await, Outcome::Complete);
    let (before, after) = (messages(&server, 1), messages(&server, 3));
    assert_eq!(after[..before.len()], before[..], "history was edited");
    assert_eq!(after.len(), before.len() + 2);
    assert!(!Value::from(after).to_string().contains("refused"));
    let first = server.requests()[0].json();
    let last = server.requests()[3].json();
    assert_eq!(first["system"], last["system"]);
    assert_eq!(first["tools"], last["tools"]);
    assert_eq!(first["cache_control"]["type"], "ephemeral");
}

#[tokio::test]
async fn work_done_before_a_failure_is_remembered() {
    let server = Server::start(|_, n| match n {
        0 => Reply::sse(&sse_tools("", &[("a", "cars", "{}")]), 64),
        1 => Reply::error(500, "api_error"),
        _ => Reply::sse(&sse_reply("Done.", "end_turn"), 64),
    })
    .await;
    let (agent, host, client) = (agent(), Host::default(), client(&server));
    let failed = agent.ask(&client, &key(), say("one"), &host, |_| {}).await;
    assert_eq!(failed.unwrap_err().code(), "ai_server");
    agent
        .ask(&client, &key(), say("two"), &host, |_| {})
        .await
        .unwrap();
    let sent = messages(&server, 2);
    assert_eq!(sent.len(), 4);
    assert_eq!(sent[2]["content"][0]["type"], "tool_result");
    assert_eq!(sent[3]["role"], "user");
}

#[tokio::test]
async fn a_loop_that_never_ends_is_stopped() {
    let server =
        Server::start(|_, _| Reply::sse(&sse_tools("", &[("a", "cars", "{}")]), 256)).await;
    let (agent, host) = (agent(), Host::default());
    let answer = agent
        .ask(&client(&server), &key(), say("go"), &host, |_| {})
        .await
        .unwrap();
    assert_eq!(answer.outcome, Outcome::TooLong);
    assert_eq!(server.requests().len(), MAX_ROUNDS);
}

#[tokio::test]
async fn a_schema_failure_is_sent_once_more() {
    let server = Server::start(|_, n| match n {
        0 => Reply::sse(&sse_reply("", "schema_enforcement_failed"), 64),
        _ => Reply::sse(&sse_reply("Fine.", "end_turn"), 64),
    })
    .await;
    let (agent, host) = (agent(), Host::default());
    let answer = agent
        .ask(&client(&server), &key(), say("go"), &host, |_| {})
        .await
        .unwrap();
    assert_eq!(answer.outcome, Outcome::Complete);
    assert_eq!(server.requests().len(), 2);
}

fn server_call(id: &str) -> Value {
    json!({ "type": "server_tool_use", "id": id, "name": "web_search", "input": { "query": "mib2" } })
}

fn found(id: &str) -> Value {
    json!({ "type": "web_search_tool_result", "tool_use_id": id, "content": [
        { "type": "web_search_result", "url": "https://a.example/", "title": "A", "encrypted_content": "x" }
    ] })
}

fn types(message: &Value) -> Vec<&str> {
    let blocks = message["content"].as_array().unwrap();
    blocks.iter().map(|b| b["type"].as_str().unwrap()).collect()
}

#[tokio::test]
async fn a_paused_search_goes_on_where_it_stopped() {
    let server = Server::start(|_, n| match n {
        0 => Reply::sse(&sse_blocks(&[server_call("s1")], "pause_turn"), 64),
        1 => Reply::sse(
            &sse_blocks(
                &[found("s1"), json!({ "type": "text", "text": "Found it." })],
                "end_turn",
            ),
            64,
        ),
        _ => Reply::sse(&sse_reply("Yes.", "end_turn"), 64),
    })
    .await;
    let (agent, host, client) = (agent().with_web(), Host::default(), client(&server));
    for question in ["find", "sure?"] {
        let answer = agent
            .ask(&client, &key(), say(question), &host, |_| {})
            .await
            .unwrap();
        assert_eq!(answer.outcome, Outcome::Complete);
    }
    let page = WebPage {
        url: "https://a.example/".into(),
        title: "A".into(),
    };
    assert_eq!(
        *host.1.lock().unwrap(),
        [
            WebEvent::Started {
                id: "s1".into(),
                tool: "web_search".into()
            },
            WebEvent::Finished {
                id: "s1".into(),
                tool: "web_search".into(),
                pages: vec![page],
                failed: false
            },
        ]
    );
    let resumed = messages(&server, 1);
    assert_eq!(resumed.len(), 2, "nothing is said after a paused reply");
    assert_eq!(resumed[1]["content"][0], server_call("s1"));
    let next = messages(&server, 2);
    assert_eq!(next[..2], resumed[..]);
    assert_eq!(next[2]["content"][0], found("s1"));
    assert_eq!(next[3]["role"], "user");
    let tools = server.requests()[2].json()["tools"].clone();
    assert_eq!(tools, server.requests()[0].json()["tools"]);
    assert_eq!(tools[3]["name"], "web_fetch");
}

#[tokio::test]
async fn a_search_next_to_an_app_tool_waits_for_its_result() {
    let server = Server::start(|_, n| match n {
        0 => Reply::sse(
            &sse_blocks(
                &[
                    server_call("s1"),
                    json!({ "type": "tool_use", "id": "a", "name": "cars", "input": {} }),
                ],
                "tool_use",
            ),
            64,
        ),
        1 => Reply::error(500, "api_error"),
        _ => Reply::sse(&sse_reply("Done.", "end_turn"), 64),
    })
    .await;
    let (agent, host, client) = (agent().with_web(), Host::default(), client(&server));
    let failed = agent.ask(&client, &key(), say("one"), &host, |_| {}).await;
    assert_eq!(failed.unwrap_err().code(), "ai_server");
    let resumed = messages(&server, 1);
    assert_eq!(types(&resumed[1]), ["server_tool_use", "tool_use"]);
    assert_eq!(types(&resumed[2]), ["tool_result"]);

    agent
        .ask(&client, &key(), say("two"), &host, |_| {})
        .await
        .unwrap();
    let sent = Value::from(messages(&server, 2)).to_string();
    assert!(
        !sent.contains("server_tool_use"),
        "a search without a result makes the API refuse the next question"
    );
}

#[tokio::test]
async fn an_organization_without_web_search_still_gets_answers() {
    let server = Server::start(|req, _| {
        if req.json()["tools"].to_string().contains("web_search") {
            Reply::json(
                400,
                r#"{"type":"error","error":{"type":"invalid_request_error","message":"Web search is not enabled for this organization."}}"#,
            )
        } else {
            Reply::sse(&sse_reply("Hello.", "end_turn"), 64)
        }
    })
    .await;
    let (agent, host, client) = (agent().with_web(), Host::default(), client(&server));
    for _ in 0..2 {
        let answer = agent
            .ask(&client, &key(), say("hi"), &host, |_| {})
            .await
            .unwrap();
        assert_eq!(answer.outcome, Outcome::Complete);
    }
    assert_eq!(
        server.requests().len(),
        3,
        "asked only once per conversation"
    );
}

#[tokio::test]
async fn several_photos_go_in_order_with_their_numbers() {
    let server = Server::start(|_, _| Reply::sse(&sse_reply("Two.", "end_turn"), 64)).await;
    let photos = ["AAAA", "BBBB"]
        .map(|data| vagflash_ai::photo::attachment("image/jpeg", data).unwrap())
        .to_vec();
    let question = Question {
        photos,
        ..say("What are these?")
    };
    agent()
        .ask(&client(&server), &key(), question, &Host::default(), |_| {})
        .await
        .unwrap();
    let sent = messages(&server, 0);
    assert_eq!(
        types(&sent[0]),
        ["text", "text", "image", "text", "image", "text"]
    );
    assert_eq!(sent[0]["content"][3]["text"], "Photo 2:");
    assert_eq!(sent[0]["content"][4]["source"]["data"], "BBBB");
}
