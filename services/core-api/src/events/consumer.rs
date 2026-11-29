//! Consumer-group framework (02 §7): XREADGROUP -> dedupe via processed_events -> handle -> XACK.
//! Failed messages stay pending; after `claim_idle_ms` they are re-claimed; after
//! `max_deliveries` they go to `<stream>:dlq` (and are acked so the rest keep flowing).
use super::Event;
use crate::db::Tx;
use async_trait::async_trait;
use redis::aio::ConnectionManager;
use redis::streams::{StreamClaimReply, StreamId, StreamReadOptions, StreamReadReply};
use redis::AsyncCommands;
use sqlx::PgPool;

#[async_trait]
pub trait Handler: Send + Sync {
    /// Effects written through `tx` commit atomically with the processed_events marker.
    async fn handle(&self, tx: &mut Tx, event: &Event) -> anyhow::Result<()>;
}

#[derive(Clone, Debug)]
pub struct ConsumerConfig {
    pub stream: String,
    pub group: String,
    pub consumer: String,
    pub max_deliveries: u64,
    pub claim_idle_ms: u64,
    pub block_ms: usize,
}

impl ConsumerConfig {
    pub fn new(stream: &str, group: &str) -> Self {
        Self {
            stream: stream.into(),
            group: group.into(),
            consumer: format!("{}-{}", group, uuid::Uuid::now_v7().simple()),
            max_deliveries: 5,
            claim_idle_ms: 60_000,
            block_ms: 1_000,
        }
    }
    pub fn dlq(&self) -> String {
        format!("{}:dlq", self.stream)
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct RoundStats {
    pub handled: usize,
    pub duplicates: usize,
    pub failed: usize,
    pub dead_lettered: usize,
}

pub async fn ensure_group(redis: &mut ConnectionManager, cfg: &ConsumerConfig) -> anyhow::Result<()> {
    let r: redis::RedisResult<()> = redis.xgroup_create_mkstream(&cfg.stream, &cfg.group, "0").await;
    match r {
        Ok(()) => Ok(()),
        Err(e) if e.to_string().contains("BUSYGROUP") => Ok(()),
        Err(e) => Err(e.into()),
    }
}

fn parse_event(m: &StreamId) -> Option<Event> {
    let raw: String = m.get("event")?;
    serde_json::from_str(&raw).ok()
}

async fn process(
    pool: &PgPool,
    cfg: &ConsumerConfig,
    handler: &dyn Handler,
    redis: &mut ConnectionManager,
    msg: &StreamId,
    stats: &mut RoundStats,
) -> anyhow::Result<()> {
    let Some(ev) = parse_event(msg) else {
        // malformed: dead-letter immediately
        let _: () = redis
            .xadd(cfg.dlq(), "*", &[("raw_id", msg.id.as_str()), ("reason", "malformed")])
            .await?;
        let _: () = redis.xack(&cfg.stream, &cfg.group, &[&msg.id]).await?;
        stats.dead_lettered += 1;
        return Ok(());
    };
    let mut tx = pool.begin().await?;
    if let Some(t) = ev.tenant_id {
        crate::db::set_tenant(&mut tx, t).await?;
    }
    let fresh: Option<(uuid::Uuid,)> = sqlx::query_as(
        "INSERT INTO app.processed_events (consumer, event_id) VALUES ($1, $2)
         ON CONFLICT DO NOTHING RETURNING event_id",
    )
    .bind(&cfg.group)
    .bind(ev.event_id)
    .fetch_optional(&mut *tx)
    .await?;
    if fresh.is_none() {
        tx.commit().await?;
        let _: () = redis.xack(&cfg.stream, &cfg.group, &[&msg.id]).await?;
        stats.duplicates += 1;
        return Ok(());
    }
    match handler.handle(&mut tx, &ev).await {
        Ok(()) => {
            tx.commit().await?;
            let _: () = redis.xack(&cfg.stream, &cfg.group, &[&msg.id]).await?;
            stats.handled += 1;
        }
        Err(e) => {
            tx.rollback().await.ok();
            tracing::warn!(topic = %ev.topic, event_id = %ev.event_id, error = %e, "handler failed; left pending");
            stats.failed += 1;
        }
    }
    Ok(())
}

/// One consumer round: (1) retry or dead-letter stale pending messages, (2) read new ones.
pub async fn run_once(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    cfg: &ConsumerConfig,
    handler: &dyn Handler,
) -> anyhow::Result<RoundStats> {
    let mut stats = RoundStats::default();
    // (1) pending older than claim_idle_ms: [id, consumer, idle_ms, deliveries]
    let pending: Vec<(String, String, u64, u64)> = redis::cmd("XPENDING")
        .arg(&cfg.stream)
        .arg(&cfg.group)
        .arg("IDLE")
        .arg(cfg.claim_idle_ms)
        .arg("-")
        .arg("+")
        .arg(100)
        .query_async(redis)
        .await
        .unwrap_or_default();
    for (id, _, _, deliveries) in pending {
        if deliveries >= cfg.max_deliveries {
            let msgs: redis::streams::StreamRangeReply = redis.xrange(&cfg.stream, &id, &id).await?;
            let raw: String = msgs.ids.first().and_then(|m| m.get("event")).unwrap_or_default();
            let _: () = redis
                .xadd(
                    cfg.dlq(),
                    "*",
                    &[
                        ("event", raw.as_str()),
                        ("source_id", id.as_str()),
                        ("reason", "max_deliveries"),
                    ],
                )
                .await?;
            let _: () = redis.xack(&cfg.stream, &cfg.group, &[&id]).await?;
            tracing::error!(stream = %cfg.stream, id = %id, "event dead-lettered after {} deliveries", deliveries);
            stats.dead_lettered += 1;
            continue;
        }
        let claimed: StreamClaimReply = redis
            .xclaim(&cfg.stream, &cfg.group, &cfg.consumer, cfg.claim_idle_ms, &[&id])
            .await?;
        for m in &claimed.ids {
            process(pool, cfg, handler, redis, m, &mut stats).await?;
        }
    }
    // (2) new messages
    let opts = StreamReadOptions::default()
        .group(&cfg.group, &cfg.consumer)
        .count(50)
        .block(cfg.block_ms);
    let reply: StreamReadReply = redis.xread_options(&[&cfg.stream], &[">"], &opts).await?;
    for key in &reply.keys {
        for m in &key.ids {
            process(pool, cfg, handler, redis, m, &mut stats).await?;
        }
    }
    Ok(stats)
}

pub fn spawn(pool: PgPool, mut redis: ConnectionManager, cfg: ConsumerConfig, handler: std::sync::Arc<dyn Handler>) {
    tokio::spawn(async move {
        if let Err(e) = ensure_group(&mut redis, &cfg).await {
            tracing::error!(error = %e, "cannot create consumer group");
            return;
        }
        loop {
            if let Err(e) = run_once(&pool, &mut redis, &cfg, handler.as_ref()).await {
                tracing::warn!(error = %e, group = %cfg.group, "consumer round failed");
                tokio::time::sleep(std::time::Duration::from_secs(1)).await;
            }
        }
    });
}
