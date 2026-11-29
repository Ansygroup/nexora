//! SEC-08 (approvals without the publish part) + 7-day expiry.
use crate::app;
use nexora_core::db;
use nexora_core::modules::approvals::{self, NewApproval};
use serde_json::json;
use sha2::{Digest, Sha256};
use uuid::Uuid;

async fn new_approval(t: &crate::common::TestApp, tenant: Uuid, user: Uuid, content: &str) -> approvals::Approval {
    let mut tx = db::begin_tenant(&t.state.db, tenant).await.unwrap();
    let a = approvals::request(
        &mut tx,
        NewApproval {
            tenant_id: tenant,
            action: "publish_site",
            subject_type: "site_draft",
            subject_id: Uuid::now_v7(),
            subject_digest: Sha256::digest(content.as_bytes()).to_vec(),
            reason: Some("first publish".into()),
            impact: json!({"hostname": "acme.nexora.site", "pages": 5}),
            requested_by_user: Some(user),
            requested_by_run: None,
        },
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
    a
}

#[tokio::test]
async fn sec08_decision_rules() {
    let Some(t) = app!() else { return };
    let owner = t.signup("own@example.com", "Acme").await;
    let member = t.member_session(owner.tenant_id, "member").await;
    let other = t.signup("x@example.com", "Other").await;
    let a = new_approval(&t, owner.tenant_id, member.user_id, "bundle-v1").await;
    assert_eq!(a.status, "pending");
    assert_eq!(a.level, 2);
    let digest = a.subject_digest.clone();
    let path = format!("/v1/approvals/{}/decision", a.id);

    // listed + fetched
    let r = t
        .call("GET", "/v1/approvals?status=pending", None, &owner.bearer())
        .await;
    assert_eq!(r.body["items"][0]["id"], a.id.to_string());
    assert_eq!(r.body["items"][0]["requested_by"]["type"], "user");
    // other tenant: 404, never 403 (no existence leak)
    assert_eq!(
        t.call("GET", &format!("/v1/approvals/{}", a.id), None, &other.bearer())
            .await
            .status,
        404
    );
    assert_eq!(
        t.call(
            "POST",
            &path,
            Some(json!({"decision": "approve", "subject_digest": digest})),
            &other.bearer()
        )
        .await
        .status,
        404
    );

    // member cannot decide
    let r = t
        .call(
            "POST",
            &path,
            Some(json!({"decision": "approve", "subject_digest": digest})),
            &member.bearer(),
        )
        .await;
    assert_eq!(r.status, 403);
    // stale digest -> 409 approval_digest_mismatch
    let stale = hex::encode(Sha256::digest(b"bundle-v0"));
    let r = t
        .call(
            "POST",
            &path,
            Some(json!({"decision": "approve", "subject_digest": stale})),
            &owner.bearer(),
        )
        .await;
    assert_eq!(r.status, 409);
    assert_eq!(r.body["code"], "approval_digest_mismatch");
    // reauth: session older than 15 minutes -> 403 reauth_required
    sqlx::query("UPDATE app.sessions SET created_at = now() - interval '20 minutes' WHERE user_id = $1")
        .bind(owner.user_id)
        .execute(&t.owner)
        .await
        .unwrap();
    let r = t
        .call(
            "POST",
            &path,
            Some(json!({"decision": "approve", "subject_digest": digest})),
            &owner.bearer(),
        )
        .await;
    assert_eq!(r.status, 403);
    assert_eq!(r.body["detail"], "reauth_required");
    sqlx::query("UPDATE app.sessions SET created_at = now() WHERE user_id = $1")
        .bind(owner.user_id)
        .execute(&t.owner)
        .await
        .unwrap();
    // approve
    let r = t
        .call(
            "POST",
            &path,
            Some(json!({"decision": "approve", "subject_digest": digest, "note": "ok"})),
            &owner.bearer(),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.body);
    assert_eq!(r.body["status"], "approved");
    assert_eq!(r.body["decided_by"], owner.user_id.to_string());
    // twice -> 409
    let r = t
        .call(
            "POST",
            &path,
            Some(json!({"decision": "reject", "subject_digest": digest})),
            &owner.bearer(),
        )
        .await;
    assert_eq!(r.status, 409);

    // audit + outbox written in the same transaction
    let topics: Vec<String> =
        sqlx::query_scalar("SELECT topic FROM app.outbox_events WHERE aggregate_id = $1 ORDER BY id")
            .bind(a.id)
            .fetch_all(&t.owner)
            .await
            .unwrap();
    assert_eq!(topics, vec!["approval.requested", "approval.decided"]);
    let acts: Vec<String> = sqlx::query_scalar("SELECT action FROM app.audit_log WHERE subject_id = $1 ORDER BY id")
        .bind(a.id.to_string())
        .fetch_all(&t.owner)
        .await
        .unwrap();
    assert_eq!(acts, vec!["approval.requested", "approval.decided"]);
    let alerts: i64 =
        sqlx::query_scalar("SELECT count(*) FROM app.alerts WHERE kind = 'approval_pending' AND tenant_id = $1")
            .bind(owner.tenant_id)
            .fetch_one(&t.owner)
            .await
            .unwrap();
    assert_eq!(alerts, 1);

    // one pending approval per (subject, action)
    let mut tx = db::begin_tenant(&t.state.db, owner.tenant_id).await.unwrap();
    let sid = Uuid::now_v7();
    let mk = |sid| NewApproval {
        tenant_id: owner.tenant_id,
        action: "publish_site",
        subject_type: "site_draft",
        subject_id: sid,
        subject_digest: vec![7u8; 32],
        reason: None,
        impact: json!({}),
        requested_by_user: None,
        requested_by_run: None,
    };
    approvals::request(&mut tx, mk(sid)).await.unwrap();
    let dup = approvals::request(&mut tx, mk(sid)).await;
    assert!(matches!(dup, Err(nexora_core::http::error::ApiError::Conflict(_))));
    tx.rollback().await.unwrap();
}

#[tokio::test]
async fn sec08_expired_approval_cannot_be_decided() {
    let Some(t) = app!() else { return };
    let owner = t.signup("exp@example.com", "Exp").await;
    let a = new_approval(&t, owner.tenant_id, owner.user_id, "bundle").await;
    // default expiry = 7 days
    let secs = (a.expires_at - a.created_at).whole_seconds();
    assert!((7 * 86400 - 5..=7 * 86400 + 5).contains(&secs), "{secs}");

    sqlx::query("UPDATE app.approvals SET expires_at = now() - interval '1 second' WHERE id = $1")
        .bind(a.id)
        .execute(&t.owner)
        .await
        .unwrap();
    // decision before the scheduler runs is already refused
    let path = format!("/v1/approvals/{}/decision", a.id);
    let r = t
        .call(
            "POST",
            &path,
            Some(json!({"decision": "approve", "subject_digest": a.subject_digest})),
            &owner.bearer(),
        )
        .await;
    assert_eq!(r.status, 409);
    // scheduler (nexora_worker, app.role=scheduler) expires it across tenants
    let n = approvals::expire_due(&t.state.worker_db).await.unwrap();
    assert_eq!(n, 1);
    let r = t
        .call("GET", &format!("/v1/approvals/{}", a.id), None, &owner.bearer())
        .await;
    assert_eq!(r.body["status"], "expired");
    assert!(r.body["decided_at"].is_null());
    let ev: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM app.outbox_events WHERE topic = 'approval.expired' AND aggregate_id = $1",
    )
    .bind(a.id)
    .fetch_one(&t.owner)
    .await
    .unwrap();
    assert_eq!(ev, 1);
    // idempotent
    assert_eq!(approvals::expire_due(&t.state.worker_db).await.unwrap(), 0);
}
