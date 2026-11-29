use super::Topic;
use crate::db::Tx;
use uuid::Uuid;

/// Insert an outbox row in the SAME transaction as the state change.
pub async fn enqueue(
    tx: &mut Tx,
    tenant_id: Option<Uuid>,
    topic: Topic,
    aggregate_type: &str,
    aggregate_id: Uuid,
    payload: serde_json::Value,
) -> Result<Uuid, sqlx::Error> {
    let event_id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO app.outbox_events (event_id, tenant_id, topic, aggregate_type, aggregate_id, payload)
         VALUES ($1, $2, $3, $4, $5, $6)",
    )
    .bind(event_id)
    .bind(tenant_id)
    .bind(topic.as_str())
    .bind(aggregate_type)
    .bind(aggregate_id)
    .bind(payload)
    .execute(&mut **tx)
    .await?;
    Ok(event_id)
}
