//! Knowledge pipeline: one community page to draft notes for a maintainer.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::types::{Effort, Finish, Message, OutputConfig, Reply, Request, SystemBlock};
use crate::{AiError, vin};

pub const PROMPT: &str = include_str!("../prompts/notes.md");
const MAX_TOKENS: u32 = 16_000;
/// About 50K tokens of page text; longer pages are refused, not cut.
pub const MAX_PAGE_CHARS: usize = 200_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftPoint {
    pub en: String,
    pub uk: String,
    pub source: String,
}

#[derive(Debug, Deserialize)]
struct Draft {
    points: Vec<DraftPoint>,
}

pub fn schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "points": {
                "type": "array",
                "items": {
                    "type": "object",
                    "properties": {
                        "en": { "type": "string" },
                        "uk": { "type": "string" },
                        "source": { "type": "string" }
                    },
                    "required": ["en", "uk", "source"],
                    "additionalProperties": false
                }
            }
        },
        "required": ["points"],
        "additionalProperties": false
    })
}

pub fn request(
    model: &str,
    url: &str,
    applies_to: &str,
    page_text: &str,
) -> Result<Request, AiError> {
    if page_text.chars().count() > MAX_PAGE_CHARS {
        return Err(AiError::TooLarge);
    }
    let body = format!(
        "Page URL: {url}\nApplies to: {applies_to}\n\nPage text:\n\n{}",
        vin::redact(page_text)
    );
    Ok(
        Request::new(model, MAX_TOKENS, vec![Message::user_text(body)])
            .system(vec![SystemBlock::text(PROMPT)])
            .output(OutputConfig::effort(Effort::Low).json_schema(schema())),
    )
}

/// Points whose source is not the page are dropped: a draft may only cite
/// what was fetched.
pub fn parse(reply: &Reply, url: &str) -> Result<Vec<DraftPoint>, AiError> {
    match &reply.finish {
        Finish::Complete => {}
        Finish::Refused { category, .. } => {
            return Err(AiError::Stream {
                kind: "refusal".to_owned(),
                message: category.clone().unwrap_or_default(),
            });
        }
        Finish::Truncated => return Err(AiError::Decode("the reply was cut off".to_owned())),
        Finish::Other { reason } => return Err(AiError::Decode(format!("stop reason {reason}"))),
    }
    let draft: Draft = serde_json::from_str(reply.text().trim())
        .map_err(|e| AiError::Decode(format!("notes: {e}")))?;
    Ok(draft
        .points
        .into_iter()
        .map(|p| DraftPoint {
            en: p.en.trim().to_owned(),
            uk: p.uk.trim().to_owned(),
            source: p.source.trim().to_owned(),
        })
        .filter(|p| !p.en.is_empty() && !p.uk.is_empty())
        .filter(|p| {
            p.source == url
                || p.source
                    .strip_prefix(url)
                    .is_some_and(|r| r.starts_with('#'))
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{Usage, text_block};

    #[test]
    fn keeps_only_points_citing_the_page() {
        let url = "https://example.org/t/1";
        let text = json!({ "points": [
            { "en": "A", "uk": "А", "source": url },
            { "en": "B", "uk": "Б", "source": "https://example.org/t/1#c5" },
            { "en": "C", "uk": "В", "source": "https://other.example/x" },
            { "en": "D", "uk": "Г", "source": "https://example.org/t/10" },
            { "en": " ", "uk": "Д", "source": url }
        ]})
        .to_string();
        let reply = Reply {
            model: String::new(),
            content: vec![text_block(text)],
            finish: Finish::Complete,
            usage: Usage::default(),
        };
        let points = parse(&reply, url).unwrap();
        assert_eq!(
            points.iter().map(|p| p.en.as_str()).collect::<Vec<_>>(),
            ["A", "B"]
        );
    }

    #[test]
    fn long_pages_are_refused_not_cut() {
        let page = "x".repeat(MAX_PAGE_CHARS + 1);
        assert_eq!(
            request("m", "u", "mib2_high", &page).unwrap_err(),
            AiError::TooLarge
        );
    }
}
