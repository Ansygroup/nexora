//! SEC-09: Tool Gateway + internal API (allow-list, tenant scope, budgets, recording).
use crate::app;
use crate::common::TestApp;
use nexora_core::db;
use nexora_core::modules::agents::runs::{self, Budget, NewTask};
use serde_json::{json, Value};
use time::format_description::well_known::Rfc3339;
use time::OffsetDateTime;
use uuid::Uuid;

const TOKEN: &str = "test-internal-token-not-a-secret";

fn task(agent: &str, tools: &[&str], max_calls: i64, max_cost: i64, autonomy: i64) -> NewTask {
    serde_json::from_value(json!({
        "correlation_id": Uuid::now_v7(),
        "agent": agent,
        "skill": "business-intelligence",
        "skill_version": "1.0.0",
        "goal": "understand the business",
        "input": {"project_id": Uuid::now_v7()},
        "allowed_tools": tools,
        "budget": {
            "max_cost_usd_micros": max_cost,
            "max_tool_calls": max_calls,
            "deadline_at": (OffsetDateTime::now_utc() + time::Duration::minutes(10)).format(&Rfc3339).unwrap()
        },
        "autonomy_level": autonomy
    }))
    .unwrap()
}

async fn root_run(t: &TestApp, tenant: Uuid, nt: &NewTask) -> Uuid {
    let mut tx = db::begin_tenant(&t.state.db, tenant).await.unwrap();
    let (id, _) = runs::insert_run(&mut tx, tenant, None, nt).await.unwrap();
    tx.commit().await.unwrap();
    id
}

fn h(run: Uuid) -> Vec<(&'static str, String)> {
    vec![
        ("authorization", format!("Bearer {TOKEN}")),
        ("x-agent-run-id", run.to_string()),
    ]
}

async fn start(t: &TestApp, run: Uuid) -> Value {
    let r = t
        .call(
            "POST",
            &format!("/internal/v1/agent-runs/{run}/start"),
            Some(json!({"model_provider": "fake", "model": "fake-1"})),
            &h(run),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.body);
    r.body
}

async fn tool(t: &TestApp, run: Uuid, name: &str, args: Value) -> Value {
    let r = t
        .call(
            "POST",
            "/internal/v1/tool-calls",
            Some(json!({"agent_run_id": run, "tool": name, "args": args})),
            &h(run),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.body);
    r.body
}

#[tokio::test]
async fn sec09_gateway_allow_list_tenant_scope_budget() {
    let Some(t) = app!() else { return };
    let a = t.signup("ga@example.com", "Gate A").await;
    let b = t.signup("gb@example.com", "Gate B").await;
    let mut proj = vec![];
    for (tid, dom) in [(a.tenant_id, "a.example"), (b.tenant_id, "b.example")] {
        let id: Uuid = sqlx::query_scalar(
            "INSERT INTO app.projects (tenant_id, name, website_url, domain) VALUES ($1, 'Owner +971501234567', $2, $3) RETURNING id",
        )
        .bind(tid)
        .bind(format!("https://{dom}/"))
        .bind(dom)
        .fetch_one(&t.owner)
        .await
        .unwrap();
        proj.push(id);
    }
    let run = root_run(
        &t,
        a.tenant_id,
        &task("business-director", &["data.read", "llm.complete"], 4, 50_000, 1),
    )
    .await;

    // auth: wrong token, missing run header, run not running yet
    let r = t
        .call(
            "POST",
            "/internal/v1/tool-calls",
            Some(json!({"agent_run_id": run, "tool": "data.read", "args": {}})),
            &[
                ("authorization", "Bearer wrong".into()),
                ("x-agent-run-id", run.to_string()),
            ],
        )
        .await;
    assert_eq!(r.status, 401);
    let r = t
        .call(
            "POST",
            "/internal/v1/tool-calls",
            Some(json!({"agent_run_id": run, "tool": "data.read", "args": {}})),
            &h(run),
        )
        .await;
    assert_eq!(r.status, 409, "run is queued, not running");

    let task_json = start(&t, run).await;
    assert_eq!(task_json["task_id"], run.to_string());
    assert_eq!(task_json["tenant_id"], a.tenant_id.to_string());

    // allowed + own tenant: ok, PII stripped
    let r = tool(&t, run, "data.read", json!({"type": "project", "id": proj[0]})).await;
    assert_eq!(r["status"], "ok", "{r}");
    assert_eq!(r["result"]["domain"], "a.example");
    assert_eq!(r["result"]["name"], "Owner [phone]");
    assert_eq!(r["budget_remaining"]["tool_calls"], 3);
    // other tenant's id: not found (indistinguishable from missing)
    let r = tool(&t, run, "data.read", json!({"type": "project", "id": proj[1]})).await;
    assert_eq!(r["status"], "error");
    assert_eq!(r["error"]["message"], "not_found");
    // not in allow-list: denied + audited
    let r = tool(&t, run, "approval.request", json!({})).await;
    assert_eq!(r["status"], "denied");
    assert_eq!(r["error"]["code"], "not_allowed");
    let denied: i64 =
        sqlx::query_scalar("SELECT count(*) FROM app.audit_log WHERE action = 'tool_call.denied' AND actor_id = $1")
            .bind(run.to_string())
            .fetch_one(&t.owner)
            .await
            .unwrap();
    assert_eq!(denied, 1);
    // llm.complete accounting pushes cost over the budget
    let r = tool(&t, run, "llm.complete", json!({"tokens_in": 1000, "tokens_out": 500, "cost_usd_micros": 60_000, "model_provider": "fake", "model": "fake-1"})).await;
    assert_eq!(r["status"], "ok");
    assert_eq!(r["budget_remaining"]["cost_usd_micros"], 0);
    // next call: budget_exceeded and the run is stopped
    let r = tool(&t, run, "data.read", json!({"type": "project", "id": proj[0]})).await;
    assert_eq!(r["status"], "denied");
    assert_eq!(r["error"]["code"], "budget_exceeded");
    let (status, cost): (String, i64) =
        sqlx::query_as("SELECT status, cost_usd_micros FROM app.agent_runs WHERE id = $1")
            .bind(run)
            .fetch_one(&t.owner)
            .await
            .unwrap();
    assert_eq!(status, "budget_exceeded");
    assert_eq!(cost, 60_000);
    let r = t
        .call(
            "POST",
            "/internal/v1/tool-calls",
            Some(json!({"agent_run_id": run, "tool": "data.read", "args": {}})),
            &h(run),
        )
        .await;
    assert_eq!(r.status, 409, "stopped run refuses further calls");

    // every call recorded with digest + redacted preview
    let n: i64 =
        sqlx::query_scalar("SELECT count(*) FROM app.tool_calls WHERE agent_run_id = $1 AND length(args_digest) = 32")
            .bind(run)
            .fetch_one(&t.owner)
            .await
            .unwrap();
    assert_eq!(n, 5);
    let ev: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM app.outbox_events WHERE topic = 'agent_run.finished' AND aggregate_id = $1",
    )
    .bind(run)
    .fetch_one(&t.owner)
    .await
    .unwrap();
    assert_eq!(ev, 1);
}

#[tokio::test]
async fn sec09_tool_call_count_budget_and_approval_autonomy() {
    let Some(t) = app!() else { return };
    let a = t.signup("gc@example.com", "Gate C").await;
    // autonomy 1: approval.request denied even when allow-listed
    let r1 = root_run(
        &t,
        a.tenant_id,
        &task("creative-director", &["approval.request", "data.read"], 2, 1_000_000, 1),
    )
    .await;
    start(&t, r1).await;
    let digest = hex::encode([1u8; 32]);
    let args = json!({"action": "publish_site", "subject_type": "site_draft", "subject_id": Uuid::now_v7(), "subject_digest": digest, "reason": "ready"});
    let r = tool(&t, r1, "approval.request", args.clone()).await;
    assert_eq!(r["status"], "denied");
    // tool-call count budget: 2 non-denied calls, then exceeded
    tool(&t, r1, "data.read", json!({"type": "plan", "id": Uuid::now_v7()})).await;
    tool(&t, r1, "data.read", json!({"type": "plan", "id": Uuid::now_v7()})).await;
    let r = tool(&t, r1, "data.read", json!({"type": "plan", "id": Uuid::now_v7()})).await;
    assert_eq!(r["error"]["code"], "budget_exceeded");

    // autonomy 2: approval.request -> needs_approval + pending approval requested_by agent
    let r2 = root_run(
        &t,
        a.tenant_id,
        &task("creative-director", &["approval.request"], 5, 1_000_000, 2),
    )
    .await;
    start(&t, r2).await;
    let r = tool(&t, r2, "approval.request", args).await;
    assert_eq!(r["status"], "needs_approval", "{r}");
    let aid = r["result"]["approval_id"].as_str().unwrap();
    let (status, by_run): (String, Option<Uuid>) =
        sqlx::query_as("SELECT status, requested_by_run FROM app.approvals WHERE id = $1::uuid")
            .bind(aid)
            .fetch_one(&t.owner)
            .await
            .unwrap();
    assert_eq!(status, "pending");
    assert_eq!(by_run, Some(r2));
    // there is no tool to decide: unknown tool -> 400 validation
    let r = t
        .call(
            "POST",
            "/internal/v1/tool-calls",
            Some(json!({"agent_run_id": r2, "tool": "approval.decide", "args": {}})),
            &h(r2),
        )
        .await;
    assert_eq!(r.status, 400);
    // run header must match the body
    let r = t
        .call(
            "POST",
            "/internal/v1/tool-calls",
            Some(json!({"agent_run_id": r1, "tool": "data.read", "args": {}})),
            &h(r2),
        )
        .await;
    assert_eq!(r.status, 403);
}

#[tokio::test]
async fn internal_child_runs_result_and_heartbeat() {
    let Some(t) = app!() else { return };
    let a = t.signup("gd@example.com", "Gate D").await;
    let parent = root_run(
        &t,
        a.tenant_id,
        &task("business-director", &["data.read"], 10, 100_000, 1),
    )
    .await;
    start(&t, parent).await;

    // may_spawn: business-director -> research-specialist only
    let mut child = serde_json::to_value(json!({
        "correlation_id": Uuid::now_v7(), "agent": "seo-specialist", "skill": "technical-seo", "skill_version": "1.0.0",
        "goal": "x", "input": {}, "allowed_tools": ["data.read"], "autonomy_level": 1,
        "budget": {"max_cost_usd_micros": 10_000, "max_tool_calls": 5, "deadline_at": (OffsetDateTime::now_utc() + time::Duration::minutes(5)).format(&Rfc3339).unwrap()}
    }))
    .unwrap();
    let r = t
        .call("POST", "/internal/v1/agent-runs", Some(child.clone()), &h(parent))
        .await;
    assert_eq!(r.status, 403);
    child["agent"] = json!("research-specialist");
    child["skill"] = json!("competitor-research");
    // budget larger than what the parent has left -> 402 budget_exceeded
    child["budget"]["max_cost_usd_micros"] = json!(500_000);
    let r = t
        .call("POST", "/internal/v1/agent-runs", Some(child.clone()), &h(parent))
        .await;
    assert_eq!(r.status, 402);
    child["budget"]["max_cost_usd_micros"] = json!(10_000);
    // a tenant_id in the body is ignored: the child's tenant comes from the parent run
    child["tenant_id"] = json!(Uuid::now_v7());
    let r = t.call("POST", "/internal/v1/agent-runs", Some(child), &h(parent)).await;
    assert_eq!(r.status, 201, "{}", r.body);
    let cid = Uuid::parse_str(r.body["task_id"].as_str().unwrap()).unwrap();
    let (tid, par): (Uuid, Option<Uuid>) =
        sqlx::query_as("SELECT tenant_id, parent_run_id FROM app.agent_runs WHERE id = $1")
            .bind(cid)
            .fetch_one(&t.owner)
            .await
            .unwrap();
    assert_eq!((tid, par), (a.tenant_id, Some(parent)));

    // heartbeat + result
    let r = t
        .call(
            "POST",
            &format!("/internal/v1/agent-runs/{parent}/heartbeat"),
            Some(json!({"step": "analyze", "pct": 40})),
            &h(parent),
        )
        .await;
    assert_eq!(r.status, 204);
    let result = json!({
        "task_id": parent, "status": "succeeded", "skill": "business-intelligence", "skill_version": "1.0.0",
        "output": {"summary": "ok"}, "evidence": [{"kind": "user_input", "ref": "form"}],
        "usage": {"tokens_in": 10, "tokens_out": 5, "cost_usd_micros": 123, "tool_calls": 0, "duration_ms": 50}
    });
    let r = t
        .call(
            "POST",
            &format!("/internal/v1/agent-runs/{parent}/result"),
            Some(result.clone()),
            &h(parent),
        )
        .await;
    assert_eq!(r.status, 204, "{}", r.body);
    let (status, out): (String, Value) = sqlx::query_as("SELECT status, output FROM app.agent_runs WHERE id = $1")
        .bind(parent)
        .fetch_one(&t.owner)
        .await
        .unwrap();
    assert_eq!(status, "succeeded");
    assert_eq!(out["output"]["summary"], "ok");
    assert_eq!(out["evidence"][0]["kind"], "user_input");
    // result twice -> 409
    let r = t
        .call(
            "POST",
            &format!("/internal/v1/agent-runs/{parent}/result"),
            Some(result),
            &h(parent),
        )
        .await;
    assert_eq!(r.status, 409);
}

#[tokio::test]
async fn internal_api_disabled_without_token() {
    let Some(t) = crate::common::spawn_with(|c| c.internal_api_token = None).await else {
        return;
    };
    let r = t
        .call(
            "POST",
            "/internal/v1/tool-calls",
            Some(json!({"agent_run_id": Uuid::now_v7(), "tool": "data.read", "args": {}})),
            &h(Uuid::now_v7()),
        )
        .await;
    assert_eq!(r.status, 401);
    let _ = Budget {
        max_cost_usd_micros: 0,
        max_tool_calls: 0,
        max_tokens_out: None,
        deadline_at: String::new(),
    };
}
