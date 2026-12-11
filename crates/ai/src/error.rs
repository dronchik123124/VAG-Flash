use std::time::Duration;

/// Messages never contain the API key: request errors are reduced to their
/// kind before they get here.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AiError {
    #[error("the API key was rejected")]
    InvalidKey,
    #[error("the API key is not allowed to do this")]
    Permission,
    #[error("billing problem on the API account")]
    Billing,
    #[error("model not found or not available: {message}")]
    NotFound { message: String },
    #[error("rate limited")]
    RateLimited { retry_after: Option<Duration> },
    #[error("the API is overloaded")]
    Overloaded,
    #[error("server error {status}")]
    Server { status: u16 },
    #[error("bad request: {message}")]
    BadRequest { message: String },
    #[error("request too large")]
    TooLarge,
    #[error("unexpected HTTP status {status}")]
    Status { status: u16 },
    #[error("the request timed out")]
    Timeout,
    #[error("network error: {0}")]
    Network(String),
    #[error("unreadable response: {0}")]
    Decode(String),
    /// An `error` event in the middle of a stream.
    #[error("stream error {kind}: {message}")]
    Stream { kind: String, message: String },
}

impl AiError {
    /// Stable code for the UI's `error.<code>` messages.
    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidKey => "ai_invalid_key",
            Self::Permission => "ai_permission",
            Self::Billing => "ai_billing",
            Self::NotFound { .. } => "ai_not_found",
            Self::RateLimited { .. } => "ai_rate_limited",
            Self::Overloaded => "ai_overloaded",
            Self::Server { .. } => "ai_server",
            Self::BadRequest { .. } => "ai_bad_request",
            Self::TooLarge => "ai_too_large",
            Self::Status { .. } => "ai_status",
            Self::Timeout => "ai_timeout",
            Self::Network(_) => "ai_network",
            Self::Decode(_) => "ai_decode",
            Self::Stream { .. } => "ai_stream",
        }
    }

    /// 5xx and overload are retried; 4xx never are.
    pub(crate) fn retryable(&self) -> bool {
        matches!(self, Self::Overloaded | Self::Server { .. } | Self::Timeout)
    }

    pub(crate) fn from_status(status: u16, body: &str, retry_after: Option<Duration>) -> Self {
        let message = serde_json::from_str::<serde_json::Value>(body)
            .ok()
            .and_then(|v| v["error"]["message"].as_str().map(str::to_owned))
            .unwrap_or_default();
        match status {
            400 => Self::BadRequest { message },
            401 => Self::InvalidKey,
            402 => Self::Billing,
            403 => Self::Permission,
            404 => Self::NotFound { message },
            413 => Self::TooLarge,
            429 => Self::RateLimited { retry_after },
            529 => Self::Overloaded,
            500..=599 => Self::Server { status },
            _ => Self::Status { status },
        }
    }

    /// `kind` is the API's `error.type` from a stream `error` event.
    pub(crate) fn from_stream_event(kind: &str, message: &str) -> Self {
        match kind {
            "overloaded_error" => Self::Overloaded,
            "api_error" => Self::Server { status: 500 },
            "rate_limit_error" => Self::RateLimited { retry_after: None },
            _ => Self::Stream {
                kind: kind.to_owned(),
                message: message.to_owned(),
            },
        }
    }
}

pub(crate) fn from_reqwest(err: &reqwest::Error) -> AiError {
    if err.is_timeout() {
        AiError::Timeout
    } else if err.is_decode() || err.is_body() {
        AiError::Decode(without_url(err))
    } else {
        AiError::Network(without_url(err))
    }
}

/// reqwest errors print the URL; ours has no secrets, but keep messages short.
fn without_url(err: &reqwest::Error) -> String {
    let mut text = err.to_string();
    if let Some(url) = err.url() {
        text = text.replace(url.as_str(), "<api>");
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn statuses_map_to_kinds() {
        let body = r#"{"type":"error","error":{"type":"invalid_request_error","message":"bad"}}"#;
        assert_eq!(
            AiError::from_status(400, body, None),
            AiError::BadRequest {
                message: "bad".into()
            }
        );
        assert_eq!(AiError::from_status(401, "", None), AiError::InvalidKey);
        assert_eq!(AiError::from_status(403, "", None), AiError::Permission);
        assert_eq!(
            AiError::from_status(429, "", Some(Duration::from_secs(3))),
            AiError::RateLimited {
                retry_after: Some(Duration::from_secs(3))
            }
        );
        assert_eq!(AiError::from_status(529, "", None), AiError::Overloaded);
        assert_eq!(
            AiError::from_status(503, "", None),
            AiError::Server { status: 503 }
        );
        assert!(AiError::from_status(503, "", None).retryable());
        assert!(!AiError::from_status(400, "", None).retryable());
        assert!(!AiError::from_status(429, "", None).retryable());
    }
}
