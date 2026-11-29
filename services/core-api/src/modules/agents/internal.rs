//! /internal/v1/* (03 §4). Bearer INTERNAL_API_TOKEN + X-Agent-Run-Id. Tenant always from agent_runs.
use super::gateway::{self, ToolCall, ToolCallResult};
use super::runs::{self, NewTask};
use crate::http::error::{ApiError, ApiResult};
use crate::state::AppState;
use axum::extract::{Path, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

fn check_token(st: &AppState, headers: &HeaderMap) -> Result<(), ApiError> {
    let Some(expected) = st.cfg.internal_api_token.as_deref().filter(|t| !t.is_empty()) else {
        // internal API disabled when no token is configured (fail closed)
        return Err(ApiError::Unauthenticated);
    };
    let got = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .unwrap_or("");
    if crate::modules::auth::service::ct_eq(got, expected) {
        Ok(())
    } else {
        Err(ApiError::Unauthenticated)
    }
}

fn run_header(headers: &HeaderMap) -> Result<Uuid, ApiError> {
    headers
        .get("x-agent-run-id")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| Uuid::parse_str(v.trim()).ok())
        .ok_or(ApiError::Unauthenticated)
}

pub async fn tool_calls(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(call): Json<ToolCall>,
) -> ApiResult<Json<ToolCallResult>> {
    check_token(&st, &headers)?;
    let rid = run_header(&headers)?;
    Ok(Json(gateway::handle(&st.worker_db, rid, call).await?))
}

/// Child run: parent = X-Agent-Run-Id (must be running and allowed to spawn this agent).
pub async fn create_child(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(task): Json<NewTask>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    check_token(&st, &headers)?;
    let parent_id = run_header(&headers)?;
    let (mut tx, parent) = runs::open_run(&st.worker_db, parent_id, true).await?;
    if parent.status != "running" {
        return Err(ApiError::Conflict("parent_run_not_running".into()));
    }
    if !super::may_spawn(&parent.agent, &task.agent) {
        return Err(ApiError::Forbidden(format!(
            "{} may not spawn {}",
            parent.agent, task.agent
        )));
    }
    let pb = parent
        .budget()
        .ok_or_else(|| ApiError::Conflict("parent_has_no_budget".into()))?;
    // child's budget must fit what the parent has left (children are reserved against the parent)
    let reserved: i64 = sqlx::query_scalar(
        "SELECT COALESCE(sum((input->'budget'->>'max_cost_usd_micros')::bigint), 0)::bigint FROM app.agent_runs WHERE parent_run_id = $1",
    )
    .bind(parent.id)
    .fetch_one(&mut *tx)
    .await?;
    let left = pb.max_cost_usd_micros - parent.cost_usd_micros - reserved;
    if task.budget.max_cost_usd_micros > left {
        return Err(ApiError::BudgetExceeded);
    }
    if let (Some(cd), Some(pd)) = (task.budget.deadline(), pb.deadline()) {
        if cd > pd {
            return Err(ApiError::validation(
                "budget.deadline_at",
                "child deadline after parent deadline",
            ));
        }
    }
    let (id, _) = runs::insert_run(&mut tx, parent.tenant_id, Some(parent.id), &task).await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(json!({"task_id": id}))))
}

#[derive(Deserialize)]
pub struct StartBody {
    pub model_provider: Option<String>,
    pub model: Option<String>,
}

pub async fn start(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
    Json(b): Json<StartBody>,
) -> ApiResult<Json<Value>> {
    check_token(&st, &headers)?;
    if run_header(&headers)? != id {
        return Err(ApiError::Forbidden("agent_run_id_mismatch".into()));
    }
    let (mut tx, run) = runs::open_run(&st.worker_db, id, true).await?;
    if run.status != "queued" {
        return Err(ApiError::Conflict(format!("agent_run_not_queued:{}", run.status)));
    }
    sqlx::query("UPDATE app.agent_runs SET status = 'running', started_at = now(), model_provider = $2, model = $3 WHERE id = $1")
        .bind(id)
        .bind(&b.model_provider)
        .bind(&b.model)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Json(run.input))
}

#[derive(Deserialize)]
pub struct Usage {
    pub tokens_in: i64,
    pub tokens_out: i64,
    pub cost_usd_micros: i64,
    pub tool_calls: i64,
    pub duration_ms: i64,
    pub model_provider: Option<String>,
    pub model: Option<String>,
}

#[derive(Deserialize)]
pub struct AgentResult {
    pub task_id: Uuid,
    pub status: String,
    pub skill: String,
    pub skill_version: String,
    pub output: Option<Value>,
    pub usage: Usage,
    #[serde(default)]
    pub error: Option<Value>,
    #[serde(flatten)]
    pub rest: serde_json::Map<String, Value>,
}

pub async fn result(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
    Json(r): Json<AgentResult>,
) -> ApiResult<StatusCode> {
    check_token(&st, &headers)?;
    if run_header(&headers)? != id || r.task_id != id {
        return Err(ApiError::Forbidden("agent_run_id_mismatch".into()));
    }
    if !["succeeded", "failed", "needs_approval", "budget_exceeded", "cancelled"].contains(&r.status.as_str()) {
        return Err(ApiError::validation("status", "invalid status"));
    }
    let u = &r.usage;
    if [
        u.tokens_in,
        u.tokens_out,
        u.cost_usd_micros,
        u.tool_calls,
        u.duration_ms,
    ]
    .iter()
    .any(|x| *x < 0)
    {
        return Err(ApiError::validation("usage", "usage values must be >= 0"));
    }
    let (mut tx, run) = runs::open_run(&st.worker_db, id, true).await?;
    if run.status != "running" {
        return Err(ApiError::Conflict(format!("agent_run_not_running:{}", run.status)));
    }
    if r.skill != run.skill || r.skill_version != run.skill_version {
        return Err(ApiError::validation("skill", "skill/version differ from the task"));
    }
    if r.status == "succeeded" && !r.output.as_ref().is_some_and(Value::is_object) {
        return Err(ApiError::validation("output", "output object required when succeeded"));
    }
    let mut stored = serde_json::Map::new();
    stored.insert("task_id".into(), json!(r.task_id));
    stored.insert("status".into(), json!(r.status));
    stored.insert("skill".into(), json!(r.skill));
    stored.insert("skill_version".into(), json!(r.skill_version));
    stored.insert("output".into(), r.output.clone().unwrap_or(Value::Null));
    stored.insert("error".into(), r.error.clone().unwrap_or(Value::Null));
    stored.insert(
        "usage".into(),
        json!({"tokens_in": u.tokens_in, "tokens_out": u.tokens_out, "cost_usd_micros": u.cost_usd_micros, "tool_calls": u.tool_calls, "duration_ms": u.duration_ms}),
    );
    for k in ["evidence", "approval_requests", "child_tasks", "warnings"] {
        if let Some(v) = r.rest.get(k) {
            stored.insert(k.into(), v.clone());
        }
    }
    // tokens/cost are authoritative from llm.complete tool calls; keep the max of both views
    sqlx::query(
        "UPDATE app.agent_runs SET tokens_in = GREATEST(tokens_in, $2), tokens_out = GREATEST(tokens_out, $3),
                cost_usd_micros = GREATEST(cost_usd_micros, $4) WHERE id = $1",
    )
    .bind(id)
    .bind(u.tokens_in.min(i32::MAX as i64) as i32)
    .bind(u.tokens_out.min(i32::MAX as i64) as i32)
    .bind(u.cost_usd_micros)
    .execute(&mut *tx)
    .await?;
    let err_code = r
        .error
        .as_ref()
        .and_then(|e| e.get("code"))
        .and_then(Value::as_str)
        .map(str::to_string);
    let err_msg = r
        .error
        .as_ref()
        .and_then(|e| e.get("message"))
        .and_then(Value::as_str)
        .map(|s| s.chars().take(2000).collect::<String>());
    let out = Value::Object(stored);
    runs::finish(
        &mut tx,
        &run,
        &r.status,
        Some(&out),
        err_code.as_deref().map(|c| (c, err_msg.as_deref().unwrap_or(""))),
    )
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct Heartbeat {
    pub step: Option<String>,
    pub pct: Option<f64>,
}

pub async fn heartbeat(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
    Json(b): Json<Heartbeat>,
) -> ApiResult<StatusCode> {
    check_token(&st, &headers)?;
    if run_header(&headers)? != id {
        return Err(ApiError::Forbidden("agent_run_id_mismatch".into()));
    }
    let (tx, run) = runs::open_run(&st.worker_db, id, false).await?;
    tx.commit().await?;
    if run.status != "running" {
        return Err(ApiError::Conflict("agent_run_not_running".into()));
    }
    // progress fan-out to SSE is Phase 1 (analysis jobs); logged for now
    tracing::debug!(run = %id, step = ?b.step, pct = ?b.pct, "agent heartbeat");
    Ok(StatusCode::NO_CONTENT)
}
