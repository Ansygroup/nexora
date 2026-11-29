//! Outbox relay: every 250ms, batch 100, FOR UPDATE SKIP LOCKED, XADD to the stream, mark published.
//! At-least-once: if the process dies between XADD and COMMIT the rows are re-sent next round,
//! and consumers dedupe through processed_events.
use super::Event;
use crate::db;
use redis::aio::ConnectionManager;
use sqlx::PgPool;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;
use time::format_description::well_known::Rfc3339;
use time::OffsetDateTime;
use uuid::Uuid;

pub const BATCH: i64 = 100;
pub const STREAM_MAXLEN: usize = 1_000_000;

#[derive(Default)]
pub struct RelayMetrics {
    /// seconds between the oldest unpublished event and now (gauge `outbox_lag_seconds`)
    pub outbox_lag_seconds: AtomicI64,
    pub published_total: AtomicI64,
}

type Row = (
    i64,
    Uuid,
    Option<Uuid>,
    String,
    String,
    Uuid,
    serde_json::Value,
    i16,
    OffsetDateTime,
);

/// Publish one batch. Returns how many events were relayed.
pub async fn relay_once(
    worker_db: &PgPool,
    redis: &mut ConnectionManager,
    stream: &str,
    metrics: &RelayMetrics,
) -> anyhow::Result<usize> {
    let mut tx = worker_db.begin().await?;
    db::set_role(&mut tx, "outbox_relay").await?;
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT id, event_id, tenant_id, topic, aggregate_type, aggregate_id, payload, schema_version, created_at
           FROM app.outbox_events WHERE published_at IS NULL
          ORDER BY id LIMIT $1 FOR UPDATE SKIP LOCKED",
    )
    .bind(BATCH)
    .fetch_all(&mut *tx)
    .await?;
    let lag = rows
        .first()
        .map(|r| (OffsetDateTime::now_utc() - r.8).whole_seconds())
        .unwrap_or(0);
    metrics.outbox_lag_seconds.store(lag, Ordering::Relaxed);
    if rows.is_empty() {
        tx.commit().await?;
        return Ok(0);
    }
    let mut ids = Vec::with_capacity(rows.len());
    let mut pipe = redis::pipe();
    for r in &rows {
        let ev = Event {
            event_id: r.1,
            topic: r.3.clone(),
            tenant_id: r.2,
            aggregate_type: r.4.clone(),
            aggregate_id: r.5,
            schema_version: r.7,
            payload: r.6.clone(),
            created_at: r.8.format(&Rfc3339).unwrap_or_default(),
        };
        pipe.cmd("XADD")
            .arg(stream)
            .arg("MAXLEN")
            .arg("~")
            .arg(STREAM_MAXLEN)
            .arg("*")
            .arg("event")
            .arg(serde_json::to_string(&ev)?)
            .ignore();
        ids.push(r.0);
    }
    pipe.query_async::<()>(redis).await?;
    sqlx::query("UPDATE app.outbox_events SET published_at = now(), attempts = attempts + 1 WHERE id = ANY($1)")
        .bind(&ids)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    metrics.published_total.fetch_add(ids.len() as i64, Ordering::Relaxed);
    Ok(ids.len())
}

pub fn spawn(worker_db: PgPool, mut redis: ConnectionManager, stream: String, metrics: Arc<RelayMetrics>) {
    tokio::spawn(async move {
        loop {
            match relay_once(&worker_db, &mut redis, &stream, &metrics).await {
                Ok(n) if n as i64 == BATCH => continue,
                Ok(_) => {}
                Err(e) => tracing::warn!(error = %e, "outbox relay round failed"),
            }
            tokio::time::sleep(std::time::Duration::from_millis(250)).await;
        }
    });
}
