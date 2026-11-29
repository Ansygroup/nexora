use crate::config::Config;
use crate::events::relay::RelayMetrics;
use crate::modules::notifications::{mailer_from_config, Mailer, MemoryMailer};
use crate::ratelimit::RateLimiter;
use redis::aio::ConnectionManager;
use sqlx::PgPool;
use std::sync::Arc;

#[derive(Clone)]
pub struct AppState {
    pub cfg: Arc<Config>,
    /// nexora_app pool (RLS enforced)
    pub db: PgPool,
    /// nexora_worker pool (relay, scheduler, consumers, internal API)
    pub worker_db: PgPool,
    pub redis: Option<ConnectionManager>,
    pub ratelimit: Arc<RateLimiter>,
    pub mailer: Arc<dyn Mailer>,
    /// Some(..) only with EMAIL_PROVIDER=memory (tests)
    pub memory_mailer: Option<MemoryMailer>,
    pub relay_metrics: Arc<RelayMetrics>,
}

impl AppState {
    pub async fn build(cfg: Config) -> anyhow::Result<Self> {
        let db = crate::db::connect(&cfg.database_url, 20).await?;
        let worker_db = crate::db::connect(&cfg.database_url_worker, 10).await?;
        let redis = match &cfg.redis_url {
            Some(url) => Some(ConnectionManager::new(redis::Client::open(url.as_str())?).await?),
            None => None,
        };
        let ratelimit = Arc::new(match &redis {
            Some(cm) => RateLimiter::Redis(cm.clone(), cfg.rate_limit_prefix.clone()),
            None => {
                tracing::warn!("REDIS_URL not set: in-memory rate limiting (single instance only)");
                RateLimiter::memory()
            }
        });
        let (mailer, memory_mailer) = mailer_from_config(&cfg);
        Ok(Self {
            cfg: Arc::new(cfg),
            db,
            worker_db,
            redis,
            ratelimit,
            mailer,
            memory_mailer,
            relay_metrics: Arc::new(RelayMetrics::default()),
        })
    }
}
