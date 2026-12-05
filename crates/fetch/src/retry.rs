use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetryPolicy {
    /// Retries after the first attempt. The count starts again whenever an
    /// attempt moved the download forward, so a long file on a flaky link
    /// is not abandoned after five short drops.
    pub max_retries: u32,
    pub base_delay: Duration,
    pub max_delay: Duration,
    /// A `Retry-After` longer than this ends the download instead of waiting.
    pub max_retry_after: Duration,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self {
            max_retries: 5,
            base_delay: Duration::from_secs(1),
            max_delay: Duration::from_secs(60),
            max_retry_after: Duration::from_secs(15 * 60),
        }
    }
}

impl RetryPolicy {
    /// Delay before retry number `retry` (1-based): exponential, capped,
    /// with jitter between half and the full value.
    pub fn backoff(&self, retry: u32) -> Duration {
        let exp = self
            .base_delay
            .saturating_mul(1u32 << retry.saturating_sub(1).min(20));
        let full = exp.min(self.max_delay);
        let mut hasher = RandomState::new().build_hasher();
        hasher.write_u32(retry);
        let fraction = 0.5 + (hasher.finish() % 1000) as f64 / 2000.0;
        full.mul_f64(fraction)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backoff_grows_and_is_capped() {
        let policy = RetryPolicy::default();
        for retry in 1..=10 {
            let full = Duration::from_secs(1u64 << (retry - 1)).min(policy.max_delay);
            let delay = policy.backoff(retry);
            assert!(delay >= full / 2, "retry {retry}: {delay:?}");
            assert!(delay <= full, "retry {retry}: {delay:?}");
        }
        assert!(policy.backoff(u32::MAX) <= policy.max_delay);
    }
}
