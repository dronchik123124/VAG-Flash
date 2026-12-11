//! Server-sent events from a streaming Messages call, folded back into one
//! message.

use eventsource_stream::Eventsource;
use futures_util::StreamExt;
use serde_json::{Map, Value};

use crate::error::{AiError, from_reqwest};
use crate::types::{Reply, StopDetails, Usage, finish};

#[derive(Debug, Default)]
pub(crate) struct Accumulator {
    model: String,
    blocks: Vec<Value>,
    /// Raw JSON of tool inputs, parsed at block stop.
    partial_json: Vec<String>,
    stop_reason: Option<String>,
    stop_details: Option<Value>,
    usage: Usage,
    done: bool,
}

impl Accumulator {
    /// Applies one event; returns the visible text it added, if any.
    pub(crate) fn apply(&mut self, event: &str, data: &str) -> Result<Option<String>, AiError> {
        if event == "ping" || data.is_empty() {
            return Ok(None);
        }
        let value: Value =
            serde_json::from_str(data).map_err(|e| AiError::Decode(format!("{event}: {e}")))?;
        let kind = value["type"].as_str().unwrap_or(event);
        match kind {
            "message_start" => {
                let message = &value["message"];
                self.model = message["model"].as_str().unwrap_or_default().to_owned();
                merge_usage(&mut self.usage, &message["usage"]);
            }
            "content_block_start" => {
                let index = index(&value)?;
                while self.blocks.len() <= index {
                    self.blocks.push(Value::Null);
                    self.partial_json.push(String::new());
                }
                self.blocks[index] = value["content_block"].clone();
            }
            "content_block_delta" => {
                let index = index(&value)?;
                let delta = &value["delta"];
                let block = self
                    .blocks
                    .get_mut(index)
                    .and_then(Value::as_object_mut)
                    .ok_or_else(|| AiError::Decode(format!("delta for unknown block {index}")))?;
                match delta["type"].as_str() {
                    Some("text_delta") => {
                        let text = delta["text"].as_str().unwrap_or_default();
                        append(block, "text", text);
                        return Ok(Some(text.to_owned()));
                    }
                    Some("thinking_delta") => {
                        append(
                            block,
                            "thinking",
                            delta["thinking"].as_str().unwrap_or_default(),
                        );
                    }
                    Some("signature_delta") => {
                        append(
                            block,
                            "signature",
                            delta["signature"].as_str().unwrap_or_default(),
                        );
                    }
                    Some("input_json_delta") => {
                        if let Some(buf) = self.partial_json.get_mut(index) {
                            buf.push_str(delta["partial_json"].as_str().unwrap_or_default());
                        }
                    }
                    Some("citations_delta") => {
                        let list = block
                            .entry("citations")
                            .or_insert_with(|| Value::Array(Vec::new()));
                        if let Some(list) = list.as_array_mut() {
                            list.push(delta["citation"].clone());
                        }
                    }
                    _ => {}
                }
            }
            "content_block_stop" => {
                let index = index(&value)?;
                let json = self.partial_json.get(index).cloned().unwrap_or_default();
                if !json.is_empty()
                    && let Some(block) = self.blocks.get_mut(index).and_then(Value::as_object_mut)
                {
                    let input = serde_json::from_str(&json)
                        .map_err(|e| AiError::Decode(format!("tool input: {e}")))?;
                    block.insert("input".to_owned(), input);
                }
            }
            "message_delta" => {
                if let Some(reason) = value["delta"]["stop_reason"].as_str() {
                    self.stop_reason = Some(reason.to_owned());
                }
                if !value["delta"]["stop_details"].is_null() {
                    self.stop_details = Some(value["delta"]["stop_details"].clone());
                }
                merge_usage(&mut self.usage, &value["usage"]);
            }
            "message_stop" => self.done = true,
            "error" => {
                let error = &value["error"];
                return Err(AiError::from_stream_event(
                    error["type"].as_str().unwrap_or("unknown"),
                    error["message"].as_str().unwrap_or_default(),
                ));
            }
            _ => {}
        }
        Ok(None)
    }

    pub(crate) fn finish(self) -> Result<Reply, AiError> {
        if !self.done {
            return Err(AiError::Network("the stream ended early".to_owned()));
        }
        let details = self
            .stop_details
            .and_then(|v| serde_json::from_value::<StopDetails>(v).ok());
        Ok(Reply {
            finish: finish(self.stop_reason.as_deref(), details),
            model: self.model,
            content: self.blocks.into_iter().filter(|b| !b.is_null()).collect(),
            usage: self.usage,
        })
    }
}

fn index(value: &Value) -> Result<usize, AiError> {
    value["index"]
        .as_u64()
        .and_then(|i| usize::try_from(i).ok())
        // A reply with this many blocks is not a reply we asked for.
        .filter(|i| *i < 1024)
        .ok_or_else(|| AiError::Decode("event without a valid index".to_owned()))
}

fn append(block: &mut Map<String, Value>, field: &str, text: &str) {
    let entry = block
        .entry(field)
        .or_insert_with(|| Value::String(String::new()));
    if let Value::String(s) = entry {
        s.push_str(text);
    } else {
        *entry = Value::String(text.to_owned());
    }
}

/// `message_delta` usage is cumulative, so later values replace earlier ones.
fn merge_usage(usage: &mut Usage, value: &Value) {
    let set = |field: &str, target: &mut u64| {
        if let Some(n) = value[field].as_u64() {
            *target = n;
        }
    };
    set("input_tokens", &mut usage.input_tokens);
    set("output_tokens", &mut usage.output_tokens);
    set(
        "cache_creation_input_tokens",
        &mut usage.cache_creation_input_tokens,
    );
    set(
        "cache_read_input_tokens",
        &mut usage.cache_read_input_tokens,
    );
}

pub(crate) async fn read(
    response: reqwest::Response,
    mut on_text: impl FnMut(&str),
) -> Result<Reply, AiError> {
    let mut events = response.bytes_stream().eventsource();
    let mut acc = Accumulator::default();
    while let Some(event) = events.next().await {
        let event = event.map_err(|e| match e {
            eventsource_stream::EventStreamError::Transport(e) => from_reqwest(&e),
            other => AiError::Decode(other.to_string()),
        })?;
        if let Some(text) = acc.apply(&event.event, &event.data)? {
            on_text(&text);
        }
        if acc.done {
            break;
        }
    }
    acc.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::Finish;

    fn run(events: &[(&str, &str)]) -> Result<(Reply, String), AiError> {
        let mut acc = Accumulator::default();
        let mut text = String::new();
        for (event, data) in events {
            if let Some(t) = acc.apply(event, data)? {
                text.push_str(&t);
            }
        }
        Ok((acc.finish()?, text))
    }

    #[test]
    fn folds_thinking_text_and_usage() {
        let (reply, text) = run(&[
            (
                "message_start",
                r#"{"type":"message_start","message":{"model":"claude-haiku-5-5","usage":{"input_tokens":12,"output_tokens":1}}}"#,
            ),
            ("ping", r#"{"type":"ping"}"#),
            (
                "content_block_start",
                r#"{"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":""}}"#,
            ),
            (
                "content_block_delta",
                r#"{"type":"content_block_delta","index":0,"delta":{"type":"signature_delta","signature":"sig"}}"#,
            ),
            (
                "content_block_stop",
                r#"{"type":"content_block_stop","index":0}"#,
            ),
            (
                "content_block_start",
                r#"{"type":"content_block_start","index":1,"content_block":{"type":"text","text":""}}"#,
            ),
            (
                "content_block_delta",
                r#"{"type":"content_block_delta","index":1,"delta":{"type":"text_delta","text":"Hel"}}"#,
            ),
            (
                "content_block_delta",
                r#"{"type":"content_block_delta","index":1,"delta":{"type":"text_delta","text":"lo"}}"#,
            ),
            (
                "content_block_stop",
                r#"{"type":"content_block_stop","index":1}"#,
            ),
            (
                "message_delta",
                r#"{"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":7}}"#,
            ),
            ("message_stop", r#"{"type":"message_stop"}"#),
        ])
        .unwrap();
        assert_eq!(text, "Hello");
        assert_eq!(reply.text(), "Hello");
        assert_eq!(reply.finish, Finish::Complete);
        assert_eq!(reply.usage.input_tokens, 12);
        assert_eq!(reply.usage.output_tokens, 7);
        assert_eq!(reply.content[0]["signature"], "sig");
        assert_eq!(reply.content[0]["thinking"], "");
    }

    #[test]
    fn error_event_and_early_end() {
        let err = run(&[(
            "error",
            r#"{"type":"error","error":{"type":"overloaded_error","message":"Overloaded"}}"#,
        )])
        .unwrap_err();
        assert_eq!(err, AiError::Overloaded);
        let err = run(&[(
            "message_start",
            r#"{"type":"message_start","message":{"model":"m","usage":{}}}"#,
        )])
        .unwrap_err();
        assert_eq!(err.code(), "ai_network");
    }

    #[test]
    fn delta_for_missing_block_is_an_error() {
        let err = run(&[(
            "content_block_delta",
            r#"{"type":"content_block_delta","index":3,"delta":{"type":"text_delta","text":"x"}}"#,
        )])
        .unwrap_err();
        assert_eq!(err.code(), "ai_decode");
    }
}
