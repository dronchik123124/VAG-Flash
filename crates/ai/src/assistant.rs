//! Task 2: questions about the recipe, grounded in the catalog. The same
//! conversation type serves error explanations with another prompt.

use crate::types::{Effort, Finish, Message, OutputConfig, Reply, Request, SystemBlock};
use crate::vin;

pub const PROMPT: &str = include_str!("../prompts/assistant.md");
const MAX_TOKENS: u32 = 16_000;

/// System prompt and context are fixed for the conversation and cached
/// together; only the turns grow.
#[derive(Debug, Clone)]
pub struct Conversation {
    prompt: &'static str,
    model: String,
    context: String,
    history: Vec<Message>,
}

impl Conversation {
    /// `context` is the JSON document the prompt describes.
    pub fn new(prompt: &'static str, model: impl Into<String>, context: String) -> Self {
        Self {
            prompt,
            model: model.into(),
            context,
            history: Vec::new(),
        }
    }

    pub fn context(&self) -> &str {
        &self.context
    }

    pub fn turns(&self) -> usize {
        self.history.len() / 2
    }

    /// The request for the next question; VINs are removed from it first.
    pub fn request(&self, question: &str) -> Request {
        let mut messages = self.history.clone();
        messages.push(Message::user_text(vin::redact(question)));
        Request::new(&self.model, MAX_TOKENS, messages)
            .system(vec![
                SystemBlock::text(self.prompt),
                SystemBlock::text(&self.context).cached(),
            ])
            .output(OutputConfig::effort(Effort::Low))
    }

    /// Keeps a finished turn. Refused and failed turns are not kept, so the
    /// next question starts from the last good state.
    pub fn record(&mut self, question: &str, reply: &Reply) -> bool {
        if !matches!(reply.finish, Finish::Complete | Finish::Truncated) {
            return false;
        }
        self.history.push(Message::user_text(vin::redact(question)));
        self.history.push(Message::assistant(reply.content.clone()));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{Role, Usage, text_block};
    use serde_json::json;

    fn reply(finish: Finish) -> Reply {
        Reply {
            model: String::new(),
            content: vec![
                json!({ "type": "thinking", "thinking": "", "signature": "abc" }),
                text_block("answer"),
            ],
            finish,
            usage: Usage::default(),
        }
    }

    #[test]
    fn request_caches_prompt_and_context_and_redacts() {
        let conv = Conversation::new(PROMPT, "claude-haiku-5-5", r#"{"language":"en"}"#.into());
        let req = conv.request("VIN SAMPLEVN000000001?");
        let json = serde_json::to_value(&req).unwrap();
        assert_eq!(json["system"][0]["text"], PROMPT);
        assert!(json["system"][0].get("cache_control").is_none());
        assert_eq!(json["system"][1]["cache_control"]["type"], "ephemeral");
        assert_eq!(
            json["messages"][0]["content"][0]["text"],
            "VIN [VIN removed]?"
        );
    }

    #[test]
    fn keeps_thinking_blocks_and_skips_refusals() {
        let mut conv = Conversation::new(PROMPT, "m", "{}".into());
        assert!(conv.record("q1", &reply(Finish::Complete)));
        assert!(!conv.record(
            "q2",
            &reply(Finish::Refused {
                category: None,
                explanation: None
            })
        ));
        assert_eq!(conv.turns(), 1);
        let req = conv.request("q3");
        assert_eq!(req.messages.len(), 3);
        assert_eq!(req.messages[1].role, Role::Assistant);
        assert_eq!(req.messages[1].content[0]["signature"], "abc");
        assert_eq!(req.messages[2].content[0]["text"], "q3");
    }
}
