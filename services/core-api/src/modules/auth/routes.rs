//! Auth HTTP routes (/v1/auth/*, /v1/me, /v1/me/active-tenant).
use super::service::{self as svc, ReqMeta, SessionResponse};
use crate::http::error::{ApiError, ApiResult};
use crate::http::extract::{AuthCtx, ClientIp, RequestId};
use crate::ratelimit;
use crate::state::AppState;
use axum::extract::State;
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Deserialize;
use uuid::Uuid;

fn meta(ip: &ClientIp, rid: &RequestId, headers: &HeaderMap) -> ReqMeta {
    ReqMeta {
        ip: ip.0.clone(),
        user_agent: headers
            .get(header::USER_AGENT)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string),
        request_id: rid.0.clone(),
    }
}

fn cookie_attrs(st: &AppState, max_age: i64) -> String {
    let mut s = format!("Path=/; Max-Age={max_age}; SameSite=Lax");
    if st.cfg.cookie_secure {
        s.push_str("; Secure");
    }
    if let Some(d) = &st.cfg.session_cookie_domain {
        s.push_str(&format!("; Domain={d}"));
    }
    s
}

/// Body = SessionResponse; also sets `nx_session` (HttpOnly) and `nx_csrf` (readable by JS).
fn session_response(st: &AppState, status: StatusCode, s: SessionResponse) -> Response {
    let max_age = svc::SESSION_DAYS * 86_400;
    let session = format!(
        "{}={}; HttpOnly; {}",
        svc::SESSION_COOKIE,
        s.token,
        cookie_attrs(st, max_age)
    );
    let csrf = format!("{}={}; {}", svc::CSRF_COOKIE, s.csrf, cookie_attrs(st, max_age));
    let mut res = (status, Json(&s)).into_response();
    for c in [session, csrf] {
        if let Ok(v) = HeaderValue::from_str(&c) {
            res.headers_mut().append(header::SET_COOKIE, v);
        }
    }
    res
}

#[derive(Deserialize)]
pub struct SignupRequest {
    pub email: String,
    pub password: String,
    pub name: Option<String>,
    pub tenant_name: String,
    #[serde(default = "default_kind")]
    pub tenant_kind: String,
    #[serde(default = "default_locale")]
    pub locale: String,
    /// Turnstile token: verification is not wired in Phase 0 (TURNSTILE_SECRET open item) — see STATUS.md
    #[allow(dead_code)]
    pub captcha_token: Option<String>,
}
fn default_kind() -> String {
    "business".into()
}
fn default_locale() -> String {
    "ar".into()
}

pub async fn signup(
    State(st): State<AppState>,
    ip: ClientIp,
    rid: RequestId,
    headers: HeaderMap,
    Json(b): Json<SignupRequest>,
) -> ApiResult<Response> {
    st.ratelimit
        .enforce(ratelimit::AUTH, &format!("signup:{}", ip.0))
        .await?;
    let m = meta(&ip, &rid, &headers);
    let s = svc::signup(
        &st,
        svc::SignupInput {
            email: b.email,
            password: b.password,
            name: b.name,
            tenant_name: b.tenant_name,
            tenant_kind: b.tenant_kind,
            locale: b.locale,
        },
        m,
    )
    .await?;
    Ok(session_response(&st, StatusCode::CREATED, s))
}

#[derive(Deserialize)]
pub struct LoginRequest {
    pub email: String,
    pub password: String,
}

pub async fn login(
    State(st): State<AppState>,
    ip: ClientIp,
    rid: RequestId,
    headers: HeaderMap,
    Json(b): Json<LoginRequest>,
) -> ApiResult<Response> {
    // 10 / 15 min per IP and per email (02 §2); the 11th attempt gets 429 + Retry-After
    st.ratelimit
        .enforce(ratelimit::AUTH, &format!("login-ip:{}", ip.0))
        .await?;
    st.ratelimit
        .enforce(
            ratelimit::AUTH,
            &format!("login-email:{}", b.email.trim().to_lowercase()),
        )
        .await?;
    let s = svc::login(&st, &b.email, &b.password, meta(&ip, &rid, &headers)).await?;
    Ok(session_response(&st, StatusCode::OK, s))
}

pub async fn logout(State(st): State<AppState>, ctx: AuthCtx) -> ApiResult<Response> {
    svc::logout(&st, &ctx).await?;
    let mut res = StatusCode::NO_CONTENT.into_response();
    for name in [svc::SESSION_COOKIE, svc::CSRF_COOKIE] {
        if let Ok(v) = HeaderValue::from_str(&format!("{name}=; {}", cookie_attrs(&st, 0))) {
            res.headers_mut().append(header::SET_COOKIE, v);
        }
    }
    Ok(res)
}

pub async fn me(State(st): State<AppState>, ctx: AuthCtx) -> ApiResult<Json<svc::Me>> {
    Ok(Json(svc::me(&st, &ctx).await?))
}

#[derive(Deserialize)]
pub struct ActiveTenant {
    pub tenant_id: Uuid,
}

pub async fn set_active_tenant(
    State(st): State<AppState>,
    ctx: AuthCtx,
    Json(b): Json<ActiveTenant>,
) -> ApiResult<Json<svc::Me>> {
    Ok(Json(svc::switch_tenant(&st, &ctx, b.tenant_id).await?))
}

#[derive(Deserialize)]
pub struct ResetRequest {
    pub email: String,
}

pub async fn reset_request(
    State(st): State<AppState>,
    ip: ClientIp,
    rid: RequestId,
    headers: HeaderMap,
    Json(b): Json<ResetRequest>,
) -> ApiResult<StatusCode> {
    st.ratelimit
        .enforce(ratelimit::AUTH, &format!("reset:{}", ip.0))
        .await?;
    svc::request_password_reset(&st, &b.email, &meta(&ip, &rid, &headers)).await?;
    Ok(StatusCode::ACCEPTED)
}

#[derive(Deserialize)]
pub struct ResetConfirm {
    pub token: String,
    pub password: String,
}

pub async fn reset_confirm(
    State(st): State<AppState>,
    ip: ClientIp,
    rid: RequestId,
    headers: HeaderMap,
    Json(b): Json<ResetConfirm>,
) -> ApiResult<StatusCode> {
    if b.token.len() < 32 {
        return Err(ApiError::validation("token", "invalid or expired token"));
    }
    st.ratelimit
        .enforce(ratelimit::AUTH, &format!("reset-confirm:{}", ip.0))
        .await?;
    svc::confirm_password_reset(&st, &b.token, &b.password, &meta(&ip, &rid, &headers)).await?;
    Ok(StatusCode::NO_CONTENT)
}
