use std::collections::hash_map::RandomState;
use std::fmt;
use std::hash::{BuildHasher, Hasher};
use std::time::Duration;

use reqwest::header::{HeaderMap, HeaderValue};

use crate::error::{AiError, from_reqwest};
use crate::stream::{self, Progress};
use crate::types::{RawResponse, Reply, Request, fallback_for};
use crate::{API_VERSION, DEFAULT_BASE_URL};

const FALLBACK_BETA: &str = "server-side-fallback-2026-07-01";
/// Longest `retry-after` on a 529 that is waited for before giving up.
const MAX_RETRY_AFTER: Duration = Duration::from_secs(30);

/// The key never appears in `Debug` output and is not `Serialize`, so it
/// cannot leak through logs or IPC by accident.
#[derive(Clone)]
pub struct ApiKey(String);

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum KeyError {
    #[error("the key is empty")]
    Empty,
    #[error("the key contains spaces or control characters")]
    Malformed,
    #[error("the key is too long")]
    TooLong,
}

impl ApiKey {
    pub fn new(key: &str) -> Result<Self, KeyError> {
        let key = key.trim();
        if key.is_empty() {
            return Err(KeyError::Empty);
        }
        if key.len() > 512 {
            return Err(KeyError::TooLong);
        }
        if key.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return Err(KeyError::Malformed);
        }
        Ok(Self(key.to_owned()))
    }

    /// For the keychain layer only.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for ApiKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ApiKey(<redacted>)")
    }
}

#[derive(Debug, Clone)]
pub struct ClientConfig {
    pub base_url: String,
    /// Whole-request limit for non-streaming calls.
    pub request_timeout: Duration,
    /// Longest silence between stream chunks; the API sends pings meanwhile.
    pub stream_idle_timeout: Duration,
    pub connect_timeout: Duration,
    pub max_retries: u32,
    pub retry_base: Duration,
    pub user_agent: String,
}

impl Default for ClientConfig {
    fn default() -> Self {
        Self {
            base_url: DEFAULT_BASE_URL.to_owned(),
            request_timeout: Duration::from_secs(120),
            stream_idle_timeout: Duration::from_secs(90),
            connect_timeout: Duration::from_secs(15),
            max_retries: 3,
            retry_base: Duration::from_secs(1),
            user_agent: concat!("VAG-FIX/", env!("CARGO_PKG_VERSION")).to_owned(),
        }
    }
}

/// Holds no key: each call takes one, read from the keychain by the caller.
#[derive(Debug, Clone)]
pub struct Client {
    http: reqwest::Client,
    stream_http: reqwest::Client,
    config: ClientConfig,
}

impl Client {
    pub fn new(config: ClientConfig) -> Result<Self, AiError> {
        let build = |timeout: Option<Duration>, read: Option<Duration>| {
            let mut builder = reqwest::Client::builder()
                .user_agent(config.user_agent.clone())
                .connect_timeout(config.connect_timeout);
            if let Some(t) = timeout {
                builder = builder.timeout(t);
            }
            if let Some(t) = read {
                builder = builder.read_timeout(t);
            }
            builder.build().map_err(|e| from_reqwest(&e))
        };
        Ok(Self {
            http: build(Some(config.request_timeout), None)?,
            stream_http: build(None, Some(config.stream_idle_timeout))?,
            config,
        })
    }

    fn url(&self, path: &str) -> String {
        format!("{}{path}", self.config.base_url.trim_end_matches('/'))
    }

    /// Sends the request and retries overload and server errors with backoff.
    async fn send(
        &self,
        http: &reqwest::Client,
        key: &ApiKey,
        request: &Request,
        stream: bool,
    ) -> Result<reqwest::Response, AiError> {
        let mut request = request.clone();
        request.stream = stream;
        request.fallbacks = fallback_for(&request.model);
        let body = serde_json::to_vec(&request).map_err(|e| AiError::Decode(e.to_string()))?;
        let mut headers = auth_headers(key)?;
        headers.insert("content-type", HeaderValue::from_static("application/json"));
        if request.fallbacks.is_some() {
            headers.insert("anthropic-beta", HeaderValue::from_static(FALLBACK_BETA));
        }
        let mut attempt = 0;
        loop {
            let result = http
                .post(self.url("/v1/messages"))
                .headers(headers.clone())
                .body(body.clone())
                .send()
                .await;
            let error = match result {
                Ok(response) if response.status().is_success() => return Ok(response),
                Ok(response) => {
                    let status = response.status().as_u16();
                    let retry_after = retry_after(response.headers());
                    let text = response.text().await.unwrap_or_default();
                    (
                        AiError::from_status(status, &text, retry_after),
                        retry_after,
                    )
                }
                Err(e) => (from_reqwest(&e), None),
            };
            attempt += 1;
            if !error.0.retryable() || attempt > self.config.max_retries {
                return Err(error.0);
            }
            let wait = match error.1 {
                Some(after) if after <= MAX_RETRY_AFTER => after,
                _ => self.backoff(attempt),
            };
            tokio::time::sleep(wait).await;
        }
    }

    /// Exponential from `retry_base`, with jitter between half and the full value.
    fn backoff(&self, attempt: u32) -> Duration {
        let full = self
            .config
            .retry_base
            .saturating_mul(1u32 << attempt.saturating_sub(1).min(10));
        let mut hasher = RandomState::new().build_hasher();
        hasher.write_u32(attempt);
        full.mul_f64(0.5 + (hasher.finish() % 1000) as f64 / 2000.0)
    }

    pub async fn create(&self, key: &ApiKey, request: &Request) -> Result<Reply, AiError> {
        let response = self.send(&self.http, key, request, false).await?;
        let bytes = response.bytes().await.map_err(|e| from_reqwest(&e))?;
        let raw: RawResponse =
            serde_json::from_slice(&bytes).map_err(|e| AiError::Decode(e.to_string()))?;
        Ok(raw.into())
    }

    /// Streams the reply. `on_progress` gets each piece of visible text and
    /// each look at the internet as it happens; the returned reply is the
    /// whole message.
    pub async fn stream(
        &self,
        key: &ApiKey,
        request: &Request,
        on_progress: impl FnMut(Progress),
    ) -> Result<Reply, AiError> {
        let response = self.send(&self.stream_http, key, request, true).await?;
        stream::read(response, on_progress).await
    }

    /// Checks the key and that `model` is available to it. Costs no tokens.
    pub async fn check_model(&self, key: &ApiKey, model: &str) -> Result<(), AiError> {
        let headers = auth_headers(key)?;
        let response = self
            .http
            .get(self.url(&format!("/v1/models/{model}")))
            .headers(headers)
            .send()
            .await
            .map_err(|e| from_reqwest(&e))?;
        if response.status().is_success() {
            return Ok(());
        }
        let status = response.status().as_u16();
        let retry_after = retry_after(response.headers());
        let text = response.text().await.unwrap_or_default();
        Err(AiError::from_status(status, &text, retry_after))
    }
}

fn auth_headers(key: &ApiKey) -> Result<HeaderMap, AiError> {
    let mut headers = HeaderMap::new();
    let mut secret = HeaderValue::from_str(key.expose()).map_err(|_| AiError::InvalidKey)?;
    secret.set_sensitive(true);
    headers.insert("x-api-key", secret);
    headers.insert("anthropic-version", HeaderValue::from_static(API_VERSION));
    Ok(headers)
}

fn retry_after(headers: &HeaderMap) -> Option<Duration> {
    headers
        .get("retry-after")?
        .to_str()
        .ok()?
        .trim()
        .parse::<u64>()
        .ok()
        .map(Duration::from_secs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_is_redacted_and_checked() {
        let key = ApiKey::new("  sk-ant-secret  ").unwrap();
        assert_eq!(key.expose(), "sk-ant-secret");
        assert_eq!(format!("{key:?}"), "ApiKey(<redacted>)");
        assert_eq!(ApiKey::new(" ").unwrap_err(), KeyError::Empty);
        assert_eq!(ApiKey::new("a b").unwrap_err(), KeyError::Malformed);
        assert_eq!(
            ApiKey::new(&"a".repeat(600)).unwrap_err(),
            KeyError::TooLong
        );
    }

    #[test]
    fn client_debug_has_no_key() {
        let client = Client::new(ClientConfig::default()).unwrap();
        assert!(!format!("{client:?}").contains("sk-"));
    }
}
