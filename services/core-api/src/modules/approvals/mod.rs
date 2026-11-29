//! Approval Center (02 §5, NX-013): request, list, get, decision (digest + reauth), expiry.
//! No executors yet (Phase 1+); `approval.decided` is emitted through the outbox for them.
use crate::db::{self, Tx};
use crate::events::{self, Topic};
use crate::http::error::{ApiError, ApiResult};
use crate::http::extract::{AuthCtx, ClientIp, RequestId};
use crate::modules::audit::{self, AuditEntry};
use crate::modules::tenancy::{policy, Action};
use crate::state::AppState;
use axum::extract::{Path, Query, State};
use axum::Json;
use serde::{Deserialize, Serialize};
use serde_json::json;
use subtle::ConstantTimeEq;
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

pub const REAUTH_WINDOW_MINUTES: i64 = 15;
pub use nexora_types::APPROVAL_ACTIONS as ACTIONS;
pub use nexora_types::APPROVAL_SUBJECT_TYPES as SUBJECT_TYPES;

#[derive(Serialize, Debug, Clone)]
pub struct RequestedBy {
    #[serde(rename = "type")]
    pub type_: &'static str,
    pub id: Option<Uuid>,
}

#[derive(Serialize, Debug, Clone)]
pub struct Approval {
    pub id: Uuid,
    pub action: String,
    pub level: u8,
    pub subject_type: String,
    pub subject_id: Uuid,
    pub subject_digest: String,
    pub status: String,
    pub reason: Option<String>,
    pub impact: serde_json::Value,
    pub requested_by: RequestedBy,
    pub decided_by: Option<Uuid>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub decided_at: Option<OffsetDateTime>,
    pub decision_note: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    pub expires_at: OffsetDateTime,
}

const COLS: &str = "id, action, subject_type, subject_id, subject_digest, status, reason, impact,
    requested_by_user, requested_by_run, decided_by, decided_at, decision_note, created_at, expires_at";

#[derive(sqlx::FromRow)]
struct Row {
    id: Uuid,
    action: String,
    subject_type: String,
    subject_id: Uuid,
    subject_digest: Vec<u8>,
    status: String,
    reason: Option<String>,
    impact: serde_json::Value,
    requested_by_user: Option<Uuid>,
    requested_by_run: Option<Uuid>,
    decided_by: Option<Uuid>,
    decided_at: Option<OffsetDateTime>,
    decision_note: Option<String>,
    created_at: OffsetDateTime,
    expires_at: OffsetDateTime,
}

impl From<Row> for Approval {
    fn from(r: Row) -> Self {
        let requested_by = match (r.requested_by_run, r.requested_by_user) {
            (Some(run), _) => RequestedBy {
                type_: "agent",
                id: Some(run),
            },
            (None, Some(u)) => RequestedBy {
                type_: "user",
                id: Some(u),
            },
            _ => RequestedBy {
                type_: "system",
                id: None,
            },
        };
        Approval {
            id: r.id,
            action: r.action,
            level: 2,
            subject_type: r.subject_type,
            subject_id: r.subject_id,
            subject_digest: hex::encode(r.subject_digest),
            status: r.status,
            reason: r.reason,
            impact: r.impact,
            requested_by,
            decided_by: r.decided_by,
            decided_at: r.decided_at,
            decision_note: r.decision_note,
            created_at: r.created_at,
            expires_at: r.expires_at,
        }
    }
}

pub struct NewApproval<'a> {
    pub tenant_id: Uuid,
    pub action: &'a str,
    pub subject_type: &'a str,
    pub subject_id: Uuid,
    pub subject_digest: Vec<u8>,
    pub reason: Option<String>,
    pub impact: serde_json::Value,
    pub requested_by_user: Option<Uuid>,
    pub requested_by_run: Option<Uuid>,
}

/// Create a pending approval inside the caller's tenant-scoped tx (used by modules and by the
/// Tool Gateway `approval.request`). Also writes audit + outbox + an in-app alert.
pub async fn request(tx: &mut Tx, n: NewApproval<'_>) -> Result<Approval, ApiError> {
    if !ACTIONS.contains(&n.action) {
        return Err(ApiError::validation("action", "unknown approval action"));
    }
    if !SUBJECT_TYPES.contains(&n.subject_type) {
        return Err(ApiError::validation("subject_type", "unknown subject type"));
    }
    if n.subject_digest.len() != 32 {
        return Err(ApiError::validation(
            "subject_digest",
            "subject_digest must be sha256 (32 bytes)",
        ));
    }
    let id = Uuid::now_v7();
    let row: Option<Row> = sqlx::query_as(&format!(
        "INSERT INTO app.approvals (id, tenant_id, action, subject_type, subject_id, subject_digest, reason, impact,
                                    requested_by_user, requested_by_run)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10)
         ON CONFLICT (subject_id, action) WHERE status = 'pending' DO NOTHING
         RETURNING {COLS}"
    ))
    .bind(id)
    .bind(n.tenant_id)
    .bind(n.action)
    .bind(n.subject_type)
    .bind(n.subject_id)
    .bind(&n.subject_digest)
    .bind(&n.reason)
    .bind(&n.impact)
    .bind(n.requested_by_user)
    .bind(n.requested_by_run)
    .fetch_optional(&mut **tx)
    .await?;
    let row = row.ok_or_else(|| ApiError::Conflict("approval_already_pending".into()))?;
    let (actor_type, actor_id) = match (n.requested_by_run, n.requested_by_user) {
        (Some(r), _) => ("agent", Some(r.to_string())),
        (None, Some(u)) => ("user", Some(u.to_string())),
        _ => ("system", None),
    };
    audit::record(
        tx,
        AuditEntry {
            tenant_id: Some(n.tenant_id),
            actor_type,
            actor_id,
            action: "approval.requested",
            subject_type: Some("approval"),
            subject_id: Some(id.to_string()),
            data: json!({"action": n.action, "subject_type": n.subject_type, "subject_id": n.subject_id}),
            ip: None,
            request_id: None,
        },
    )
    .await?;
    events::enqueue(
        tx,
        Some(n.tenant_id),
        Topic::ApprovalRequested,
        "approval",
        id,
        json!({"approval_id": id, "action": n.action}),
    )
    .await?;
    sqlx::query("INSERT INTO app.alerts (tenant_id, kind, message, data) VALUES ($1, 'approval_pending', $2, $3)")
        .bind(n.tenant_id)
        .bind(format!("approval pending: {}", n.action))
        .bind(json!({"approval_id": id}))
        .execute(&mut **tx)
        .await?;
    Ok(row.into())
}

#[derive(Deserialize)]
pub struct ListQuery {
    pub status: Option<String>,
    pub cursor: Option<Uuid>,
    pub limit: Option<i64>,
}

#[derive(Serialize)]
pub struct ApprovalList {
    pub items: Vec<Approval>,
    pub next_cursor: Option<String>,
}

pub async fn list(
    State(st): State<AppState>,
    ctx: AuthCtx,
    Query(q): Query<ListQuery>,
) -> ApiResult<Json<ApprovalList>> {
    let limit = q.limit.unwrap_or(20).clamp(1, 100);
    if let Some(s) = &q.status {
        if !["pending", "approved", "rejected", "expired", "cancelled", "executed"].contains(&s.as_str()) {
            return Err(ApiError::validation("status", "unknown status"));
        }
    }
    let mut tx = db::begin_tenant(&st.db, ctx.tenant_id).await?;
    // UUIDv7 ids sort by creation time; cursor = last id of the previous page
    let rows: Vec<Row> = sqlx::query_as(&format!(
        "SELECT {COLS} FROM app.approvals
          WHERE tenant_id = $1 AND ($2::text IS NULL OR status = $2) AND ($3::uuid IS NULL OR id < $3)
          ORDER BY id DESC LIMIT $4"
    ))
    .bind(ctx.tenant_id)
    .bind(&q.status)
    .bind(q.cursor)
    .bind(limit + 1)
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;
    let more = rows.len() as i64 > limit;
    let items: Vec<Approval> = rows.into_iter().take(limit as usize).map(Approval::from).collect();
    let next_cursor = if more {
        items.last().map(|a| a.id.to_string())
    } else {
        None
    };
    Ok(Json(ApprovalList { items, next_cursor }))
}

async fn fetch(tx: &mut Tx, tenant_id: Uuid, id: Uuid, lock: bool) -> Result<Row, ApiError> {
    let sql = format!(
        "SELECT {COLS} FROM app.approvals WHERE tenant_id = $1 AND id = $2{}",
        if lock { " FOR UPDATE" } else { "" }
    );
    sqlx::query_as::<_, Row>(&sql)
        .bind(tenant_id)
        .bind(id)
        .fetch_optional(&mut **tx)
        .await?
        .ok_or(ApiError::NotFound)
}

pub async fn get(State(st): State<AppState>, ctx: AuthCtx, Path(id): Path<Uuid>) -> ApiResult<Json<Approval>> {
    let mut tx = db::begin_tenant(&st.db, ctx.tenant_id).await?;
    let r = fetch(&mut tx, ctx.tenant_id, id, false).await?;
    tx.commit().await?;
    Ok(Json(r.into()))
}

#[derive(Deserialize)]
pub struct DecisionRequest {
    pub decision: String,
    pub subject_digest: String,
    pub note: Option<String>,
}

pub async fn decide(
    State(st): State<AppState>,
    ctx: AuthCtx,
    ip: ClientIp,
    rid: RequestId,
    Path(id): Path<Uuid>,
    Json(b): Json<DecisionRequest>,
) -> ApiResult<Json<Approval>> {
    policy::require(ctx.role, Action::DecideApproval)?;
    let status = match b.decision.as_str() {
        "approve" => "approved",
        "reject" => "rejected",
        _ => return Err(ApiError::validation("decision", "decision must be approve or reject")),
    };
    if b.note.as_ref().is_some_and(|n| n.chars().count() > 1000) {
        return Err(ApiError::validation("note", "note must be at most 1000 characters"));
    }
    let digest = hex::decode(b.subject_digest.trim().to_lowercase())
        .map_err(|_| ApiError::validation("subject_digest", "subject_digest must be hex"))?;
    if status == "approved"
        && OffsetDateTime::now_utc() - ctx.session_created_at > Duration::minutes(REAUTH_WINDOW_MINUTES)
    {
        return Err(ApiError::Forbidden("reauth_required".into()));
    }
    let mut tx = db::begin_tenant(&st.db, ctx.tenant_id).await?;
    let cur = fetch(&mut tx, ctx.tenant_id, id, true).await?;
    if cur.status != "pending" {
        return Err(ApiError::Conflict(format!("approval_not_pending:{}", cur.status)));
    }
    if cur.expires_at <= OffsetDateTime::now_utc() {
        return Err(ApiError::Conflict("approval_expired".into()));
    }
    if !bool::from(cur.subject_digest.ct_eq(&digest)) || digest.len() != cur.subject_digest.len() {
        return Err(ApiError::ApprovalDigestMismatch);
    }
    let row: Row = sqlx::query_as(&format!(
        "UPDATE app.approvals SET status = $3, decided_by = $4, decided_at = now(), decision_note = $5
          WHERE tenant_id = $1 AND id = $2 AND status = 'pending' RETURNING {COLS}"
    ))
    .bind(ctx.tenant_id)
    .bind(id)
    .bind(status)
    .bind(ctx.user_id)
    .bind(&b.note)
    .fetch_one(&mut *tx)
    .await?;
    audit::record(
        &mut tx,
        AuditEntry {
            tenant_id: Some(ctx.tenant_id),
            actor_type: "user",
            actor_id: Some(ctx.user_id.to_string()),
            action: "approval.decided",
            subject_type: Some("approval"),
            subject_id: Some(id.to_string()),
            data: json!({"decision": b.decision, "action": row.action}),
            ip: Some(ip.0),
            request_id: Some(rid.0),
        },
    )
    .await?;
    events::enqueue(
        &mut tx,
        Some(ctx.tenant_id),
        Topic::ApprovalDecided,
        "approval",
        id,
        json!({"approval_id": id, "decision": b.decision, "action": row.action, "subject_digest": hex::encode(&row.subject_digest)}),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(row.into()))
}

/// Expire pending approvals past `expires_at` (all tenants; app.role = 'scheduler').
pub async fn expire_due(worker_db: &sqlx::PgPool) -> anyhow::Result<usize> {
    let mut tx = worker_db.begin().await?;
    db::set_role(&mut tx, "scheduler").await?;
    let rows: Vec<(Uuid, Uuid, String)> = sqlx::query_as(
        "UPDATE app.approvals SET status = 'expired'
          WHERE id IN (SELECT id FROM app.approvals WHERE status = 'pending' AND expires_at <= now()
                       ORDER BY expires_at LIMIT 500 FOR UPDATE SKIP LOCKED)
          RETURNING id, tenant_id, action",
    )
    .fetch_all(&mut *tx)
    .await?;
    for (id, tenant_id, action) in &rows {
        db::set_tenant(&mut tx, *tenant_id).await?;
        audit::record(
            &mut tx,
            AuditEntry {
                tenant_id: Some(*tenant_id),
                actor_type: "system",
                actor_id: Some("cron".into()),
                action: "approval.expired",
                subject_type: Some("approval"),
                subject_id: Some(id.to_string()),
                data: json!({"action": action}),
                ip: None,
                request_id: None,
            },
        )
        .await?;
        events::enqueue(
            &mut tx,
            Some(*tenant_id),
            Topic::ApprovalExpired,
            "approval",
            *id,
            json!({"approval_id": id}),
        )
        .await?;
    }
    tx.commit().await?;
    Ok(rows.len())
}

pub fn spawn_expiry(worker_db: sqlx::PgPool) {
    tokio::spawn(async move {
        loop {
            if let Err(e) = expire_due(&worker_db).await {
                tracing::warn!(error = %e, "approval expiry round failed");
            }
            tokio::time::sleep(std::time::Duration::from_secs(60)).await;
        }
    });
}
