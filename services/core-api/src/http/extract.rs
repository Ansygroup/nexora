//! Extractors: RequestId, ClientIp, AuthCtx (bearer or cookie + CSRF double-submit).
use crate::http::error::ApiError;
use crate::modules::auth::service as auth;
use crate::modules::tenancy::Role;
use crate::state::AppState;
use axum::extract::{ConnectInfo, FromRef, FromRequestParts};
use axum::http::request::Parts;
use axum::http::{header, Method};
use std::net::SocketAddr;
use uuid::Uuid;

#[derive(Clone, Debug)]
pub struct RequestId(pub String);

impl<S: Send + Sync> FromRequestParts<S> for RequestId {
    type Rejection = std::convert::Infallible;
    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Self::Rejection> {
        Ok(RequestId(
            parts
                .headers
                .get("x-request-id")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("")
                .to_string(),
        ))
    }
}

#[derive(Clone, Debug)]
pub struct ClientIp(pub String);

impl<S> FromRequestParts<S> for ClientIp
where
    AppState: FromRef<S>,
    S: Send + Sync,
{
    type Rejection = std::convert::Infallible;
    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let st = AppState::from_ref(state);
        if st.cfg.trust_proxy_headers {
            if let Some(ip) = parts
                .headers
                .get("x-forwarded-for")
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.split(',').next())
                .map(|s| s.trim().to_string())
                .filter(|s| s.parse::<std::net::IpAddr>().is_ok())
            {
                return Ok(ClientIp(ip));
            }
        }
        let ip = parts
            .extensions
            .get::<ConnectInfo<SocketAddr>>()
            .map(|c| c.0.ip().to_string())
            .unwrap_or_else(|| "unknown".into());
        Ok(ClientIp(ip))
    }
}

pub fn cookie(parts: &Parts, name: &str) -> Option<String> {
    parts
        .headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|kv| kv.trim().split_once('='))
        .find(|(k, _)| *k == name)
        .map(|(_, v)| v.to_string())
}

/// Authenticated request context (02 §2).
#[derive(Clone, Debug)]
pub struct AuthCtx {
    pub user_id: Uuid,
    pub tenant_id: Uuid,
    pub role: Role,
    pub session_id: Uuid,
    pub session_created_at: time::OffsetDateTime,
    pub via_cookie: bool,
}

impl<S> FromRequestParts<S> for AuthCtx
where
    AppState: FromRef<S>,
    S: Send + Sync,
{
    type Rejection = ApiError;
    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let st = AppState::from_ref(state);
        let bearer = parts
            .headers
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "))
            .map(|s| s.trim().to_string());
        let (token, via_cookie) = match bearer {
            Some(t) => (t, false),
            None => match cookie(parts, auth::SESSION_COOKIE) {
                Some(t) => (t, true),
                None => return Err(ApiError::Unauthenticated),
            },
        };
        if via_cookie && !matches!(parts.method, Method::GET | Method::HEAD | Method::OPTIONS) {
            // CSRF double-submit: X-CSRF-Token must equal the nx_csrf cookie
            let header_tok = parts.headers.get("x-csrf-token").and_then(|v| v.to_str().ok());
            let cookie_tok = cookie(parts, auth::CSRF_COOKIE);
            let ok =
                matches!((header_tok, cookie_tok.as_deref()), (Some(h), Some(c)) if !c.is_empty() && auth::ct_eq(h, c));
            if !ok {
                return Err(ApiError::Forbidden("csrf_token_missing_or_invalid".into()));
            }
        }
        auth::authenticate(&st, &token, via_cookie).await
    }
}
