use std::sync::Mutex;
use std::time::Duration;

use tokio::time::Instant;

/// Token bucket shared by all downloads. The bucket holds one second of
/// traffic; a caller takes what it needs and sleeps off any debt, so
/// concurrent downloads share the limit instead of each getting it.
#[derive(Debug)]
pub struct RateLimiter {
    bucket: Mutex<Bucket>,
}

#[derive(Debug)]
struct Bucket {
    rate: Option<u64>,
    tokens: f64,
    last: Instant,
}

impl RateLimiter {
    /// `rate` in bytes per second; `None` means unlimited.
    pub fn new(rate: Option<u64>) -> Self {
        let rate = rate.filter(|r| *r > 0);
        Self {
            bucket: Mutex::new(Bucket {
                rate,
                tokens: rate.unwrap_or(0) as f64,
                last: Instant::now(),
            }),
        }
    }

    pub fn set_rate(&self, rate: Option<u64>) {
        let rate = rate.filter(|r| *r > 0);
        let mut bucket = self.lock();
        bucket.rate = rate;
        bucket.tokens = bucket.tokens.min(rate.unwrap_or(0) as f64);
        bucket.last = Instant::now();
    }

    pub fn rate(&self) -> Option<u64> {
        self.lock().rate
    }

    pub async fn acquire(&self, bytes: u64) {
        let wait = {
            let mut bucket = self.lock();
            let Some(rate) = bucket.rate else {
                return;
            };
            let now = Instant::now();
            let elapsed = now.duration_since(bucket.last).as_secs_f64();
            bucket.last = now;
            let rate = rate as f64;
            bucket.tokens = (bucket.tokens + elapsed * rate).min(rate) - bytes as f64;
            if bucket.tokens >= 0.0 {
                return;
            }
            Duration::from_secs_f64(-bucket.tokens / rate)
        };
        tokio::time::sleep(wait).await;
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Bucket> {
        self.bucket.lock().unwrap_or_else(|e| e.into_inner())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn limits_throughput() {
        let limiter = RateLimiter::new(Some(100_000));
        let start = Instant::now();
        for _ in 0..30 {
            limiter.acquire(10_000).await;
        }
        // 300 kB at 100 kB/s with a 100 kB burst: about two seconds.
        let elapsed = start.elapsed();
        assert!(elapsed >= Duration::from_millis(1990), "{elapsed:?}");
        assert!(elapsed <= Duration::from_millis(2100), "{elapsed:?}");
    }

    #[tokio::test(start_paused = true)]
    async fn unlimited_never_waits() {
        let limiter = RateLimiter::new(None);
        let start = Instant::now();
        limiter.acquire(u64::MAX).await;
        assert_eq!(start.elapsed(), Duration::ZERO);
    }

    #[tokio::test(start_paused = true)]
    async fn rate_can_change() {
        let limiter = RateLimiter::new(Some(1000));
        limiter.acquire(1000).await;
        limiter.set_rate(None);
        let start = Instant::now();
        limiter.acquire(1_000_000).await;
        assert_eq!(start.elapsed(), Duration::ZERO);
        assert_eq!(limiter.rate(), None);
    }
}
