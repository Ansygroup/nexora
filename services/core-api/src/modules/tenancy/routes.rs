use super::{get_tenant, policy, Action, Tenant};
use crate::db;
use crate::http::error::{ApiError, ApiResult};
use crate::http::extract::{AuthCtx, ClientIp, RequestId};
use crate::modules::audit::{self, AuditEntry};
use crate::state::AppState;
use axum::extract::{Query, State};
use axum::Json;
use serde::{Deserialize, Serialize};
use serde_json::json;
use time::OffsetDateTime;
use uuid::Uuid;

pub async fn get(State(st): State<AppState>, ctx: AuthCtx) -> ApiResult<Json<Tenant>> {
    let mut tx = db::begin_tenant(&st.db, ctx.tenant_id).await?;
    let t = get_tenant(&mut tx, ctx.tenant_id).await?.ok_or(ApiError::NotFound)?;
    tx.commit().await?;
    Ok(Json(t))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PatchTenant {
    pub name: Option<String>,
    pub locale: Option<String>,
}

pub async fn patch(
    State(st): State<AppState>,
    ctx: AuthCtx,
    ip: ClientIp,
    rid: RequestId,
    Json(body): Json<PatchTenant>,
) -> ApiResult<Json<Tenant>> {
    policy::require(ctx.role, Action::ManageTenant)?;
    if let Some(n) = &body.name {
        let n = n.trim();
        if n.is_empty() || n.chars().count() > 120 {
            return Err(ApiError::validation("name", "name must be 1-120 characters"));
        }
    }
    if let Some(l) = &body.locale {
        if l != "ar" && l != "en" {
            return Err(ApiError::validation("locale", "locale must be ar or en"));
        }
    }
    let mut tx = db::begin_tenant(&st.db, ctx.tenant_id).await?;
    sqlx::query("UPDATE app.tenants SET name = COALESCE($2, name), locale = COALESCE($3, locale) WHERE id = $1")
        .bind(ctx.tenant_id)
        .bind(body.name.as_deref().map(str::trim))
        .bind(body.locale.as_deref())
        .execute(&mut *tx)
        .await?;
    audit::record(
        &mut tx,
        AuditEntry {
            tenant_id: Some(ctx.tenant_id),
            actor_type: "user",
            actor_id: Some(ctx.user_id.to_string()),
            action: "tenant.updated",
            subject_type: Some("tenant"),
            subject_id: Some(ctx.tenant_id.to_string()),
            data: json!({"fields": [body.name.as_ref().map(|_| "name"), body.locale.as_ref().map(|_| "locale")]}),
            ip: Some(ip.0),
            request_id: Some(rid.0),
        },
    )
    .await?;
    let t = get_tenant(&mut tx, ctx.tenant_id).await?.ok_or(ApiError::NotFound)?;
    tx.commit().await?;
    Ok(Json(t))
}

#[derive(Serialize)]
pub struct Member {
    pub user_id: Uuid,
    pub email: String,
    pub name: Option<String>,
    pub role: String,
}

#[derive(Serialize)]
pub struct Items<T> {
    pub items: Vec<T>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_cursor: Option<Option<String>>,
}

pub async fn members(State(st): State<AppState>, ctx: AuthCtx) -> ApiResult<Json<Items<Member>>> {
    let mut tx = db::begin_tenant(&st.db, ctx.tenant_id).await?;
    let rows: Vec<(Uuid, String, Option<String>, String)> = sqlx::query_as(
        "SELECT u.id, u.email, u.name, m.role FROM app.memberships m JOIN app.users u ON u.id = m.user_id
          WHERE m.tenant_id = $1 ORDER BY m.created_at",
    )
    .bind(ctx.tenant_id)
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Json(Items {
        items: rows
            .into_iter()
            .map(|(user_id, email, name, role)| Member {
                user_id,
                email,
                name,
                role,
            })
            .collect(),
        next_cursor: None,
    }))
}

#[derive(Deserialize)]
pub struct Page {
    pub cursor: Option<String>,
    pub limit: Option<i64>,
}

#[derive(Serialize)]
pub struct AuditLogEntry {
    pub id: i64,
    pub actor_type: String,
    pub actor_id: Option<String>,
    pub action: String,
    pub subject_type: Option<String>,
    pub subject_id: Option<String>,
    pub data: serde_json::Value,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

type AuditRow = (
    i64,
    String,
    Option<String>,
    String,
    Option<String>,
    Option<String>,
    serde_json::Value,
    OffsetDateTime,
);

pub async fn audit_log(
    State(st): State<AppState>,
    ctx: AuthCtx,
    Query(page): Query<Page>,
) -> ApiResult<Json<Items<AuditLogEntry>>> {
    policy::require(ctx.role, Action::ManageTenant)?;
    let limit = page.limit.unwrap_or(20).clamp(1, 100);
    let before: i64 = match page.cursor.as_deref() {
        None | Some("") => i64::MAX,
        Some(c) => c
            .parse()
            .map_err(|_| ApiError::validation("cursor", "invalid cursor"))?,
    };
    let mut tx = db::begin_tenant(&st.db, ctx.tenant_id).await?;
    let rows: Vec<AuditRow> = sqlx::query_as(
        "SELECT id, actor_type, actor_id, action, subject_type, subject_id, data, created_at
           FROM app.audit_log WHERE tenant_id = $1 AND id < $2 ORDER BY id DESC LIMIT $3",
    )
    .bind(ctx.tenant_id)
    .bind(before)
    .bind(limit + 1)
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;
    let more = rows.len() as i64 > limit;
    let items: Vec<AuditLogEntry> = rows
        .into_iter()
        .take(limit as usize)
        .map(|r| AuditLogEntry {
            id: r.0,
            actor_type: r.1,
            actor_id: r.2,
            action: r.3,
            subject_type: r.4,
            subject_id: r.5,
            data: r.6,
            created_at: r.7,
        })
        .collect();
    let next = if more {
        items.last().map(|e| e.id.to_string())
    } else {
        None
    };
    Ok(Json(Items {
        items,
        next_cursor: Some(next),
    }))
}
