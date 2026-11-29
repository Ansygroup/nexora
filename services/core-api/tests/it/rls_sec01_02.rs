//! SEC-01 (every tenant table has RLS + policy) and SEC-02 (cross-tenant isolation with the real app role).
use crate::app;
use nexora_core::db;
use uuid::Uuid;

/// Tables without tenant RLS by design (04-database.sql §3).
const GLOBAL: &[&str] = &[
    "users",
    "sessions",
    "password_resets",
    "tenant_links",
    "processed_events",
    "idempotency_keys",
];

#[tokio::test]
async fn sec01_every_tenant_table_has_forced_rls_and_policy() {
    let Some(t) = app!() else { return };
    let tables: Vec<(String, bool, bool)> = sqlx::query_as(
        "SELECT c.relname::text, c.relrowsecurity, c.relforcerowsecurity
           FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace
          WHERE n.nspname = 'app' AND c.relkind = 'r' ORDER BY 1",
    )
    .fetch_all(&t.owner)
    .await
    .unwrap();
    assert_eq!(tables.len(), 26, "04-database.sql defines 26 tables");
    let mut checked = 0;
    for (name, rls, force) in &tables {
        let has_tenant_col: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM information_schema.columns WHERE table_schema='app' AND table_name=$1 AND column_name='tenant_id')",
        )
        .bind(name)
        .fetch_one(&t.owner)
        .await
        .unwrap();
        if GLOBAL.contains(&name.as_str()) || (!has_tenant_col && name != "tenants") {
            continue;
        }
        assert!(*rls && *force, "{name}: RLS must be ENABLEd and FORCEd");
        let policies: Vec<String> =
            sqlx::query_scalar("SELECT policyname::text FROM pg_policies WHERE schemaname='app' AND tablename=$1")
                .bind(name)
                .fetch_all(&t.owner)
                .await
                .unwrap();
        let expected = match name.as_str() {
            "tenants" => "tenant_self",
            "audit_log" => "audit_read",
            "outbox_events" => "outbox_insert",
            _ => "tenant_isolation",
        };
        assert!(
            policies.iter().any(|p| p == expected),
            "{name}: missing policy {expected}, has {policies:?}"
        );
        checked += 1;
    }
    assert!(checked >= 20, "checked {checked} tenant tables");
    // runtime roles cannot bypass RLS
    let bypass: Vec<(String, bool, bool)> = sqlx::query_as(
        "SELECT rolname::text, rolbypassrls, rolsuper FROM pg_roles WHERE rolname IN ('nexora_app','nexora_worker')",
    )
    .fetch_all(&t.owner)
    .await
    .unwrap();
    assert_eq!(bypass.len(), 2);
    assert!(bypass.iter().all(|(_, b, s)| !b && !s), "{bypass:?}");
}

#[tokio::test]
async fn sec02_cross_tenant_reads_and_writes_are_blocked() {
    let Some(t) = app!() else { return };
    let a = t.signup("a@example.com", "Tenant A").await;
    let b = t.signup("b@example.com", "Tenant B").await;

    // projects for both tenants (owner pool = setup only)
    for (tid, dom) in [(a.tenant_id, "a.example"), (b.tenant_id, "b.example")] {
        sqlx::query("INSERT INTO app.projects (tenant_id, name, website_url, domain) VALUES ($1, 'P', $2, $3)")
            .bind(tid)
            .bind(format!("https://{dom}/"))
            .bind(dom)
            .execute(&t.owner)
            .await
            .unwrap();
    }

    // as nexora_app inside tenant A
    let mut tx = db::begin_tenant(&t.state.db, a.tenant_id).await.unwrap();
    let doms: Vec<String> = sqlx::query_scalar("SELECT domain FROM app.projects")
        .fetch_all(&mut *tx)
        .await
        .unwrap();
    assert_eq!(doms, vec!["a.example".to_string()]);
    let tenants: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM app.tenants")
        .fetch_all(&mut *tx)
        .await
        .unwrap();
    assert_eq!(tenants, vec![a.tenant_id]);
    let audit_b: i64 = sqlx::query_scalar("SELECT count(*) FROM app.audit_log WHERE tenant_id = $1")
        .bind(b.tenant_id)
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    assert_eq!(audit_b, 0);
    // UPDATE / DELETE of B's rows affect nothing
    let n = sqlx::query("UPDATE app.projects SET name = 'hacked' WHERE tenant_id = $1")
        .bind(b.tenant_id)
        .execute(&mut *tx)
        .await
        .unwrap()
        .rows_affected();
    assert_eq!(n, 0);
    // INSERT with B's tenant_id violates WITH CHECK
    let ins = sqlx::query("INSERT INTO app.projects (tenant_id, name, website_url, domain) VALUES ($1, 'X', 'https://x.example/', 'x.example')")
        .bind(b.tenant_id)
        .execute(&mut *tx)
        .await;
    let msg = ins.unwrap_err().to_string();
    assert!(msg.contains("row-level security"), "{msg}");
    tx.rollback().await.unwrap();

    // no tenant set -> fail closed (nothing visible)
    let mut tx = t.state.db.begin().await.unwrap();
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM app.projects")
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    assert_eq!(n, 0);
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM app.tenants")
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    assert_eq!(n, 0);
    tx.rollback().await.unwrap();

    // audit_log is append-only even for the app role
    let mut tx = db::begin_tenant(&t.state.db, a.tenant_id).await.unwrap();
    let upd = sqlx::query("UPDATE app.audit_log SET action = 'x'")
        .execute(&mut *tx)
        .await;
    assert!(upd.is_err());
    tx.rollback().await.unwrap();

    // worker without app.role cannot see outbox rows of any tenant
    let mut tx = t.state.worker_db.begin().await.unwrap();
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM app.outbox_events")
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    assert_eq!(n, 0);
    tx.rollback().await.unwrap();

    // over HTTP: B's token never sees A's tenant data
    let r = t.call("GET", "/v1/tenant", None, &b.bearer()).await;
    assert_eq!(r.body["id"].as_str().unwrap(), b.tenant_id.to_string());
    let r = t
        .call(
            "PUT",
            "/v1/me/active-tenant",
            Some(serde_json::json!({"tenant_id": a.tenant_id})),
            &b.bearer(),
        )
        .await;
    assert_eq!(r.status, 403);
}
