//! NEXORA core-api (modular monolith). See docs/blueprint/02-core-api.md.
pub mod config;
pub mod db;
pub mod events;
pub mod http;
pub mod modules;
pub mod ratelimit;
pub mod state;

pub use state::AppState;

/// Start background tasks owned by core (relay, approval expiry).
pub fn spawn_background(st: &AppState) {
    if let Some(redis) = &st.redis {
        events::relay::spawn(
            st.worker_db.clone(),
            redis.clone(),
            st.cfg.events_stream.clone(),
            st.relay_metrics.clone(),
        );
    } else {
        tracing::warn!("REDIS_URL not set: outbox relay disabled");
    }
    modules::approvals::spawn_expiry(st.worker_db.clone());
}
