//! SEC-06 (sessions, cookies, CSRF), SEC-07 (legacy PBKDF2 upgrade), NX-008 password reset.
use crate::app;
use crate::common::Session;
use nexora_core::modules::auth::{password, service::sha256};
use serde_json::json;
use uuid::Uuid;

#[tokio::test]
async fn sec06_signup_login_session_cookie_csrf_logout() {
    let Some(t) = app!() else { return };
    let s = t.signup("Owner@Example.com", "عيادة المثال").await;

    // stored securely: argon2id params from 02 §2, token only as sha256
    let (hash, email): (String, String) = sqlx::query_as("SELECT password_hash, email FROM app.users WHERE id = $1")
        .bind(s.user_id)
        .fetch_one(&t.owner)
        .await
        .unwrap();
    assert!(hash.starts_with("$argon2id$v=19$m=19456,t=2,p=1$"));
    assert_eq!(email, "owner@example.com");
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM app.sessions WHERE token_hash = $1")
        .bind(sha256(&s.token))
        .fetch_one(&t.owner)
        .await
        .unwrap();
    assert_eq!(n, 1);
    let raw: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM app.sessions WHERE convert_from(token_hash, 'LATIN1') LIKE '%' || $1 || '%'",
    )
    .bind(&s.token[..16])
    .fetch_one(&t.owner)
    .await
    .unwrap();
    assert_eq!(raw, 0, "raw token must not be stored");

    // /me via bearer
    let r = t.call("GET", "/v1/me", None, &s.bearer()).await;
    assert_eq!(r.status, 200);
    assert_eq!(r.body["role"], "owner");
    assert_eq!(r.body["tenant"]["locale"], "ar");
    assert!(r.body["tenant"]["slug"].as_str().unwrap().starts_with("t-"));
    assert_eq!(r.body["memberships"].as_array().unwrap().len(), 1);

    // duplicate email -> 409
    let r = t
        .call(
            "POST",
            "/v1/auth/signup",
            Some(json!({"email": "owner@example.com", "password": "another-long-phrase", "tenant_name": "X"})),
            &[("x-forwarded-for", "10.9.9.9".into())],
        )
        .await;
    assert_eq!(r.status, 409);
    // weak password -> 400 with field error
    let r = t
        .call(
            "POST",
            "/v1/auth/signup",
            Some(json!({"email": "weak@example.com", "password": "1234567890", "tenant_name": "X"})),
            &[("x-forwarded-for", "10.9.9.8".into())],
        )
        .await;
    assert_eq!(r.status, 400);
    assert_eq!(r.body["errors"][0]["field"], "password");

    // login: wrong password and unknown email give the same 401
    let bad1 = t.login("owner@example.com", "wrong-password-123").await;
    let bad2 = t.login("nobody@example.com", "wrong-password-123").await;
    assert_eq!(bad1.status, 401);
    assert_eq!(bad1.body["detail"], bad2.body["detail"]);
    assert_eq!(bad1.body["code"], "unauthenticated");
    let failed: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM app.audit_log WHERE action = 'auth.login_failed' AND tenant_id IS NULL",
    )
    .fetch_one(&t.owner)
    .await
    .unwrap();
    assert_eq!(failed, 2);

    let ok = t.login("owner@example.com", "a-long-unique-phrase").await;
    assert_eq!(ok.status, 200, "{}", ok.body);
    let cookie_tok = ok.cookie("nx_session").unwrap();
    let csrf = ok.cookie("nx_csrf").unwrap();
    let sc = ok.cookies().join("\n");
    assert!(sc.contains("HttpOnly") && sc.contains("SameSite=Lax") && sc.contains("Secure"));

    // cookie auth: GET works without CSRF
    let cookie = format!("nx_session={cookie_tok}; nx_csrf={csrf}");
    let r = t.call("GET", "/v1/me", None, &[("cookie", cookie.clone())]).await;
    assert_eq!(r.status, 200);
    // cookie auth: unsafe method without / with wrong CSRF header -> 403
    let r = t
        .call("POST", "/v1/auth/logout", None, &[("cookie", cookie.clone())])
        .await;
    assert_eq!(r.status, 403);
    let r = t
        .call(
            "POST",
            "/v1/auth/logout",
            None,
            &[("cookie", cookie.clone()), ("x-csrf-token", "nope".into())],
        )
        .await;
    assert_eq!(r.status, 403);
    // correct double-submit -> 204, then the session is dead
    let r = t
        .call(
            "POST",
            "/v1/auth/logout",
            None,
            &[("cookie", cookie.clone()), ("x-csrf-token", csrf.clone())],
        )
        .await;
    assert_eq!(r.status, 204);
    let r = t.call("GET", "/v1/me", None, &[("cookie", cookie)]).await;
    assert_eq!(r.status, 401);
    // the signup bearer session is independent and still valid
    assert_eq!(t.call("GET", "/v1/me", None, &s.bearer()).await.status, 200);
    // garbage token
    assert_eq!(
        t.call("GET", "/v1/me", None, &[("authorization", "Bearer nope".into())])
            .await
            .status,
        401
    );
}

#[tokio::test]
async fn sec06_sliding_expiry_renews_when_less_than_7_days_left() {
    let Some(t) = app!() else { return };
    let s = t.signup("slide@example.com", "Slide").await;
    sqlx::query("UPDATE app.sessions SET expires_at = now() + interval '3 days' WHERE token_hash = $1")
        .bind(sha256(&s.token))
        .execute(&t.owner)
        .await
        .unwrap();
    assert_eq!(t.call("GET", "/v1/me", None, &s.bearer()).await.status, 200);
    let days: f64 = sqlx::query_scalar(
        "SELECT extract(epoch FROM expires_at - now())::float8 / 86400 FROM app.sessions WHERE token_hash = $1",
    )
    .bind(sha256(&s.token))
    .fetch_one(&t.owner)
    .await
    .unwrap();
    assert!(days > 29.0, "renewed to 30 days, got {days}");
    // expired session -> 401
    sqlx::query("UPDATE app.sessions SET expires_at = now() - interval '1 minute' WHERE token_hash = $1")
        .bind(sha256(&s.token))
        .execute(&t.owner)
        .await
        .unwrap();
    assert_eq!(t.call("GET", "/v1/me", None, &s.bearer()).await.status, 401);
}

#[tokio::test]
async fn sec07_legacy_pbkdf2_login_upgrades_to_argon2id() {
    let Some(t) = app!() else { return };
    let owner = t.signup("someone@example.com", "Legacy Co").await;
    let salt = "00112233445566778899aabbccddeeff";
    let legacy = password::legacy_pbkdf2_hex("old-live-password", salt);
    let uid = Uuid::now_v7();
    sqlx::query("INSERT INTO app.users (id, email, legacy_pbkdf2_hash, legacy_pbkdf2_salt, legacy_d1_id) VALUES ($1, 'legacy@example.com', $2, $3, 'd1-user-1')")
        .bind(uid)
        .bind(&legacy)
        .bind(salt)
        .execute(&t.owner)
        .await
        .unwrap();
    t.add_member(owner.tenant_id, uid, "member").await;

    assert_eq!(t.login("legacy@example.com", "wrong-password-xx").await.status, 401);
    let r = t.login("legacy@example.com", "old-live-password").await;
    assert_eq!(r.status, 200, "{}", r.body);
    assert_eq!(r.body["me"]["role"], "member");
    let (h, lh, ls): (Option<String>, Option<String>, Option<String>) =
        sqlx::query_as("SELECT password_hash, legacy_pbkdf2_hash, legacy_pbkdf2_salt FROM app.users WHERE id = $1")
            .bind(uid)
            .fetch_one(&t.owner)
            .await
            .unwrap();
    assert!(h.unwrap().starts_with("$argon2id$"));
    assert!(lh.is_none() && ls.is_none(), "legacy fields cleared");
    // second login goes through argon2id
    assert_eq!(t.login("legacy@example.com", "old-live-password").await.status, 200);
}

#[tokio::test]
async fn nx008_password_reset_single_use_and_revokes_sessions() {
    let Some(t) = app!() else { return };
    let s: Session = t.signup("reset@example.com", "Reset Co").await;
    let ip = [("x-forwarded-for", "10.7.7.7".to_string())];

    // unknown email: same 202, no mail
    let r = t
        .call(
            "POST",
            "/v1/auth/password-reset/request",
            Some(json!({"email": "ghost@example.com"})),
            &ip,
        )
        .await;
    assert_eq!(r.status, 202);
    assert!(t.mail.sent.lock().unwrap().is_empty());

    let r = t
        .call(
            "POST",
            "/v1/auth/password-reset/request",
            Some(json!({"email": "reset@example.com"})),
            &ip,
        )
        .await;
    assert_eq!(r.status, 202);
    let mail = t.mail.sent.lock().unwrap().last().cloned().expect("reset mail");
    assert_eq!(mail.to, "reset@example.com");
    let token = mail
        .text
        .split("token=")
        .nth(1)
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap()
        .to_string();
    assert!(token.len() >= 32);
    // token stored hashed only
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM app.password_resets WHERE token_hash = $1")
        .bind(sha256(&token))
        .fetch_one(&t.owner)
        .await
        .unwrap();
    assert_eq!(n, 1);

    let r = t
        .call(
            "POST",
            "/v1/auth/password-reset/confirm",
            Some(json!({"token": token, "password": "brand-new-phrase-1"})),
            &ip,
        )
        .await;
    assert_eq!(r.status, 204, "{}", r.body);
    // all sessions revoked
    assert_eq!(t.call("GET", "/v1/me", None, &s.bearer()).await.status, 401);
    // single use
    let r = t
        .call(
            "POST",
            "/v1/auth/password-reset/confirm",
            Some(json!({"token": token, "password": "brand-new-phrase-2"})),
            &ip,
        )
        .await;
    assert_eq!(r.status, 400);
    assert_eq!(t.login("reset@example.com", "a-long-unique-phrase").await.status, 401);
    assert_eq!(t.login("reset@example.com", "brand-new-phrase-1").await.status, 200);

    // expired token rejected
    let r = t
        .call(
            "POST",
            "/v1/auth/password-reset/request",
            Some(json!({"email": "reset@example.com"})),
            &ip,
        )
        .await;
    assert_eq!(r.status, 202);
    let mail = t.mail.sent.lock().unwrap().last().cloned().unwrap();
    let token2 = mail
        .text
        .split("token=")
        .nth(1)
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap()
        .to_string();
    sqlx::query("UPDATE app.password_resets SET expires_at = now() - interval '1 second' WHERE token_hash = $1")
        .bind(sha256(&token2))
        .execute(&t.owner)
        .await
        .unwrap();
    let r = t
        .call(
            "POST",
            "/v1/auth/password-reset/confirm",
            Some(json!({"token": token2, "password": "brand-new-phrase-3"})),
            &ip,
        )
        .await;
    assert_eq!(r.status, 400);
    let audit: i64 = sqlx::query_scalar("SELECT count(*) FROM app.audit_log WHERE action = 'auth.password_reset'")
        .fetch_one(&t.owner)
        .await
        .unwrap();
    assert_eq!(audit, 1);
}
