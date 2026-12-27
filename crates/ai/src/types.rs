//! Request and response shapes, limited to the fields VAG Flash uses.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    User,
    Assistant,
}

/// Content blocks are kept as JSON: assistant turns are sent back exactly
/// as they came, thinking blocks and their signatures included, because the
/// API refuses replayed thinking that was changed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Message {
    pub role: Role,
    pub content: Vec<Value>,
}

impl Message {
    pub fn user(content: Vec<Value>) -> Self {
        Self {
            role: Role::User,
            content,
        }
    }

    pub fn user_text(text: impl Into<String>) -> Self {
        Self::user(vec![text_block(text)])
    }

    pub fn assistant(content: Vec<Value>) -> Self {
        Self {
            role: Role::Assistant,
            content,
        }
    }
}

pub fn text_block(text: impl Into<String>) -> Value {
    json!({ "type": "text", "text": text.into() })
}

/// `data` is base64 without line breaks.
pub fn image_block(media_type: &str, data: &str) -> Value {
    json!({
        "type": "image",
        "source": { "type": "base64", "media_type": media_type, "data": data }
    })
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SystemBlock {
    #[serde(rename = "type")]
    kind: &'static str,
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    cache_control: Option<Value>,
}

impl SystemBlock {
    pub fn text(text: impl Into<String>) -> Self {
        Self {
            kind: "text",
            text: text.into(),
            cache_control: None,
        }
    }

    /// Marks the end of the prefix to cache: everything up to and including
    /// this block.
    #[must_use]
    pub fn cached(mut self) -> Self {
        self.cache_control = Some(json!({ "type": "ephemeral" }));
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Effort {
    Low,
    Medium,
    High,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize)]
pub struct OutputConfig {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effort: Option<Effort>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub format: Option<Value>,
}

impl OutputConfig {
    pub fn effort(effort: Effort) -> Self {
        Self {
            effort: Some(effort),
            format: None,
        }
    }

    /// Structured output: the reply's text is JSON matching `schema`.
    #[must_use]
    pub fn json_schema(mut self, schema: Value) -> Self {
        self.format = Some(json!({ "type": "json_schema", "schema": schema }));
        self
    }
}

/// A tool the app runs itself. Every property is listed as required and
/// optional ones allow null. `strict` keeps the arguments to the schema, but
/// Haiku 5.5 refuses a request with more than 16 nullable properties over all
/// strict tools, so tools that have any are not strict and the app's own
/// parsing checks them.
/// https://platform.claude.com/docs/en/build-with-claude/structured-outputs
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Tool {
    pub name: &'static str,
    pub description: &'static str,
    pub input_schema: Value,
    pub strict: bool,
}

impl Tool {
    /// `properties` is a JSON object of property schemas.
    pub fn new(name: &'static str, description: &'static str, properties: Value) -> Self {
        let required: Vec<&String> = properties
            .as_object()
            .map(|p| p.keys().collect())
            .unwrap_or_default();
        let strict = !properties
            .as_object()
            .is_some_and(|p| p.values().any(is_union));
        Self {
            name,
            description,
            input_schema: json!({
                "type": "object",
                "properties": properties,
                "required": required,
                "additionalProperties": false,
            }),
            strict,
        }
    }
}

fn is_union(schema: &Value) -> bool {
    schema["type"].is_array() || schema.get("anyOf").is_some()
}

/// A tool Anthropic runs on its own servers. The reply carries both the call
/// and its result, so the app only watches.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct WebTool {
    #[serde(rename = "type")]
    kind: &'static str,
    name: &'static str,
    /// Per question. Each search is billed, and what comes back stays in the
    /// conversation and is paid for again with every later question.
    max_uses: u32,
    /// Without this the search runs inside code execution, which needs a
    /// container carried from request to request.
    /// https://platform.claude.com/docs/en/agents-and-tools/tool-use/server-tools
    allowed_callers: [&'static str; 1],
    #[serde(skip_serializing_if = "Option::is_none")]
    max_content_tokens: Option<u32>,
}

/// Search, and reading a page that a search, a tool or the person named.
pub fn web_tools() -> Vec<WebTool> {
    vec![
        WebTool {
            kind: "web_search_20260318",
            name: "web_search",
            max_uses: 3,
            allowed_callers: ["direct"],
            max_content_tokens: None,
        },
        WebTool {
            kind: "web_fetch_20260318",
            name: "web_fetch",
            max_uses: 3,
            allowed_callers: ["direct"],
            max_content_tokens: Some(10_000),
        },
    ]
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub enum AnyTool {
    App(Tool),
    Web(WebTool),
}

/// Calls to server tools that have no result yet, over consecutive messages.
/// The result can arrive in a later reply than the call, and the API refuses
/// a new question while one is missing.
pub(crate) fn has_open_server_call<'a>(blocks: impl IntoIterator<Item = &'a Value>) -> bool {
    let mut open = Vec::new();
    for block in blocks {
        match block["type"].as_str() {
            Some("server_tool_use") => open.extend(block["id"].as_str()),
            Some(kind) if kind != "tool_result" && kind.ends_with("_tool_result") => {
                let id = block["tool_use_id"].as_str();
                open.retain(|o| Some(*o) != id);
            }
            _ => {}
        }
    }
    !open.is_empty()
}

#[derive(Debug, Clone, PartialEq)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub input: Value,
}

pub fn tool_result_block(id: &str, content: &str, is_error: bool) -> Value {
    let mut block = json!({ "type": "tool_result", "tool_use_id": id, "content": content });
    if is_error {
        block["is_error"] = json!(true);
    }
    block
}

/// No `temperature`, `top_p` or `top_k`: API version 2026-10-21 refuses them.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Request {
    pub model: String,
    pub max_tokens: u32,
    /// Moves the cache marker along with the growing conversation without
    /// touching the messages already sent.
    #[serde(skip_serializing_if = "Option::is_none")]
    cache_control: Option<Value>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tools: Vec<AnyTool>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub system: Vec<SystemBlock>,
    pub messages: Vec<Message>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output_config: Option<OutputConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) fallbacks: Option<&'static str>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(crate) stream: bool,
}

impl Request {
    pub fn new(model: impl Into<String>, max_tokens: u32, messages: Vec<Message>) -> Self {
        Self {
            model: model.into(),
            max_tokens,
            cache_control: None,
            tools: Vec::new(),
            system: Vec::new(),
            messages,
            output_config: None,
            fallbacks: None,
            stream: false,
        }
    }

    #[must_use]
    pub fn system(mut self, blocks: Vec<SystemBlock>) -> Self {
        self.system = blocks;
        self
    }

    #[must_use]
    pub fn tools(mut self, tools: Vec<Tool>) -> Self {
        self.tools.extend(tools.into_iter().map(AnyTool::App));
        self
    }

    #[must_use]
    pub fn web(mut self, tools: Vec<WebTool>) -> Self {
        self.tools.extend(tools.into_iter().map(AnyTool::Web));
        self
    }

    #[must_use]
    pub fn cache_conversation(mut self) -> Self {
        self.cache_control = Some(json!({ "type": "ephemeral" }));
        self
    }

    #[must_use]
    pub fn output(mut self, config: OutputConfig) -> Self {
        self.output_config = Some(config);
        self
    }
}

/// Models that have a server-side fallback for refusals. Haiku has none, so
/// a refusal there reaches the user as such.
pub(crate) fn fallback_for(model: &str) -> Option<&'static str> {
    matches!(model, "claude-sonnet-5-6" | "claude-opus-5-6").then_some("default")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Usage {
    #[serde(default)]
    pub input_tokens: u64,
    #[serde(default)]
    pub output_tokens: u64,
    #[serde(default)]
    pub cache_creation_input_tokens: u64,
    #[serde(default)]
    pub cache_read_input_tokens: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Finish {
    Complete,
    /// Cut off at `max_tokens`; the text is incomplete.
    Truncated,
    /// The model's safeguards declined. `category` is open-ended.
    Refused {
        category: Option<String>,
        explanation: Option<String>,
    },
    /// The reply asks for tools; see [`Reply::tool_calls`].
    ToolUse,
    /// A long search was interrupted. Sent back as it is, the reply goes on.
    Paused,
    /// A stop reason this client does not expect.
    Other {
        reason: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Reply {
    pub model: String,
    /// Exactly as returned, for sending back in the next turn.
    pub content: Vec<Value>,
    pub finish: Finish,
    pub usage: Usage,
}

impl Reply {
    /// Text blocks joined; thinking and other blocks are left out.
    pub fn text(&self) -> String {
        self.content
            .iter()
            .filter(|b| b.get("type").and_then(Value::as_str) == Some("text"))
            .filter_map(|b| b.get("text").and_then(Value::as_str))
            .collect()
    }

    /// When a model declines halfway, a `fallback` block marks where another
    /// one took over. Reasoning and tool calls before it belong to the model
    /// that declined: the calls must not run and neither may be sent back.
    pub(crate) fn drop_declined(&mut self) {
        let kind = |b: &Value| b.get("type").and_then(Value::as_str).map(str::to_owned);
        let Some(last) = self
            .content
            .iter()
            .rposition(|b| kind(b).as_deref() == Some("fallback"))
        else {
            return;
        };
        let answered: Vec<String> = self
            .content
            .iter()
            .filter_map(|b| b["tool_use_id"].as_str().map(str::to_owned))
            .collect();
        let mut index = 0;
        self.content.retain(|b| {
            let keep = index >= last
                || match kind(b).as_deref() {
                    Some("thinking" | "redacted_thinking" | "tool_use") => false,
                    Some("server_tool_use") => b["id"]
                        .as_str()
                        .is_some_and(|id| answered.iter().any(|a| a == id)),
                    _ => true,
                };
            index += 1;
            keep
        });
    }

    /// Only a reply that stopped for tools has calls that may run: any other
    /// stop can leave a call with half its arguments.
    pub fn tool_calls(&self) -> Vec<ToolCall> {
        if self.finish != Finish::ToolUse {
            return Vec::new();
        }
        self.content
            .iter()
            .filter(|b| b.get("type").and_then(Value::as_str) == Some("tool_use"))
            .map(|b| ToolCall {
                id: b["id"].as_str().unwrap_or_default().to_owned(),
                name: b["name"].as_str().unwrap_or_default().to_owned(),
                input: b["input"].clone(),
            })
            .collect()
    }
}

#[derive(Debug, Deserialize)]
pub(crate) struct StopDetails {
    pub category: Option<String>,
    pub explanation: Option<String>,
}

pub(crate) fn finish(stop_reason: Option<&str>, details: Option<StopDetails>) -> Finish {
    match stop_reason {
        Some("end_turn" | "stop_sequence") => Finish::Complete,
        Some("max_tokens") => Finish::Truncated,
        Some("tool_use") => Finish::ToolUse,
        Some("pause_turn") => Finish::Paused,
        Some("refusal") => {
            let (category, explanation) = details
                .map(|d| (d.category, d.explanation))
                .unwrap_or_default();
            Finish::Refused {
                category,
                explanation,
            }
        }
        Some(other) => Finish::Other {
            reason: other.to_owned(),
        },
        None => Finish::Other {
            reason: "none".to_owned(),
        },
    }
}

#[derive(Debug, Deserialize)]
pub(crate) struct RawResponse {
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub content: Vec<Value>,
    pub stop_reason: Option<String>,
    pub stop_details: Option<StopDetails>,
    #[serde(default)]
    pub usage: Usage,
}

impl From<RawResponse> for Reply {
    fn from(raw: RawResponse) -> Self {
        Self {
            finish: finish(raw.stop_reason.as_deref(), raw.stop_details),
            model: raw.model,
            content: raw.content,
            usage: raw.usage,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_has_no_sampling_fields_and_skips_empty_parts() {
        let req = Request::new("claude-haiku-5-5", 100, vec![Message::user_text("hi")]);
        let json = serde_json::to_value(&req).unwrap();
        assert_eq!(
            json,
            json!({
                "model": "claude-haiku-5-5",
                "max_tokens": 100,
                "messages": [{ "role": "user", "content": [{ "type": "text", "text": "hi" }] }]
            })
        );
    }

    #[test]
    fn structured_output_and_cache_marker() {
        let req = Request::new("m", 10, vec![])
            .system(vec![
                SystemBlock::text("a"),
                SystemBlock::text("b").cached(),
            ])
            .output(OutputConfig::effort(Effort::Low).json_schema(json!({ "type": "object" })));
        let json = serde_json::to_value(&req).unwrap();
        assert_eq!(json["system"][0], json!({ "type": "text", "text": "a" }));
        assert_eq!(json["system"][1]["cache_control"]["type"], "ephemeral");
        assert_eq!(json["output_config"]["effort"], "low");
        assert_eq!(json["output_config"]["format"]["type"], "json_schema");
    }

    #[test]
    fn stop_reasons() {
        assert_eq!(finish(Some("end_turn"), None), Finish::Complete);
        assert_eq!(finish(Some("max_tokens"), None), Finish::Truncated);
        assert_eq!(
            finish(
                Some("refusal"),
                Some(StopDetails {
                    category: Some("cyber".into()),
                    explanation: None
                })
            ),
            Finish::Refused {
                category: Some("cyber".into()),
                explanation: None
            }
        );
        assert_eq!(finish(Some("tool_use"), None), Finish::ToolUse);
        assert_eq!(finish(Some("pause_turn"), None), Finish::Paused);
        assert_eq!(
            finish(Some("schema_enforcement_failed"), None),
            Finish::Other {
                reason: "schema_enforcement_failed".into()
            }
        );
    }

    #[test]
    fn tool_schema_requires_every_property() {
        let tool = Tool::new(
            "t",
            "d",
            json!({ "a": { "type": "string" }, "b": { "type": ["string", "null"] } }),
        );
        let json = serde_json::to_value(&tool).unwrap();
        assert_eq!(json["input_schema"]["required"], json!(["a", "b"]));
        assert_eq!(json["input_schema"]["additionalProperties"], false);
        assert_eq!(json["strict"], false);
        assert!(Tool::new("t", "d", json!({ "a": { "type": "string" } })).strict);
        let any_of = json!({ "a": { "anyOf": [{ "type": "string" }, { "type": "null" }] } });
        assert!(!Tool::new("t", "d", any_of).strict);
    }

    #[test]
    fn web_tools_sit_in_the_same_list_as_the_apps_own() {
        let req = Request::new("m", 10, vec![])
            .tools(vec![Tool::new("t", "d", json!({}))])
            .web(web_tools());
        let tools = serde_json::to_value(&req).unwrap()["tools"].clone();
        assert_eq!(tools[0]["name"], "t");
        assert_eq!(tools[1]["type"], "web_search_20260318");
        assert_eq!(tools[1]["allowed_callers"], json!(["direct"]));
        assert!(tools[1].get("max_content_tokens").is_none());
        assert_eq!(tools[2]["name"], "web_fetch");
        assert!(tools[2]["max_content_tokens"].is_u64());
    }

    #[test]
    fn a_server_call_is_open_until_its_own_result() {
        let call = |id: &str| json!({ "type": "server_tool_use", "id": id });
        let result = |id: &str| json!({ "type": "web_search_tool_result", "tool_use_id": id });
        assert!(!has_open_server_call(&[text_block("a")]));
        assert!(has_open_server_call(&[call("a")]));
        assert!(has_open_server_call(&[call("a"), call("b"), result("b")]));
        assert!(!has_open_server_call(&[
            call("a"),
            tool_result_block("x", "", false),
            result("a")
        ]));
    }

    #[test]
    fn tool_calls_run_only_after_a_tool_stop() {
        let mut reply = Reply {
            model: String::new(),
            content: vec![
                text_block("Let me look."),
                json!({ "type": "tool_use", "id": "1", "name": "t", "input": { "a": 1 } }),
            ],
            finish: Finish::ToolUse,
            usage: Usage::default(),
        };
        assert_eq!(
            reply.tool_calls(),
            [ToolCall {
                id: "1".into(),
                name: "t".into(),
                input: json!({ "a": 1 })
            }]
        );
        reply.finish = Finish::Truncated;
        assert!(reply.tool_calls().is_empty());
    }

    #[test]
    fn a_fallback_drops_what_the_declined_model_was_doing() {
        let mut reply = Reply {
            model: String::new(),
            content: vec![
                json!({ "type": "thinking", "thinking": "", "signature": "a" }),
                text_block("Let me look."),
                json!({ "type": "tool_use", "id": "1", "name": "t", "input": {} }),
                json!({ "type": "server_tool_use", "id": "s", "name": "web_search", "input": {} }),
                json!({ "type": "fallback", "from": { "model": "a" }, "to": { "model": "b" } }),
                json!({ "type": "thinking", "thinking": "", "signature": "b" }),
                json!({ "type": "tool_use", "id": "2", "name": "t", "input": {} }),
            ],
            finish: Finish::ToolUse,
            usage: Usage::default(),
        };
        reply.drop_declined();
        let kinds: Vec<_> = reply.content.iter().map(|b| b["type"].clone()).collect();
        assert_eq!(kinds, ["text", "fallback", "thinking", "tool_use"]);
        assert_eq!(reply.tool_calls()[0].id, "2");
        let before = reply.content.clone();
        reply.drop_declined();
        assert_eq!(reply.content, before);
    }

    #[test]
    fn reply_text_skips_thinking() {
        let reply = Reply {
            model: String::new(),
            content: vec![
                json!({ "type": "thinking", "thinking": "", "signature": "s" }),
                text_block("a"),
                text_block("b"),
            ],
            finish: Finish::Complete,
            usage: Usage::default(),
        };
        assert_eq!(reply.text(), "ab");
    }
}
