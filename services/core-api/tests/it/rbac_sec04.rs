//! SEC-04: RBAC over HTTP (the full matrix is unit-tested in modules::tenancy::policy) + NX-010 audit.
use crate::app;
use serde_json::json;

#[tokio::test]
async fn sec04_roles_enforced_on_tenant_settings_and_audit_log() {
    let Some(t) = app!() else { return };
    let owner = t.signup("o@example.com", "Acme Clinic").await;
    let admin = t.member_session(owner.tenant_id, "admin").await;
    let member = t.member_session(owner.tenant_id, "member").await;
    let viewer = t.member_session(owner.tenant_id, "viewer").await;

    for (s, expect) in [(&owner, 200), (&admin, 200), (&member, 403), (&viewer, 403)] {
        let r = t
            .call("PATCH", "/v1/tenant", Some(json!({"locale": "en"})), &s.bearer())
            .await;
        assert_eq!(r.status, expect, "PATCH /tenant: {}", r.body);
        let r = t.call("GET", "/v1/tenant/audit-log", None, &s.bearer()).await;
        assert_eq!(r.status, expect, "GET audit-log");
        // reads are allowed for every role
        assert_eq!(t.call("GET", "/v1/tenant", None, &s.bearer()).await.status, 200);
        assert_eq!(t.call("GET", "/v1/tenant/members", None, &s.bearer()).await.status, 200);
        assert_eq!(t.call("GET", "/v1/approvals", None, &s.bearer()).await.status, 200);
    }
    let r = t
        .call("PATCH", "/v1/tenant", Some(json!({"locale": "fr"})), &owner.bearer())
        .await;
    assert_eq!(r.status, 400);
    let r = t
        .call("PATCH", "/v1/tenant", Some(json!({"name": "Acme 2"})), &owner.bearer())
        .await;
    assert_eq!(r.body["name"], "Acme 2");
    assert_eq!(r.body["locale"], "en");

    let r = t.call("GET", "/v1/tenant/members", None, &viewer.bearer()).await;
    assert_eq!(r.body["items"].as_array().unwrap().len(), 4);

    // audit log: newest first, paginated, redacted, tenant-scoped
    let r = t
        .call("GET", "/v1/tenant/audit-log?limit=2", None, &owner.bearer())
        .await;
    let items = r.body["items"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0]["action"], "tenant.updated");
    let cursor = r.body["next_cursor"].as_str().unwrap().to_string();
    let r2 = t
        .call(
            "GET",
            &format!("/v1/tenant/audit-log?limit=100&cursor={cursor}"),
            None,
            &owner.bearer(),
        )
        .await;
    let actions: Vec<&str> = r2.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["action"].as_str().unwrap())
        .collect();
    assert!(actions.contains(&"auth.signup"), "{actions:?}");
    assert!(r2.body["next_cursor"].is_null());
    let all = format!("{}{}", r.body, r2.body);
    assert!(!all.contains("password") && !all.contains("token"));

    // members of a tenant can switch only to tenants they belong to
    let r = t.call("GET", "/v1/me", None, &member.bearer()).await;
    assert_eq!(r.body["role"], "member");
    assert_eq!(r.body["memberships"].as_array().unwrap().len(), 2);
}
