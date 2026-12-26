use dashmap::DashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
struct Bucket {
    tokens: f64,
    last_refill: Instant,
}

/// Lightweight in-memory token-bucket rate limiter (zero external dependencies).
#[derive(Clone)]
pub struct RateLimiter {
    buckets: Arc<DashMap<String, Bucket>>,
    login_per_min: f64,
    repeater_per_min: f64,
    mcp_per_min: f64,
}

impl Default for RateLimiter {
    fn default() -> Self {
        let login = std::env::var("ARTEX_RATE_LIMIT_LOGIN_PER_MIN")
            .ok()
            .and_then(|s| s.parse::<f64>().ok())
            .filter(|v| *v > 0.0)
            .unwrap_or(20.0);
        let repeater = std::env::var("ARTEX_RATE_LIMIT_REPEATER_PER_MIN")
            .ok()
            .and_then(|s| s.parse::<f64>().ok())
            .filter(|v| *v > 0.0)
            .unwrap_or(120.0);
        let mcp = std::env::var("ARTEX_RATE_LIMIT_MCP_PER_MIN")
            .ok()
            .and_then(|s| s.parse::<f64>().ok())
            .filter(|v| *v > 0.0)
            .unwrap_or(120.0);
        Self::new(login, repeater, mcp)
    }
}

impl RateLimiter {
    pub fn new(login_per_min: f64, repeater_per_min: f64, mcp_per_min: f64) -> Self {
        Self {
            buckets: Arc::new(DashMap::new()),
            login_per_min: login_per_min.max(1.0),
            repeater_per_min: repeater_per_min.max(1.0),
            mcp_per_min: mcp_per_min.max(1.0),
        }
    }

    pub fn allow_login(&self, key: &str) -> bool {
        self.check(&format!("login:{key}"), self.login_per_min)
    }

    pub fn allow_repeater(&self, key: &str) -> bool {
        self.check(&format!("repeater:{key}"), self.repeater_per_min)
    }

    pub fn allow_mcp(&self, key: &str) -> bool {
        self.check(&format!("mcp:{key}"), self.mcp_per_min)
    }

    pub fn check(&self, key: &str, capacity_per_min: f64) -> bool {
        let now = Instant::now();
        let refill_rate = capacity_per_min / 60.0;
        let mut entry = self.buckets.entry(key.to_string()).or_insert(Bucket {
            tokens: capacity_per_min,
            last_refill: now,
        });
        let elapsed = now.duration_since(entry.last_refill).as_secs_f64();
        if elapsed > 0.0 {
            entry.tokens = (entry.tokens + elapsed * refill_rate).min(capacity_per_min);
            entry.last_refill = now;
        }
        if entry.tokens >= 1.0 {
            entry.tokens -= 1.0;
            true
        } else {
            false
        }
    }

    pub fn prune_idle(&self, max_age: Duration) {
        let now = Instant::now();
        self.buckets.retain(|_, b| now.duration_since(b.last_refill) < max_age);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enforces_token_bucket_limit() {
        let rl = RateLimiter::new(2.0, 10.0, 10.0);
        assert!(rl.allow_login("1.2.3.4"));
        assert!(rl.allow_login("1.2.3.4"));
        assert!(!rl.allow_login("1.2.3.4"));
        assert!(rl.allow_login("5.6.7.8"));
    }
}
