use std::collections::VecDeque;
use std::time::{Duration, Instant};
use tokio::sync::Mutex;
use tokio::time::sleep;

#[derive(Debug, Clone, Copy)]
pub struct RateLimitConfig {
    pub per_second: usize,
    pub per_two_minutes: usize,
}

impl Default for RateLimitConfig {
    fn default() -> Self {
        Self {
            per_second: 20,
            per_two_minutes: 100,
        }
    }
}

pub struct RateLimiter {
    config: RateLimitConfig,
    hits: Mutex<VecDeque<Instant>>,
}

impl RateLimiter {
    pub fn new(config: RateLimitConfig) -> Self {
        Self {
            config,
            hits: Mutex::new(VecDeque::new()),
        }
    }

    pub async fn acquire(&self) {
        loop {
            let wait = {
                let mut hits = self.hits.lock().await;
                let now = Instant::now();
                prune(&mut hits, now);
                if hits.len() >= self.config.per_two_minutes {
                    let oldest = hits.front().copied().unwrap_or(now);
                    Duration::from_secs(120).saturating_sub(now.saturating_duration_since(oldest))
                        + Duration::from_millis(5)
                } else {
                    let recent = hits
                        .iter()
                        .filter(|instant| {
                            now.saturating_duration_since(**instant) < Duration::from_secs(1)
                        })
                        .count();
                    if recent >= self.config.per_second {
                        let window_start = hits
                            .iter()
                            .rev()
                            .nth(self.config.per_second.saturating_sub(1))
                            .copied()
                            .unwrap_or(now);
                        Duration::from_secs(1)
                            .saturating_sub(now.saturating_duration_since(window_start))
                            + Duration::from_millis(5)
                    } else {
                        hits.push_back(now);
                        Duration::ZERO
                    }
                }
            };
            if wait.is_zero() {
                return;
            }
            sleep(wait).await;
        }
    }

    pub async fn wait_retry_after(&self, retry_after_secs: u64) {
        let secs = retry_after_secs.max(1);
        sleep(Duration::from_secs(secs)).await;
    }
}

fn prune(hits: &mut VecDeque<Instant>, now: Instant) {
    while let Some(front) = hits.front() {
        if now.saturating_duration_since(*front) >= Duration::from_secs(120) {
            hits.pop_front();
        } else {
            break;
        }
    }
}

pub fn parse_retry_after(header: Option<&str>) -> u64 {
    header
        .and_then(|value| value.trim().parse::<u64>().ok())
        .unwrap_or(2)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn waits_when_per_second_budget_is_exhausted() {
        let limiter = RateLimiter::new(RateLimitConfig {
            per_second: 2,
            per_two_minutes: 100,
        });
        limiter.acquire().await;
        limiter.acquire().await;
        let start = Instant::now();
        limiter.acquire().await;
        assert!(start.elapsed() >= Duration::from_millis(900));
    }

    #[test]
    fn retry_after_defaults_when_header_missing() {
        assert_eq!(parse_retry_after(Some("7")), 7);
        assert_eq!(parse_retry_after(None), 2);
    }
}
