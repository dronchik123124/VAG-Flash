//! Messages API client and the AI tasks built on it (PLAN §5.9).
//!
//! Every task here explains, extracts, summarises or, in [`agent`], calls the
//! tools the app gives it and searches the internet. Nothing in this crate
//! chooses packages or writes to a drive; the compatibility engine alone
//! decides what is offered.

pub mod agent;
mod client;
mod error;
pub mod explain;
pub mod notes;
pub mod photo;
mod stream;
mod types;
pub mod vin;

pub use client::{ApiKey, Client, ClientConfig, KeyError};
pub use error::AiError;
pub use stream::{Progress, WebEvent, WebPage};
pub use types::{
    Effort, Finish, Message, OutputConfig, Reply, Request, Role, SystemBlock, Tool, ToolCall,
    Usage, image_block, text_block, tool_result_block,
};

/// Reviewed on every API version release; see
/// https://platform.claude.com/docs/en/api/versioning
pub const API_VERSION: &str = "2026-10-21";
pub const DEFAULT_BASE_URL: &str = "https://api.anthropic.com";
pub const DEFAULT_MODEL: &str = "claude-haiku-5-5";
/// Models the settings offer. Haiku is the default because every task here
/// is extraction or short grounded answers.
pub const MODELS: &[&str] = &["claude-haiku-5-5", "claude-sonnet-5-6", "claude-opus-5-6"];

pub fn is_known_model(model: &str) -> bool {
    MODELS.contains(&model)
}

/// The model a saved setting means now: a retired choice moves to its
/// successor instead of falling back to the default.
pub fn current_model(saved: &str) -> Option<&'static str> {
    let wanted = match saved {
        "claude-sonnet-5-5" => "claude-sonnet-5-6",
        "claude-opus-5-5" => "claude-opus-5-6",
        other => other,
    };
    MODELS.iter().find(|m| **m == wanted).copied()
}
