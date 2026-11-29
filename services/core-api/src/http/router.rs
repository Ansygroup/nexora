//! Router + middleware stack (02 §1, §9).
use crate::http::error::{problem_response, PROBLEM_CT};
use crate::modules::{agents, approvals, auth, tenancy};
use crate::state::AppState;
use axum::body::{to_bytes, Body};
use axum::extract::{DefaultBodyLimit, Request, State};
use axum::http::{header, HeaderName, HeaderValue, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use serde_json::json;
use std::sync::atomic::Ordering;
use tower_http::catch_panic::CatchPanicLayer;
use tower_http::request_id::{MakeRequestUuid, PropagateRequestIdLayer, SetRequestIdLayer};
use tower_http::trace::TraceLayer;

pub const BODY_LIMIT: usize = 1024 * 1024;
static X_REQUEST_ID: HeaderName = HeaderName::from_static("x-request-id");

/// Method/path pairs implemented by this build (used by `nexora-core routes` and the OpenAPI drift check).
pub const ROUTES: &[(&str, &str)] = &[
    ("GET", "/healthz"),
    ("GET", "/readyz"),
    ("POST", "/auth/signup"),
    ("POST", "/auth/login"),
    ("POST", "/auth/logout"),
    ("POST", "/auth/password-reset/request"),
    ("POST", "/auth/password-reset/confirm"),
    ("GET", "/me"),
    ("PUT", "/me/active-tenant"),
    ("GET", "/tenant"),
    ("PATCH", "/tenant"),
    ("GET", "/tenant/members"),
    ("GET", "/tenant/audit-log"),
    ("GET", "/approvals"),
    ("GET", "/approvals/{approval_id}"),
    ("POST", "/approvals/{approval_id}/decision"),
];

pub fn router(state: AppState) -> Router {
    let v1 = Router::new()
        .route("/healthz", get(healthz))
        .route("/readyz", get(readyz))
        .route("/auth/signup", post(auth::routes::signup))
        .route("/auth/login", post(auth::routes::login))
        .route("/auth/logout", post(auth::routes::logout))
        .route("/auth/password-reset/request", post(auth::routes::reset_request))
        .route("/auth/password-reset/confirm", post(auth::routes::reset_confirm))
        .route("/me", get(auth::routes::me))
        .route("/me/active-tenant", put(auth::routes::set_active_tenant))
        .route("/tenant", get(tenancy::routes::get).patch(tenancy::routes::patch))
        .route("/tenant/members", get(tenancy::routes::members))
        .route("/tenant/audit-log", get(tenancy::routes::audit_log))
        .route("/approvals", get(approvals::list))
        .route("/approvals/{approval_id}", get(approvals::get))
        .route("/approvals/{approval_id}/decision", post(approvals::decide));

    let internal = Router::new()
        .route("/agent-runs", post(agents::internal::create_child))
        .route("/agent-runs/{id}/start", post(agents::internal::start))
        .route("/agent-runs/{id}/result", post(agents::internal::result))
        .route("/agent-runs/{id}/heartbeat", post(agents::internal::heartbeat))
        .route("/tool-calls", post(agents::internal::tool_calls));

    Router::new()
        .route("/healthz", get(healthz))
        .route("/readyz", get(readyz))
        .route("/metrics", get(metrics))
        .nest("/v1", v1)
        .nest("/internal/v1", internal)
        .fallback(not_found)
        .layer(middleware::from_fn(problem_enricher))
        .layer(DefaultBodyLimit::max(BODY_LIMIT))
        .layer(CatchPanicLayer::custom(|_: Box<dyn std::any::Any + Send>| {
            // never leak panic payloads
            problem_response(StatusCode::INTERNAL_SERVER_ERROR, "internal", "Internal error", None)
        }))
        .layer(TraceLayer::new_for_http())
        .layer(PropagateRequestIdLayer::new(X_REQUEST_ID.clone()))
        .layer(SetRequestIdLayer::new(X_REQUEST_ID.clone(), MakeRequestUuid))
        .with_state(state)
}

async fn not_found() -> Response {
    crate::http::error::ApiError::NotFound.into_response()
}

pub async fn healthz() -> Json<serde_json::Value> {
    Json(json!({"status": "ok"}))
}

/// 200 only when DB is reachable, migrations are applied and Redis (if configured) answers.
pub async fn readyz(State(st): State<AppState>) -> Response {
    let db_ok = sqlx::query("SELECT 1").execute(&st.db).await.is_ok();
    let mig_ok = db_ok && crate::db::migrations_applied(&st.db).await;
    let redis_ok = match &st.redis {
        None => true,
        Some(cm) => {
            let mut c = cm.clone();
            redis::cmd("PING").query_async::<String>(&mut c).await.is_ok()
        }
    };
    if db_ok && mig_ok && redis_ok {
        Json(json!({"status": "ready"})).into_response()
    } else {
        let detail = format!("db={db_ok} migrations={mig_ok} redis={redis_ok}");
        problem_response(
            StatusCode::SERVICE_UNAVAILABLE,
            "internal",
            "Service unavailable",
            Some(detail),
        )
    }
}

/// Prometheus text format (minimal; OTel exporter is configured separately).
pub async fn metrics(State(st): State<AppState>) -> Response {
    let m = &st.relay_metrics;
    let body = format!(
        "# HELP outbox_lag_seconds Age of the oldest unpublished outbox event.\n# TYPE outbox_lag_seconds gauge\noutbox_lag_seconds {}\n# HELP outbox_published_total Events relayed to Redis Streams.\n# TYPE outbox_published_total counter\noutbox_published_total {}\n",
        m.outbox_lag_seconds.load(Ordering::Relaxed),
        m.published_total.load(Ordering::Relaxed),
    );
    ([(header::CONTENT_TYPE, "text/plain; version=0.0.4")], body).into_response()
}

/// Adds `instance` and `request_id` to every problem+json body.
async fn problem_enricher(req: Request, next: Next) -> Response {
    let path = req.uri().path().to_string();
    let rid = req
        .headers()
        .get(&X_REQUEST_ID)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    let res = next.run(req).await;
    let is_problem = res
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.starts_with(PROBLEM_CT));
    if !is_problem {
        return res;
    }
    let (mut parts, body) = res.into_parts();
    let Ok(bytes) = to_bytes(body, 64 * 1024).await else {
        return Response::from_parts(parts, Body::empty());
    };
    let mut v: serde_json::Value = serde_json::from_slice(&bytes).unwrap_or_else(|_| json!({}));
    if let Some(o) = v.as_object_mut() {
        o.insert("instance".into(), json!(path));
        o.insert("request_id".into(), json!(rid));
    }
    let out = serde_json::to_vec(&v).unwrap_or_default();
    parts.headers.remove(header::CONTENT_LENGTH);
    parts
        .headers
        .insert(header::CONTENT_TYPE, HeaderValue::from_static(PROBLEM_CT));
    Response::from_parts(parts, Body::from(out))
}
