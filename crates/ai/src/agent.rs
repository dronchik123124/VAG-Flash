//! The in-app agent: a conversation in which the model may call the app's
//! own tools before it answers. The tools, and what each of them is allowed
//! to do, belong to the app; this module only runs the loop.

use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use serde_json::Value;

use crate::client::{ApiKey, Client};
use crate::error::AiError;
use crate::stream::{Progress, WebEvent};
use crate::types::{
    Effort, Finish, Message, OutputConfig, Reply, Request, SystemBlock, Tool, ToolCall, Usage,
    has_open_server_call, text_block, tool_result_block, web_tools,
};
use crate::vin;

pub const PROMPT: &str = include_str!("../prompts/agent.md");
const MAX_TOKENS: u32 = 16_000;
/// Requests per question. A normal answer takes two to four.
pub const MAX_ROUNDS: usize = 16;
/// Per question. Every photo stays in the conversation and is paid for again
/// with each later question.
pub const MAX_PHOTOS: usize = 10;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolOutput {
    pub content: String,
    pub is_error: bool,
}

/// Runs one tool call. Asking the user first, where a tool needs that, is
/// part of running it.
pub trait ToolHost: Sync {
    fn call(&self, call: &ToolCall) -> impl Future<Output = ToolOutput> + Send;

    /// The model looks something up on the internet. The app cannot step in;
    /// it only shows this to the user.
    fn web(&self, _event: WebEvent) {}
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
    /// Image blocks from [`crate::photo::attachment`], at most [`MAX_PHOTOS`].
    pub photos: Vec<Value>,
}

/// The transcript only ever grows: the API ties the model's reasoning to
/// everything sent before it and refuses a history that was edited. It is
/// shared so that a cancelled question keeps the tool calls already made.
#[derive(Debug, Clone)]
pub struct Agent {
    model: String,
    tools: Vec<Tool>,
    web: Arc<AtomicBool>,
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
            web: Arc::default(),
            history: Arc::default(),
        }
    }

    /// Lets the model search the internet and read pages.
    #[must_use]
    pub fn with_web(self) -> Self {
        self.web.store(true, Ordering::Relaxed);
        self
    }

    /// An organization can turn these tools off, and then every request that
    /// names them is refused. The assistant works without them, but the list
    /// of tools may change only before the conversation has begun.
    fn drop_web(&self, error: &AiError) -> bool {
        let refused = matches!(error, AiError::BadRequest { message }
            if message.contains("not enabled") && message.to_lowercase().contains("web"));
        refused && self.history().is_empty() && self.web.swap(false, Ordering::Relaxed)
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
            .web(if self.web.load(Ordering::Relaxed) {
                web_tools()
            } else {
                Vec::new()
            })
            .system(vec![SystemBlock::text(PROMPT).cached()])
            .cache_conversation()
            .output(OutputConfig::effort(Effort::Medium))
    }

    /// Answers one question. VINs are removed from its text first; photos
    /// are sent as they are.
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
        let several = question.photos.len() > 1;
        for (i, photo) in question.photos.into_iter().enumerate() {
            // Gives both sides a name for each: "on the second photo".
            if several {
                content.push(text_block(format!("Photo {}:", i + 1)));
            }
            content.push(photo);
        }
        content.push(text_block(vin::redact(question.text)));
        // Not kept until a reply to it is: a refused or failed question
        // leaves the conversation as it was.
        let mut pending = vec![Message::user(content)];
        let mut usage = Usage::default();
        let mut resent = false;
        for _ in 0..MAX_ROUNDS {
            let mut messages = self.history().clone();
            messages.extend(pending.iter().cloned());
            let sent = client
                .stream(key, &self.request(messages), |progress| match progress {
                    Progress::Text(text) => on_text(&text),
                    Progress::Web(event) => host.web(event),
                })
                .await;
            let mut reply = match sent {
                Err(e) if pending.len() == 1 && self.drop_web(&e) => continue,
                other => other?,
            };
            add(&mut usage, &reply.usage);
            reply.drop_declined();
            match &reply.finish {
                Finish::ToolUse => {
                    let results = self.run_tools(&reply, host).await;
                    pending.push(Message::assistant(reply.content));
                    pending.push(Message::user(results));
                    // A search asked for together with the app's tools runs
                    // only with the next request. Until then this is no place
                    // for another question, so it is not remembered yet.
                    if !has_open_server_call(pending.iter().flat_map(|m| &m.content)) {
                        self.history().append(&mut pending);
                    }
                }
                Finish::Paused => pending.push(Message::assistant(reply.content)),
                Finish::Complete | Finish::Truncated => {
                    let outcome = if reply.finish == Finish::Complete {
                        Outcome::Complete
                    } else {
                        Outcome::Truncated
                    };
                    // The API refuses a history with an empty reply, or with a
                    // call that the length limit cut off before its result.
                    let cut = reply.content.iter().any(|b| b["type"] == "tool_use");
                    if !reply.content.is_empty() && !cut {
                        pending.push(Message::assistant(reply.content));
                        if !has_open_server_call(pending.iter().flat_map(|m| &m.content)) {
                            self.history().append(&mut pending);
                        }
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
