//! Task 1: read the version screen from a photo.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::types::{
    Effort, Finish, Message, OutputConfig, Reply, Request, image_block, text_block,
};
use crate::{AiError, vin};

pub const PROMPT: &str = include_str!("../prompts/photo.md");
/// The API's limit for one base64 image, decoded.
pub const MAX_IMAGE_BYTES: usize = 5 * 1024 * 1024;
pub const MEDIA_TYPES: &[&str] = &["image/jpeg", "image/png", "image/webp"];
/// Thinking counts against this too.
const MAX_TOKENS: u32 = 4096;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Confidence {
    High,
    Medium,
    Low,
}

/// What the model read, before any checks of our own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reading {
    pub train: Option<String>,
    pub mu_version: Option<String>,
    pub hardware_part_numbers: Vec<String>,
    pub software_part_number: Option<String>,
    pub confidence: Confidence,
    pub unreadable_reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Read(Reading),
    Refused { category: Option<String> },
}

fn nullable_string() -> Value {
    json!({ "anyOf": [{ "type": "string" }, { "type": "null" }] })
}

pub fn schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "train": nullable_string(),
            "mu_version": nullable_string(),
            "hardware_part_numbers": { "type": "array", "items": { "type": "string" } },
            "software_part_number": nullable_string(),
            "confidence": { "type": "string", "enum": ["high", "medium", "low"] },
            "unreadable_reason": nullable_string()
        },
        "required": [
            "train", "mu_version", "hardware_part_numbers",
            "software_part_number", "confidence", "unreadable_reason"
        ],
        "additionalProperties": false
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ImageError {
    #[error("unsupported image type")]
    MediaType,
    #[error("image too large")]
    TooLarge,
    #[error("image is empty")]
    Empty,
}

/// A checked image block. `base64` is the image without a data-URL prefix.
pub fn attachment(media_type: &str, base64: &str) -> Result<Value, ImageError> {
    if !MEDIA_TYPES.contains(&media_type) {
        return Err(ImageError::MediaType);
    }
    if base64.is_empty() {
        return Err(ImageError::Empty);
    }
    // Four base64 characters carry three bytes.
    if base64.len() / 4 * 3 > MAX_IMAGE_BYTES {
        return Err(ImageError::TooLarge);
    }
    Ok(image_block(media_type, base64))
}

pub fn request(model: &str, media_type: &str, base64: &str) -> Result<Request, ImageError> {
    let message = Message::user(vec![attachment(media_type, base64)?, text_block(PROMPT)]);
    Ok(Request::new(model, MAX_TOKENS, vec![message])
        .output(OutputConfig::effort(Effort::Low).json_schema(schema())))
}

pub fn parse(reply: &Reply) -> Result<Outcome, AiError> {
    match &reply.finish {
        Finish::Refused { category, .. } => {
            return Ok(Outcome::Refused {
                category: category.clone(),
            });
        }
        Finish::Truncated => return Err(AiError::Decode("the reply was cut off".to_owned())),
        Finish::Complete => {}
        other => return Err(AiError::Decode(format!("stop reason {other:?}"))),
    }
    let mut reading: Reading = serde_json::from_str(reply.text().trim())
        .map_err(|e| AiError::Decode(format!("photo reading: {e}")))?;
    let clean = |v: Option<String>| {
        v.map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty() && vin::redact(s) == *s)
    };
    reading.train = clean(reading.train);
    reading.mu_version = clean(reading.mu_version);
    reading.software_part_number = clean(reading.software_part_number);
    reading.hardware_part_numbers = reading
        .hardware_part_numbers
        .into_iter()
        .filter_map(|p| clean(Some(p)))
        .collect();
    Ok(Outcome::Read(reading))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::Usage;

    fn reply(text: &str, finish: Finish) -> Reply {
        Reply {
            model: String::new(),
            content: vec![text_block(text)],
            finish,
            usage: Usage::default(),
        }
    }

    #[test]
    fn request_carries_image_schema_and_low_effort() {
        let req = request("claude-haiku-5-5", "image/jpeg", "QUJD").unwrap();
        let json = serde_json::to_value(&req).unwrap();
        assert_eq!(json["messages"][0]["content"][0]["type"], "image");
        assert_eq!(json["messages"][0]["content"][0]["source"]["data"], "QUJD");
        assert_eq!(json["output_config"]["effort"], "low");
        assert_eq!(
            json["output_config"]["format"]["schema"]["additionalProperties"],
            false
        );
        assert_eq!(
            request("m", "image/gif", "QUJD").unwrap_err(),
            ImageError::MediaType
        );
        assert_eq!(
            request("m", "image/png", "").unwrap_err(),
            ImageError::Empty
        );
        let big = "A".repeat(MAX_IMAGE_BYTES / 3 * 4 + 8);
        assert_eq!(
            request("m", "image/png", &big).unwrap_err(),
            ImageError::TooLarge
        );
    }

    #[test]
    fn parses_and_cleans_a_reading() {
        let text = r#"{"train":" MHI2_ER_VWG11_K3342 ","mu_version":"MU1329",
            "hardware_part_numbers":["3G0035816",""],"software_part_number":"SAMPLEVN000000001",
            "confidence":"medium","unreadable_reason":null}"#;
        let Outcome::Read(r) = parse(&reply(text, Finish::Complete)).unwrap() else {
            panic!("expected a reading")
        };
        assert_eq!(r.train.as_deref(), Some("MHI2_ER_VWG11_K3342"));
        assert_eq!(r.hardware_part_numbers, vec!["3G0035816"]);
        // A VIN in any field is dropped, never shown or kept.
        assert_eq!(r.software_part_number, None);
        assert_eq!(r.confidence, Confidence::Medium);
    }

    #[test]
    fn refusal_truncation_and_garbage() {
        let refused = Finish::Refused {
            category: Some("cyber".into()),
            explanation: None,
        };
        assert_eq!(
            parse(&reply("", refused)).unwrap(),
            Outcome::Refused {
                category: Some("cyber".into())
            }
        );
        assert_eq!(
            parse(&reply("{", Finish::Truncated)).unwrap_err().code(),
            "ai_decode"
        );
        assert_eq!(
            parse(&reply("not json", Finish::Complete))
                .unwrap_err()
                .code(),
            "ai_decode"
        );
    }
}
