//! AUTO-01 (dedupe), AUTO-02 (no loss across relay crash), AUTO-03 (DLQ after 5 failures), outbox_lag_seconds.
use crate::app;
use crate::common::{redis_url, TestApp};
use async_trait::async_trait;
use nexora_core::db::{self, Tx};
use nexora_core::events::consumer::{self, ConsumerConfig, Handler};
use nexora_core::events::relay::{relay_once, RelayMetrics};
use nexora_core::events::{self, Event, Topic};
use redis::aio::ConnectionManager;
use redis::AsyncCommands;
use serde_json::json;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use uuid::Uuid;

async fn redis() -> Option<ConnectionManager> {
    let url = redis_url()?;
    Some(ConnectionManager::new(redis::Client::open(url).unwrap()).await.unwrap())
}

async fn enqueue_n(t: &TestApp, tenant: Uuid, n: usize) -> Vec<Uuid> {
    let mut tx = db::begin_tenant(&t.state.db, tenant).await.unwrap();
    let mut ids = vec![];
    for i in 0..n {
        ids.push(
            events::enqueue(
                &mut tx,
                Some(tenant),
                Topic::ProjectCreated,
                "project",
                Uuid::now_v7(),
                json!({"i": i}),
            )
            .await
            .unwrap(),
        );
    }
    tx.commit().await.unwrap();
    ids
}

/// Effect = a row in app.alerts (tenant table) written in the handler's transaction.
struct AlertHandler {
    calls: AtomicUsize,
    fail_ids: Mutex<Vec<Uuid>>,
}

#[async_trait]
impl Handler for AlertHandler {
    async fn handle(&self, tx: &mut Tx, ev: &Event) -> anyhow::Result<()> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        if self.fail_ids.lock().unwrap().contains(&ev.event_id) {
            anyhow::bail!("boom");
        }
        sqlx::query("INSERT INTO app.alerts (tenant_id, kind, message, data) VALUES ($1, 'change', 'test', $2)")
            .bind(ev.tenant_id.unwrap())
            .bind(json!({"event_id": ev.event_id}))
            .execute(&mut **tx)
            .await?;
        Ok(())
    }
}

async fn effects(t: &TestApp, ev: Uuid) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM app.alerts WHERE data->>'event_id' = $1")
        .bind(ev.to_string())
        .fetch_one(&t.owner)
        .await
        .unwrap()
}

#[tokio::test]
async fn auto01_auto02_at_least_once_with_dedupe() {
    let Some(t) = app!() else { return };
    let Some(mut r) = redis().await else {
        eprintln!("SKIP: no redis");
        return;
    };
    let s = t.signup("ev@example.com", "Events").await;
    let stream = t.state.cfg.events_stream.clone();
    let ids = enqueue_n(&t, s.tenant_id, 3).await;

    // AUTO-02: simulate a relay that crashed after XADD but before COMMIT: the event is in the
    // stream while its outbox row is still unpublished.
    let row: (Uuid, serde_json::Value) =
        sqlx::query_as("SELECT event_id, payload FROM app.outbox_events WHERE event_id = $1")
            .bind(ids[0])
            .fetch_one(&t.owner)
            .await
            .unwrap();
    let crashed = Event {
        event_id: row.0,
        topic: "project.created".into(),
        tenant_id: Some(s.tenant_id),
        aggregate_type: "project".into(),
        aggregate_id: Uuid::now_v7(),
        schema_version: 1,
        payload: row.1,
        created_at: "2026-01-01T00:00:00Z".into(),
    };
    let _: String = r
        .xadd(&stream, "*", &[("event", serde_json::to_string(&crashed).unwrap())])
        .await
        .unwrap();

    // relay restarts: nothing was marked published, so all 3 go out (one is a duplicate in the stream)
    let metrics = RelayMetrics::default();
    assert_eq!(
        relay_once(&t.state.worker_db, &mut r, &stream, &metrics).await.unwrap(),
        3
    );
    assert_eq!(
        relay_once(&t.state.worker_db, &mut r, &stream, &metrics).await.unwrap(),
        0
    );
    let unpublished: i64 = sqlx::query_scalar("SELECT count(*) FROM app.outbox_events WHERE published_at IS NULL")
        .fetch_one(&t.owner)
        .await
        .unwrap();
    assert_eq!(unpublished, 0);
    let len: usize = r.xlen(&stream).await.unwrap();
    assert_eq!(len, 4);

    // AUTO-01: consumer sees 4 messages, applies 3 effects (exactly one per event)
    let h = AlertHandler {
        calls: AtomicUsize::new(0),
        fail_ids: Mutex::new(vec![]),
    };
    let mut cfg = ConsumerConfig::new(&stream, "test-consumer");
    cfg.block_ms = 10;
    consumer::ensure_group(&mut r, &cfg).await.unwrap();
    let st = consumer::run_once(&t.state.worker_db, &mut r, &cfg, &h).await.unwrap();
    assert_eq!((st.handled, st.duplicates), (3, 1), "{st:?}");
    for id in &ids {
        assert_eq!(effects(&t, *id).await, 1);
    }
    // a second consumer group gets its own copy (fan-out), still exactly-once effects per group
    let mut cfg2 = ConsumerConfig::new(&stream, "other-consumer");
    cfg2.block_ms = 10;
    consumer::ensure_group(&mut r, &cfg2).await.unwrap();
    let st2 = consumer::run_once(&t.state.worker_db, &mut r, &cfg2, &h).await.unwrap();
    assert_eq!(st2.handled, 3);
    let _: () = r.del(&stream).await.unwrap();
}

#[tokio::test]
async fn auto03_poison_event_goes_to_dlq_others_continue() {
    let Some(t) = app!() else { return };
    let Some(mut r) = redis().await else {
        eprintln!("SKIP: no redis");
        return;
    };
    let s = t.signup("dlq@example.com", "DLQ").await;
    let stream = t.state.cfg.events_stream.clone();
    let ids = enqueue_n(&t, s.tenant_id, 3).await;
    let metrics = RelayMetrics::default();
    relay_once(&t.state.worker_db, &mut r, &stream, &metrics).await.unwrap();

    let h = AlertHandler {
        calls: AtomicUsize::new(0),
        fail_ids: Mutex::new(vec![ids[1]]),
    };
    let mut cfg = ConsumerConfig::new(&stream, "dlq-test");
    cfg.block_ms = 10;
    cfg.claim_idle_ms = 0; // retry immediately in the test
    consumer::ensure_group(&mut r, &cfg).await.unwrap();
    let mut dead = 0;
    for _ in 0..8 {
        let st = consumer::run_once(&t.state.worker_db, &mut r, &cfg, &h).await.unwrap();
        dead += st.dead_lettered;
    }
    assert_eq!(dead, 1);
    assert_eq!(effects(&t, ids[0]).await, 1);
    assert_eq!(effects(&t, ids[2]).await, 1);
    assert_eq!(effects(&t, ids[1]).await, 0);
    let dlq: redis::streams::StreamRangeReply = r.xrange_all(cfg.dlq()).await.unwrap();
    assert_eq!(dlq.ids.len(), 1);
    let raw: String = dlq.ids[0].get("event").unwrap();
    assert!(raw.contains(&ids[1].to_string()));
    let reason: String = dlq.ids[0].get("reason").unwrap();
    assert_eq!(reason, "max_deliveries");
    // handler tried 5 times for the poison event (+1 each for the two good ones)
    assert_eq!(h.calls.load(Ordering::SeqCst), 5 + 2);
    let pending: (u64,) = redis::cmd("XPENDING")
        .arg(&stream)
        .arg(&cfg.group)
        .query_async::<(u64, Option<String>, Option<String>, Option<Vec<(String, String)>>)>(&mut r)
        .await
        .map(|p| (p.0,))
        .unwrap();
    assert_eq!(pending.0, 0);
    let _: () = r.del(&[stream.clone(), cfg.dlq()]).await.unwrap();
}

#[tokio::test]
async fn outbox_lag_metric_and_endpoint() {
    let Some(t) = app!() else { return };
    let Some(mut r) = redis().await else {
        eprintln!("SKIP: no redis");
        return;
    };
    let s = t.signup("lag@example.com", "Lag").await;
    let stream = t.state.cfg.events_stream.clone();
    enqueue_n(&t, s.tenant_id, 1).await;
    sqlx::query("UPDATE app.outbox_events SET created_at = now() - interval '42 seconds'")
        .execute(&t.owner)
        .await
        .unwrap();
    relay_once(&t.state.worker_db, &mut r, &stream, &t.state.relay_metrics)
        .await
        .unwrap();
    let lag = t.state.relay_metrics.outbox_lag_seconds.load(Ordering::Relaxed);
    assert!((42..60).contains(&lag), "{lag}");
    let m = t.call("GET", "/metrics", None, &[]).await;
    let text = m.body.as_str().unwrap().to_string();
    assert!(text.contains("outbox_lag_seconds 4"), "{text}");
    relay_once(&t.state.worker_db, &mut r, &stream, &t.state.relay_metrics)
        .await
        .unwrap();
    assert_eq!(t.state.relay_metrics.outbox_lag_seconds.load(Ordering::Relaxed), 0);
    let _ = Arc::new(());
    let _: () = r.del(&stream).await.unwrap();
}
