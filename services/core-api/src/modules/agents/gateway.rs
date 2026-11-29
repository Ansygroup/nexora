//! Tool Gateway (05 §4): auth -> allow-list -> args -> budget -> tenant scope -> execute -> record.
use super::runs::{self, RunRow};
use crate::db::Tx;
use crate::http::error::ApiError;
use crate::modules::approvals::{self, NewApproval};
use crate::modules::audit::{self, AuditEntry};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use time::OffsetDateTime;
use uuid::Uuid;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToolCall {
    pub agent_run_id: Uuid,
    pub tool: String,
    pub args: Value,
    #[serde(default)]
    pub idempotency_key: Option<String>,
}

#[derive(Debug, Serialize, Clone, PartialEq)]
pub struct ToolError {
    pub code: &'static str,
    pub message: String,
    pub retryable: bool,
}

#[derive(Debug, Serialize, Clone)]
pub struct BudgetRemaining {
    pub cost_usd_micros: i64,
    pub tool_calls: i64,
}

#[derive(Debug, Serialize, Clone)]
pub struct ToolCallResult {
    pub tool_call_id: Uuid,
    pub status: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<ToolError>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub budget_remaining: Option<BudgetRemaining>,
}

enum Outcome {
    Ok(Value),
    NeedsApproval(Value),
    Denied(ToolError),
    Error(ToolError),
}

fn err(code: &'static str, message: impl Into<String>, retryable: bool) -> ToolError {
    ToolError {
        code,
        message: message.into(),
        retryable,
    }
}

const SECRET_KEYS: &[&str] = &["password", "token", "secret", "api_key", "authorization", "cookie"];

/// Redacted, truncated preview for tool_calls.args_preview / result_preview.
pub fn preview(v: &Value) -> Value {
    fn walk(v: &Value, depth: usize) -> Value {
        match v {
            Value::Object(m) => Value::Object(
                m.iter()
                    .take(30)
                    .map(|(k, v)| {
                        let low = k.to_ascii_lowercase();
                        if SECRET_KEYS.iter().any(|s| low.contains(s)) {
                            (k.clone(), Value::String("[redacted]".into()))
                        } else if depth > 4 {
                            (k.clone(), Value::String("[…]".into()))
                        } else {
                            (k.clone(), walk(v, depth + 1))
                        }
                    })
                    .collect(),
            ),
            Value::Array(a) => Value::Array(a.iter().take(20).map(|x| walk(x, depth + 1)).collect()),
            Value::String(s) if s.chars().count() > 300 => Value::String(s.chars().take(300).collect::<String>() + "…"),
            other => other.clone(),
        }
    }
    walk(v, 0)
}

fn digest(v: &Value) -> Vec<u8> {
    // serde_json maps are ordered (BTreeMap without preserve_order) -> canonical enough for a digest
    Sha256::digest(serde_json::to_vec(v).unwrap_or_default()).to_vec()
}

fn remaining(run: &RunRow, calls: i64) -> Option<BudgetRemaining> {
    run.budget().map(|b| BudgetRemaining {
        cost_usd_micros: (b.max_cost_usd_micros - run.cost_usd_micros).max(0),
        tool_calls: (b.max_tool_calls - calls).max(0),
    })
}

/// Entry point used by POST /internal/v1/tool-calls. `run_header` is X-Agent-Run-Id.
pub async fn handle(worker_db: &sqlx::PgPool, run_header: Uuid, call: ToolCall) -> Result<ToolCallResult, ApiError> {
    // 1. auth (token already checked by the route) + run must match header and be running
    if call.agent_run_id != run_header {
        return Err(ApiError::Forbidden("agent_run_id_mismatch".into()));
    }
    if !runs::TOOLS.contains(&call.tool.as_str()) {
        return Err(ApiError::validation("tool", "unknown tool"));
    }
    let (mut tx, run) = runs::open_run(worker_db, call.agent_run_id, true).await?;
    if run.status != "running" {
        return Err(ApiError::Conflict(format!("agent_run_not_running:{}", run.status)));
    }
    let started = std::time::Instant::now();
    let calls_so_far = runs::tool_calls_count(&mut tx, run.id).await?;

    let outcome = 'gate: {
        // 2. allow-list
        if !run.allowed_tools().iter().any(|t| t == &call.tool) {
            break 'gate Outcome::Denied(err(
                "not_allowed",
                format!("tool {} is not allowed for this run", call.tool),
                false,
            ));
        }
        // 3. args (shape)
        if !call.args.is_object() {
            break 'gate Outcome::Error(err("invalid_args", "args must be an object", false));
        }
        // 4. budget
        let Some(budget) = run.budget() else {
            break 'gate Outcome::Error(err("internal", "run has no budget", false));
        };
        let over = calls_so_far >= budget.max_tool_calls
            || run.cost_usd_micros >= budget.max_cost_usd_micros
            || budget.deadline().is_none_or(|d| OffsetDateTime::now_utc() >= d);
        if over {
            runs::finish(
                &mut tx,
                &run,
                "budget_exceeded",
                None,
                Some(("budget_exceeded", "tool gateway budget check")),
            )
            .await?;
            break 'gate Outcome::Denied(err("budget_exceeded", "run budget exhausted; run stopped", false));
        }
        // 5+6. tenant scope is the tx (app.tenant_id = run.tenant_id); execute
        execute(&mut tx, &run, &call.tool, &call.args).await?
    };

    // 7. record
    let (status, result, error) = match outcome {
        Outcome::Ok(v) => ("ok", Some(v), None),
        Outcome::NeedsApproval(v) => ("needs_approval", Some(v), None),
        Outcome::Denied(e) => ("denied", None, Some(e)),
        Outcome::Error(e) => ("error", None, Some(e)),
    };
    let tool_call_id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO app.tool_calls (id, tenant_id, agent_run_id, tool, status, args_digest, args_preview, result_preview, duration_ms)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9)",
    )
    .bind(tool_call_id)
    .bind(run.tenant_id)
    .bind(run.id)
    .bind(&call.tool)
    .bind(status)
    .bind(digest(&call.args))
    .bind(preview(&call.args))
    .bind(result.as_ref().map(preview).or_else(|| error.as_ref().map(|e| json!({"error": e.code}))))
    .bind(started.elapsed().as_millis().min(i32::MAX as u128) as i32)
    .execute(&mut *tx)
    .await?;
    if status == "denied" {
        audit::record(
            &mut tx,
            AuditEntry {
                tenant_id: Some(run.tenant_id),
                actor_type: "agent",
                actor_id: Some(run.id.to_string()),
                action: "tool_call.denied",
                subject_type: Some("tool_call"),
                subject_id: Some(tool_call_id.to_string()),
                data: json!({"tool": call.tool, "code": error.as_ref().map(|e| e.code), "agent": run.agent}),
                ip: None,
                request_id: None,
            },
        )
        .await?;
    }
    // reload cost after llm.complete accounting
    let cost: i64 = sqlx::query_scalar("SELECT cost_usd_micros FROM app.agent_runs WHERE id = $1")
        .bind(run.id)
        .fetch_one(&mut *tx)
        .await?;
    tx.commit().await?;
    let counted = if status == "denied" {
        calls_so_far
    } else {
        calls_so_far + 1
    };
    let run_now = RunRow {
        cost_usd_micros: cost,
        ..run
    };
    Ok(ToolCallResult {
        tool_call_id,
        status,
        result,
        error,
        budget_remaining: remaining(&run_now, counted),
    })
}

const READABLE: &[(&str, &str)] = &[
    ("project", "projects"),
    ("analysis_job", "analysis_jobs"),
    ("page_audit", "page_audits"),
    ("report", "reports"),
    ("plan", "plans"),
    ("site_draft", "site_drafts"),
];

async fn execute(tx: &mut Tx, run: &RunRow, tool: &str, args: &Value) -> Result<Outcome, ApiError> {
    match tool {
        "data.read" => {
            let ty = args.get("type").and_then(Value::as_str).unwrap_or_default();
            let Some((_, table)) = READABLE.iter().find(|(t, _)| *t == ty) else {
                return Ok(Outcome::Error(err(
                    "invalid_args",
                    "type must be one of project|analysis_job|page_audit|report|plan|site_draft",
                    false,
                )));
            };
            let Some(id) = args
                .get("id")
                .and_then(Value::as_str)
                .and_then(|s| Uuid::parse_str(s).ok())
            else {
                return Ok(Outcome::Error(err("invalid_args", "id must be a uuid", false)));
            };
            // RLS + explicit tenant filter: another tenant's id is indistinguishable from a missing one
            let row: Option<(Value,)> = sqlx::query_as(&format!(
                "SELECT to_jsonb(t) FROM app.{table} t WHERE t.id = $1 AND t.tenant_id = $2"
            ))
            .bind(id)
            .bind(run.tenant_id)
            .fetch_optional(&mut **tx)
            .await?;
            Ok(match row {
                Some((v,)) => Outcome::Ok(strip_pii(v)),
                None => Outcome::Error(err("invalid_args", "not_found", false)),
            })
        }
        "approval.request" => {
            if run.autonomy_level() != 2 {
                return Ok(Outcome::Denied(err(
                    "not_allowed",
                    "approval.request requires autonomy_level=2",
                    false,
                )));
            }
            let s = |k: &str| args.get(k).and_then(Value::as_str);
            let (Some(action), Some(subject_type), Some(subject_id), Some(dig)) = (
                s("action"),
                s("subject_type"),
                s("subject_id").and_then(|x| Uuid::parse_str(x).ok()),
                s("subject_digest"),
            ) else {
                return Ok(Outcome::Error(err(
                    "invalid_args",
                    "action, subject_type, subject_id, subject_digest are required",
                    false,
                )));
            };
            let Ok(digest) = hex::decode(dig) else {
                return Ok(Outcome::Error(err("invalid_args", "subject_digest must be hex", false)));
            };
            let res = approvals::request(
                tx,
                NewApproval {
                    tenant_id: run.tenant_id,
                    action,
                    subject_type,
                    subject_id,
                    subject_digest: digest,
                    reason: s("reason").map(|r| r.chars().take(1000).collect()),
                    impact: args.get("impact").cloned().unwrap_or_else(|| json!({})),
                    requested_by_user: None,
                    requested_by_run: Some(run.id),
                },
            )
            .await;
            Ok(match res {
                Ok(a) => Outcome::NeedsApproval(json!({"approval_id": a.id, "status": a.status})),
                Err(ApiError::Validation(m, _)) => Outcome::Error(err("invalid_args", m, false)),
                Err(ApiError::Conflict(m)) => Outcome::Error(err("invalid_args", m, false)),
                Err(e) => return Err(e),
            })
        }
        "llm.complete" => {
            // The call itself happens in agent-runtime; core records usage + cost (05 §4).
            let n = |k: &str| args.get(k).and_then(Value::as_i64).unwrap_or(-1);
            let (tin, tout, cost) = (n("tokens_in"), n("tokens_out"), n("cost_usd_micros"));
            if tin < 0 || tout < 0 || cost < 0 {
                return Ok(Outcome::Error(err(
                    "invalid_args",
                    "tokens_in, tokens_out, cost_usd_micros (>=0) are required",
                    false,
                )));
            }
            sqlx::query(
                "UPDATE app.agent_runs SET tokens_in = tokens_in + $2, tokens_out = tokens_out + $3,
                        cost_usd_micros = cost_usd_micros + $4,
                        model_provider = COALESCE($5, model_provider), model = COALESCE($6, model)
                  WHERE id = $1",
            )
            .bind(run.id)
            .bind(tin.min(i32::MAX as i64) as i32)
            .bind(tout.min(i32::MAX as i64) as i32)
            .bind(cost)
            .bind(args.get("model_provider").and_then(Value::as_str))
            .bind(args.get("model").and_then(Value::as_str))
            .execute(&mut **tx)
            .await?;
            Ok(Outcome::Ok(json!({"recorded": true})))
        }
        // Phase 1+ tools (safe-fetch, site-audit, savers, site-builder, chromium QA)
        _ => Ok(Outcome::Error(err(
            "internal",
            format!("{tool} is not implemented yet (Phase 1)"),
            false,
        ))),
    }
}

/// Remove obvious PII (emails, phone-like digit runs) from string values handed to agents.
pub fn strip_pii(v: Value) -> Value {
    match v {
        Value::String(s) => Value::String(redact_text(&s)),
        Value::Array(a) => Value::Array(a.into_iter().map(strip_pii).collect()),
        Value::Object(m) => Value::Object(m.into_iter().map(|(k, v)| (k, strip_pii(v))).collect()),
        o => o,
    }
}

fn redact_text(s: &str) -> String {
    let words: Vec<String> = s
        .split(' ')
        .map(|w| {
            let digits = w.chars().filter(|c| c.is_ascii_digit()).count();
            let phoneish = digits >= 8 && w.chars().all(|c| c.is_ascii_digit() || "+-().".contains(c));
            let email = w.contains('@') && w.split('@').nth(1).is_some_and(|d| d.contains('.'));
            if email {
                "[email]".to_string()
            } else if phoneish {
                "[phone]".to_string()
            } else {
                w.to_string()
            }
        })
        .collect();
    words.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pii_and_preview() {
        assert_eq!(
            redact_text("call +971501234567 or a@b.co now"),
            "call [phone] or [email] now"
        );
        let p = preview(&json!({"api_key": "x", "nested": {"Password": "y", "ok": 1}}));
        assert_eq!(
            p,
            json!({"api_key": "[redacted]", "nested": {"Password": "[redacted]", "ok": 1}})
        );
    }
}
