//! Rate limiting (02 §10): Redis sliding window (sorted set). Same numbers as the live Worker.
use crate::http::error::ApiError;
use redis::aio::ConnectionManager;
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Copy, Debug)]
pub struct Limit {
    pub scope: &'static str,
    pub max: u64,
    pub window_secs: u64,
}

/// 10 attempts / 15 min per IP on /auth/* (02 §3).
pub const AUTH: Limit = Limit {
    scope: "auth",
    max: 10,
    window_secs: 15 * 60,
};
/// Anonymous public scans: 10/hour/IP (Phase 1 endpoint; constant kept here).
pub const PUBLIC_SCAN: Limit = Limit {
    scope: "public_scan",
    max: 10,
    window_secs: 3600,
};
/// Lead capture: 20/hour/IP/site.
pub const PUBLIC_LEADS: Limit = Limit {
    scope: "public_leads",
    max: 20,
    window_secs: 3600,
};

#[derive(Debug, Clone, Copy)]
pub struct Decision {
    pub allowed: bool,
    pub limit: u64,
    pub remaining: u64,
    pub retry_after_secs: u64,
}

#[allow(clippy::large_enum_variant)] // one long-lived instance per process
pub enum RateLimiter {
    /// (connection, key prefix — `rl` in production, unique per test run)
    Redis(ConnectionManager, String),
    /// Single-process fallback (tests / no REDIS_URL in dev). Not for multi-instance prod.
    Memory(Mutex<HashMap<String, Vec<u128>>>),
}

fn now_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
}

impl RateLimiter {
    pub fn memory() -> Self {
        RateLimiter::Memory(Mutex::new(HashMap::new()))
    }

    pub async fn check(&self, limit: Limit, id: &str) -> Result<Decision, ApiError> {
        let now = now_ms();
        let window_ms = (limit.window_secs as u128) * 1000;
        match self {
            RateLimiter::Redis(cm, prefix) => {
                let key = format!("{}:{}:{}", prefix, limit.scope, id);
                let mut cm = cm.clone();
                let member = format!("{}-{}", now, uuid::Uuid::now_v7().simple());
                // sliding window: drop old, add current, count, expire — atomically
                let (count, oldest): (u64, Vec<(String, f64)>) = redis::pipe()
                    .atomic()
                    .cmd("ZREMRANGEBYSCORE")
                    .arg(&key)
                    .arg(0)
                    .arg(now.saturating_sub(window_ms) as f64)
                    .ignore()
                    .cmd("ZADD")
                    .arg(&key)
                    .arg(now as f64)
                    .arg(&member)
                    .ignore()
                    .cmd("ZCARD")
                    .arg(&key)
                    .cmd("PEXPIRE")
                    .arg(&key)
                    .arg(window_ms as u64)
                    .ignore()
                    .cmd("ZRANGE")
                    .arg(&key)
                    .arg(0)
                    .arg(0)
                    .arg("WITHSCORES")
                    .query_async(&mut cm)
                    .await?;
                Ok(decide(limit, count, oldest.first().map(|(_, s)| *s as u128), now))
            }
            RateLimiter::Memory(m) => {
                let key = format!("{}:{}", limit.scope, id);
                let mut map = m.lock().expect("rate limiter mutex");
                let v = map.entry(key).or_default();
                v.retain(|t| *t + window_ms > now);
                v.push(now);
                let count = v.len() as u64;
                Ok(decide(limit, count, v.first().copied(), now))
            }
        }
    }

    /// Check and turn a denial into `429 rate_limited` with Retry-After.
    pub async fn enforce(&self, limit: Limit, id: &str) -> Result<Decision, ApiError> {
        let d = self.check(limit, id).await?;
        if !d.allowed {
            return Err(ApiError::RateLimited {
                retry_after_seconds: d.retry_after_secs.max(1),
            });
        }
        Ok(d)
    }
}

fn decide(limit: Limit, count: u64, oldest_ms: Option<u128>, now: u128) -> Decision {
    let window_ms = (limit.window_secs as u128) * 1000;
    let allowed = count <= limit.max;
    let retry = match (allowed, oldest_ms) {
        (false, Some(o)) => ((o + window_ms).saturating_sub(now).div_ceil(1000) as u64).max(1),
        (false, None) => limit.window_secs,
        _ => 0,
    };
    Decision {
        allowed,
        limit: limit.max,
        remaining: limit.max.saturating_sub(count),
        retry_after_secs: retry,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn memory_limiter_blocks_after_max() {
        let rl = RateLimiter::memory();
        for _ in 0..10 {
            assert!(rl.check(AUTH, "1.2.3.4").await.unwrap().allowed);
        }
        let d = rl.check(AUTH, "1.2.3.4").await.unwrap();
        assert!(!d.allowed);
        assert!(d.retry_after_secs > 0 && d.retry_after_secs <= 900);
        assert!(rl.check(AUTH, "5.6.7.8").await.unwrap().allowed);
    }
}
