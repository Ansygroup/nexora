//! agent_runs: creation (root/child), start, result, budget accounting.
use crate::db::{self, Tx};
use crate::events::{self, Topic};
use crate::http::error::ApiError;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use time::format_description::well_known::Rfc3339;
use time::OffsetDateTime;
use uuid::Uuid;

pub use nexora_types::TOOLS;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Budget {
    pub max_cost_usd_micros: i64,
    pub max_tool_calls: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_tokens_out: Option<i64>,
    pub deadline_at: String,
}

impl Budget {
    pub fn deadline(&self) -> Option<OffsetDateTime> {
        OffsetDateTime::parse(&self.deadline_at, &Rfc3339).ok()
    }
}

/// AgentTask without task_id / tenant_id (those are assigned by core).
#[derive(Debug, Clone, Deserialize)]
pub struct NewTask {
    pub correlation_id: Uuid,
    pub agent: String,
    pub skill: String,
    pub skill_version: String,
    pub goal: String,
    pub input: Value,
    #[serde(default)]
    pub context_refs: Vec<Value>,
    #[serde(default)]
    pub allowed_tools: Vec<String>,
    pub budget: Budget,
    pub autonomy_level: i64,
    #[serde(default)]
    pub locale: Option<String>,
    #[serde(default)]
    pub parent_task_id: Option<Uuid>,
    /// tolerated on the wire (the schema has it) but ignored: tenant comes from the parent run
    #[serde(default)]
    pub tenant_id: Option<Uuid>,
    #[serde(default)]
    pub created_at: Option<String>,
}

fn valid_semver(s: &str) -> bool {
    let p: Vec<&str> = s.split('.').collect();
    p.len() == 3 && p.iter().all(|x| !x.is_empty() && x.chars().all(|c| c.is_ascii_digit()))
}

fn valid_skill(s: &str) -> bool {
    let b = s.as_bytes();
    (3..=64).contains(&b.len())
        && b[0].is_ascii_lowercase()
        && b.iter()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'-')
}

pub fn validate_task(t: &NewTask) -> Result<(), ApiError> {
    if !super::AGENTS.contains(&t.agent.as_str()) {
        return Err(ApiError::validation("agent", "unknown agent"));
    }
    if !valid_skill(&t.skill) {
        return Err(ApiError::validation("skill", "invalid skill name"));
    }
    if !valid_semver(&t.skill_version) {
        return Err(ApiError::validation("skill_version", "skill_version must be semver"));
    }
    if t.goal.chars().count() > 2000 {
        return Err(ApiError::validation("goal", "goal too long"));
    }
    if !t.input.is_object() {
        return Err(ApiError::validation("input", "input must be an object"));
    }
    if !(1..=2).contains(&t.autonomy_level) {
        return Err(ApiError::validation("autonomy_level", "autonomy_level must be 1 or 2"));
    }
    if t.budget.max_cost_usd_micros < 0 || !(0..=200).contains(&t.budget.max_tool_calls) {
        return Err(ApiError::validation("budget", "invalid budget"));
    }
    if t.budget.deadline().is_none() {
        return Err(ApiError::validation(
            "budget.deadline_at",
            "deadline_at must be RFC 3339",
        ));
    }
    if let Some(bad) = t.allowed_tools.iter().find(|x| !TOOLS.contains(&x.as_str())) {
        return Err(ApiError::validation("allowed_tools", &format!("unknown tool {bad}")));
    }
    Ok(())
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct RunRow {
    pub id: Uuid,
    pub tenant_id: Uuid,
    pub parent_run_id: Option<Uuid>,
    pub correlation_id: Uuid,
    pub agent: String,
    pub skill: String,
    pub skill_version: String,
    pub status: String,
    pub input: Value,
    pub cost_usd_micros: i64,
    pub tokens_out: i32,
}

pub const RUN_COLS: &str =
    "id, tenant_id, parent_run_id, correlation_id, agent, skill, skill_version, status, input, cost_usd_micros, tokens_out";

impl RunRow {
    pub fn budget(&self) -> Option<Budget> {
        serde_json::from_value(self.input.get("budget")?.clone()).ok()
    }
    pub fn autonomy_level(&self) -> i64 {
        self.input.get("autonomy_level").and_then(Value::as_i64).unwrap_or(1)
    }
    pub fn allowed_tools(&self) -> Vec<String> {
        self.input
            .get("allowed_tools")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
            .unwrap_or_default()
    }
}

/// Insert a run in the caller's tenant tx; returns the stored AgentTask (input).
pub async fn insert_run(
    tx: &mut Tx,
    tenant_id: Uuid,
    parent: Option<Uuid>,
    t: &NewTask,
) -> Result<(Uuid, Value), ApiError> {
    validate_task(t)?;
    let id = Uuid::now_v7();
    let task = json!({
        "task_id": id,
        "parent_task_id": parent,
        "tenant_id": tenant_id,
        "correlation_id": t.correlation_id,
        "agent": t.agent,
        "skill": t.skill,
        "skill_version": t.skill_version,
        "goal": t.goal,
        "input": t.input,
        "context_refs": t.context_refs,
        "allowed_tools": t.allowed_tools,
        "budget": t.budget,
        "autonomy_level": t.autonomy_level,
        "locale": t.locale.clone().unwrap_or_else(|| "ar".into()),
        "created_at": OffsetDateTime::now_utc().format(&Rfc3339).unwrap_or_default(),
    });
    sqlx::query(
        "INSERT INTO app.agent_runs (id, tenant_id, parent_run_id, correlation_id, agent, skill, skill_version, input)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8)",
    )
    .bind(id)
    .bind(tenant_id)
    .bind(parent)
    .bind(t.correlation_id)
    .bind(&t.agent)
    .bind(&t.skill)
    .bind(&t.skill_version)
    .bind(&task)
    .execute(&mut **tx)
    .await?;
    Ok((id, task))
}

/// Gateway lookup of a run by id across tenants (worker pool, app.role = agent_gateway),
/// then a tenant-scoped tx is opened for that run's tenant. Returns (tx, run).
pub async fn open_run(worker_db: &sqlx::PgPool, run_id: Uuid, lock: bool) -> Result<(Tx, RunRow), ApiError> {
    let mut tx = worker_db.begin().await?;
    db::set_role(&mut tx, "agent_gateway").await?;
    let tenant: Option<(Uuid,)> = sqlx::query_as("SELECT tenant_id FROM app.agent_runs WHERE id = $1")
        .bind(run_id)
        .fetch_optional(&mut *tx)
        .await?;
    let (tenant_id,) = tenant.ok_or(ApiError::NotFound)?;
    // drop the cross-tenant role for everything that follows
    db::set_role(&mut tx, "").await?;
    db::set_tenant(&mut tx, tenant_id).await?;
    let sql = format!(
        "SELECT {RUN_COLS} FROM app.agent_runs WHERE id = $1 AND tenant_id = $2{}",
        if lock { " FOR UPDATE" } else { "" }
    );
    let run: RunRow = sqlx::query_as(&sql)
        .bind(run_id)
        .bind(tenant_id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(ApiError::NotFound)?;
    Ok((tx, run))
}

pub async fn tool_calls_count(tx: &mut Tx, run_id: Uuid) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar("SELECT count(*) FROM app.tool_calls WHERE agent_run_id = $1 AND status <> 'denied'")
        .bind(run_id)
        .fetch_one(&mut **tx)
        .await
}

pub async fn finish(
    tx: &mut Tx,
    run: &RunRow,
    status: &str,
    output: Option<&Value>,
    error: Option<(&str, &str)>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE app.agent_runs SET status = $2, output = COALESCE($3, output), error_code = $4, error_detail = $5, finished_at = now()
          WHERE id = $1",
    )
    .bind(run.id)
    .bind(status)
    .bind(output)
    .bind(error.map(|e| e.0))
    .bind(error.map(|e| e.1))
    .execute(&mut **tx)
    .await?;
    events::enqueue(
        tx,
        Some(run.tenant_id),
        Topic::AgentRunFinished,
        "agent_run",
        run.id,
        json!({"agent_run_id": run.id, "status": status, "correlation_id": run.correlation_id, "agent": run.agent, "skill": run.skill}),
    )
    .await?;
    Ok(())
}
