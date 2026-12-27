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

/// A tool the app runs itself. `strict` keeps the arguments to the schema, so
/// every property is listed as required and optional ones allow null.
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
        Self {
            name,
            description,
            input_schema: json!({
                "type": "object",
                "properties": properties,
                "required": required,
                "additionalProperties": false,
            }),
            strict: true,
        }
    }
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
    pub tools: Vec<Tool>,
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
        self.tools = tools;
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
        let mut index = 0;
        self.content.retain(|b| {
            let keep = index >= last
                || !matches!(
                    kind(b).as_deref(),
                    Some("thinking" | "redacted_thinking" | "tool_use")
                );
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
        assert_eq!(json["strict"], true);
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
