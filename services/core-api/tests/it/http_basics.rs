//! NX-004 basics: health, readiness, problem+json shape, request id, body limit, rate limit (NX-012).
use crate::app;
use axum::body::Body;
use axum::http::Request;
use serde_json::json;

#[tokio::test]
async fn health_ready_problem_shape_and_request_id() {
    let Some(t) = app!() else { return };
    for p in ["/healthz", "/v1/healthz"] {
        let r = t.call("GET", p, None, &[]).await;
        assert_eq!(r.status, 200);
        assert_eq!(r.body["status"], "ok");
        assert!(r.headers.get("x-request-id").is_some());
    }
    let r = t.call("GET", "/readyz", None, &[]).await;
    assert_eq!(r.status, 200, "{}", r.body);
    // migration bookkeeping only in public (regression: an `app` copy made re-runs re-apply 0001)
    let schemas: Vec<String> = sqlx::query_scalar(
        "SELECT table_schema::text FROM information_schema.tables WHERE table_name = '_sqlx_migrations'",
    )
    .fetch_all(&t.owner)
    .await
    .unwrap();
    assert_eq!(schemas, vec!["public".to_string()]);

    // problem+json on 404 with request_id + instance, client request id propagated
    let r = t
        .call("GET", "/v1/nope", None, &[("x-request-id", "req-123".into())])
        .await;
    assert_eq!(r.status, 404);
    assert_eq!(r.headers["content-type"], "application/problem+json");
    assert_eq!(r.headers["x-request-id"], "req-123");
    assert_eq!(r.body["code"], "not_found");
    assert_eq!(r.body["type"], "https://docs.nexora.example/errors/not_found");
    assert_eq!(r.body["request_id"], "req-123");
    assert_eq!(r.body["instance"], "/v1/nope");
    assert_eq!(r.body["status"], 404);

    // unauthenticated
    let r = t.call("GET", "/v1/me", None, &[]).await;
    assert_eq!(r.status, 401);
    assert_eq!(r.body["code"], "unauthenticated");

    // body limit 1 MB -> 413
    let big = "x".repeat(1024 * 1024 + 10);
    let req = Request::builder()
        .method("POST")
        .uri("/v1/auth/login")
        .header("content-type", "application/json")
        .body(Body::from(format!("{{\"email\":\"{big}\",\"password\":\"x\"}}")))
        .unwrap();
    let r = t.raw(req).await;
    assert_eq!(r.status, 413);
}

#[tokio::test]
async fn readyz_is_503_without_database() {
    let Some(t) = crate::common::spawn_with(|c| {
        c.database_url = "postgres://nexora_app@127.0.0.1:1/none".into();
    })
    .await
    else {
        return;
    };
    let r = t.call("GET", "/readyz", None, &[]).await;
    assert_eq!(r.status, 503);
    assert_eq!(r.headers["content-type"], "application/problem+json");
    assert!(r.body["detail"].as_str().unwrap().contains("db=false"));
    // liveness stays green
    assert_eq!(t.call("GET", "/healthz", None, &[]).await.status, 200);
}

#[tokio::test]
async fn nx012_eleventh_login_attempt_gets_429_with_retry_after() {
    let Some(t) = app!() else { return };
    // random IP: rate-limit keys live in a shared Redis across test runs
    let oct = uuid::Uuid::new_v4().as_bytes()[0];
    let ip = [("x-forwarded-for", format!("10.200.{oct}.1"))];
    for i in 0..10 {
        let r = t
            .call(
                "POST",
                "/v1/auth/login",
                Some(json!({"email": format!("u{i}@example.com"), "password": "wrong-password"})),
                &ip,
            )
            .await;
        assert_eq!(r.status, 401, "attempt {i}");
    }
    let r = t
        .call(
            "POST",
            "/v1/auth/login",
            Some(json!({"email": "z@example.com", "password": "wrong-password"})),
            &ip,
        )
        .await;
    assert_eq!(r.status, 429);
    assert_eq!(r.body["code"], "rate_limited");
    let ra: u64 = r.headers["retry-after"].to_str().unwrap().parse().unwrap();
    assert!((1..=900).contains(&ra));
    assert_eq!(r.body["retry_after_seconds"].as_u64().unwrap(), ra);
    // another IP is unaffected
    let r = t
        .call(
            "POST",
            "/v1/auth/login",
            Some(json!({"email": "z@example.com", "password": "wrong-password"})),
            &[("x-forwarded-for", format!("10.200.{oct}.2"))],
        )
        .await;
    assert_eq!(r.status, 401);
}
