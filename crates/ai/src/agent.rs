//! The in-app agent: a conversation in which the model may call the app's
//! own tools before it answers. The tools, and what each of them is allowed
//! to do, belong to the app; this module only runs the loop.

use std::future::Future;
use std::sync::{Arc, Mutex, MutexGuard};

use serde_json::Value;

use crate::client::{ApiKey, Client};
use crate::error::AiError;
use crate::types::{
    Effort, Finish, Message, OutputConfig, Reply, Request, SystemBlock, Tool, ToolCall, Usage,
    text_block, tool_result_block,
};
use crate::vin;

pub const PROMPT: &str = include_str!("../prompts/agent.md");
const MAX_TOKENS: u32 = 16_000;
/// Requests per question. A normal answer takes two to four.
pub const MAX_ROUNDS: usize = 16;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolOutput {
    pub content: String,
    pub is_error: bool,
}

/// Runs one tool call. Asking the user first, where a tool needs that, is
/// part of running it.
pub trait ToolHost: Sync {
    fn call(&self, call: &ToolCall) -> impl Future<Output = ToolOutput> + Send;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Complete,
    Truncated,
    Refused,
    /// Stopped after [`MAX_ROUNDS`]; the work done so far stands.
    TooLong,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    pub outcome: Outcome,
    /// Summed over every request the question took.
    pub usage: Usage,
}

#[derive(Debug, Clone)]
pub struct Question<'a> {
    /// What the user has open, so "this step" and "my car" mean something.
    pub state: &'a Value,
    pub text: &'a str,
    /// An image block from [`crate::photo::attachment`].
    pub photo: Option<Value>,
}

/// The transcript only ever grows: the API ties the model's reasoning to
/// everything sent before it and refuses a history that was edited. It is
/// shared so that a cancelled question keeps the tool calls already made.
#[derive(Debug, Clone)]
pub struct Agent {
    model: String,
    tools: Vec<Tool>,
    history: Arc<Mutex<Vec<Message>>>,
}

fn add(total: &mut Usage, part: &Usage) {
    total.input_tokens += part.input_tokens;
    total.output_tokens += part.output_tokens;
    total.cache_creation_input_tokens += part.cache_creation_input_tokens;
    total.cache_read_input_tokens += part.cache_read_input_tokens;
}

impl Agent {
    pub fn new(model: impl Into<String>, tools: Vec<Tool>) -> Self {
        Self {
            model: model.into(),
            tools,
            history: Arc::default(),
        }
    }

    fn history(&self) -> MutexGuard<'_, Vec<Message>> {
        self.history.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn model(&self) -> &str {
        &self.model
    }

    fn request(&self, messages: Vec<Message>) -> Request {
        Request::new(&self.model, MAX_TOKENS, messages)
            .tools(self.tools.clone())
            .system(vec![SystemBlock::text(PROMPT).cached()])
            .cache_conversation()
            .output(OutputConfig::effort(Effort::Medium))
    }

    /// Answers one question. VINs are removed from its text first; a photo is
    /// sent as it is.
    pub async fn ask(
        &self,
        client: &Client,
        key: &ApiKey,
        question: Question<'_>,
        host: &impl ToolHost,
        mut on_text: impl FnMut(&str),
    ) -> Result<Answer, AiError> {
        let mut content = vec![text_block(format!(
            "<app_state>\n{}\n</app_state>",
            question.state
        ))];
        content.extend(question.photo);
        content.push(text_block(vin::redact(question.text)));
        // Not kept until a reply to it is: a refused or failed question
        // leaves the conversation as it was.
        let mut pending = vec![Message::user(content)];
        let mut usage = Usage::default();
        let mut resent = false;
        for _ in 0..MAX_ROUNDS {
            let mut messages = self.history().clone();
            messages.extend(pending.iter().cloned());
            let mut reply = client
                .stream(key, &self.request(messages), &mut on_text)
                .await?;
            add(&mut usage, &reply.usage);
            reply.drop_declined();
            match &reply.finish {
                Finish::ToolUse => {
                    let results = self.run_tools(&reply, host).await;
                    pending.push(Message::assistant(reply.content));
                    pending.push(Message::user(results));
                    self.history().append(&mut pending);
                }
                Finish::Complete | Finish::Truncated => {
                    let outcome = if reply.finish == Finish::Complete {
                        Outcome::Complete
                    } else {
                        Outcome::Truncated
                    };
                    // The API refuses a history with an empty reply, or with a
                    // call that the length limit cut off before its result.
                    if !reply.content.is_empty()
                        && !reply.content.iter().any(|b| b["type"] == "tool_use")
                    {
                        pending.push(Message::assistant(reply.content));
                        self.history().append(&mut pending);
                    }
                    return Ok(Answer { outcome, usage });
                }
                Finish::Refused { .. } => {
                    return Ok(Answer {
                        outcome: Outcome::Refused,
                        usage,
                    });
                }
                // The arguments never matched a tool's schema. The reply is
                // useless, but the same request often succeeds.
                Finish::Other { reason } if reason == "schema_enforcement_failed" && !resent => {
                    resent = true;
                }
                Finish::Other { reason } => {
                    return Err(AiError::Decode(format!("unexpected stop: {reason}")));
                }
            }
        }
        Ok(Answer {
            outcome: Outcome::TooLong,
            usage,
        })
    }

    /// One at a time: some tools wait for the user, and two questions at
    /// once would be confusing. Every call gets a result, in one message.
    async fn run_tools(&self, reply: &Reply, host: &impl ToolHost) -> Vec<Value> {
        let mut results = Vec::new();
        for call in reply.tool_calls() {
            let output = if self.tools.iter().any(|t| t.name == call.name) {
                host.call(&call).await
            } else {
                ToolOutput {
                    content: format!("There is no tool named {}.", call.name),
                    is_error: true,
                }
            };
            results.push(tool_result_block(
                &call.id,
                &output.content,
                output.is_error,
            ));
        }
        results
    }
}
