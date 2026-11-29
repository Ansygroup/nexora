//! ApiError -> RFC 9457 application/problem+json (02 §9).
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Serialize;

pub const PROBLEM_CT: &str = "application/problem+json";

#[derive(Debug, Clone, Serialize)]
pub struct FieldError {
    pub field: String,
    pub message: String,
}

#[derive(Debug, thiserror::Error)]
pub enum ApiError {
    #[error("validation failed: {0}")]
    Validation(String, Vec<FieldError>),
    #[error("unauthenticated")]
    Unauthenticated,
    #[error("forbidden: {0}")]
    Forbidden(String),
    #[error("not found")]
    NotFound,
    #[error("conflict: {0}")]
    Conflict(String),
    #[error("approval digest mismatch")]
    ApprovalDigestMismatch,
    #[error("rate limited")]
    RateLimited { retry_after_seconds: u64 },
    #[error("budget exceeded")]
    BudgetExceeded,
    #[error("service unavailable: {0}")]
    Unavailable(String),
    #[error("internal: {0}")]
    Internal(#[from] anyhow::Error),
}

impl From<sqlx::Error> for ApiError {
    fn from(e: sqlx::Error) -> Self {
        ApiError::Internal(anyhow::Error::new(e))
    }
}

impl From<redis::RedisError> for ApiError {
    fn from(e: redis::RedisError) -> Self {
        ApiError::Internal(anyhow::Error::new(e))
    }
}

impl ApiError {
    pub fn validation(field: &str, message: &str) -> Self {
        ApiError::Validation(
            message.to_string(),
            vec![FieldError {
                field: field.into(),
                message: message.into(),
            }],
        )
    }

    pub fn code(&self) -> &'static str {
        match self {
            ApiError::Validation(..) => "validation_failed",
            ApiError::Unauthenticated => "unauthenticated",
            ApiError::Forbidden(_) => "forbidden",
            ApiError::NotFound => "not_found",
            ApiError::Conflict(_) => "conflict",
            ApiError::ApprovalDigestMismatch => "approval_digest_mismatch",
            ApiError::RateLimited { .. } => "rate_limited",
            ApiError::BudgetExceeded => "budget_exceeded",
            // 503 from /readyz reuses `internal` (Problem.code enum has no dedicated value).
            ApiError::Unavailable(_) | ApiError::Internal(_) => "internal",
        }
    }

    pub fn status(&self) -> StatusCode {
        match self {
            ApiError::Validation(..) => StatusCode::BAD_REQUEST,
            ApiError::Unauthenticated => StatusCode::UNAUTHORIZED,
            ApiError::Forbidden(_) => StatusCode::FORBIDDEN,
            ApiError::NotFound => StatusCode::NOT_FOUND,
            ApiError::Conflict(_) | ApiError::ApprovalDigestMismatch => StatusCode::CONFLICT,
            ApiError::RateLimited { .. } => StatusCode::TOO_MANY_REQUESTS,
            ApiError::BudgetExceeded => StatusCode::PAYMENT_REQUIRED,
            ApiError::Unavailable(_) => StatusCode::SERVICE_UNAVAILABLE,
            ApiError::Internal(_) => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }

    fn title(&self) -> &'static str {
        match self {
            ApiError::Validation(..) => "Validation failed",
            ApiError::Unauthenticated => "Unauthenticated",
            ApiError::Forbidden(_) => "Forbidden",
            ApiError::NotFound => "Not found",
            ApiError::Conflict(_) => "Conflict",
            ApiError::ApprovalDigestMismatch => "Approval digest mismatch",
            ApiError::RateLimited { .. } => "Too many requests",
            ApiError::BudgetExceeded => "Budget exceeded",
            ApiError::Unavailable(_) => "Service unavailable",
            ApiError::Internal(_) => "Internal error",
        }
    }
}

#[derive(Serialize)]
pub struct Problem {
    #[serde(rename = "type")]
    pub type_: String,
    pub title: String,
    pub status: u16,
    pub code: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub errors: Vec<FieldError>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub retry_after_seconds: Option<u64>,
}

pub fn problem_response(status: StatusCode, code: &str, title: &str, detail: Option<String>) -> Response {
    let p = Problem {
        type_: format!("https://docs.nexora.example/errors/{code}"),
        title: title.into(),
        status: status.as_u16(),
        code: code.into(),
        detail,
        errors: vec![],
        retry_after_seconds: None,
    };
    let mut res = (status, serde_json::to_string(&p).unwrap_or_default()).into_response();
    res.headers_mut()
        .insert(header::CONTENT_TYPE, HeaderValue::from_static(PROBLEM_CT));
    res
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let status = self.status();
        // Never leak internals (the live Worker returned e.message; that is removed here).
        let detail = match &self {
            ApiError::Validation(d, _) | ApiError::Forbidden(d) | ApiError::Conflict(d) => Some(d.clone()),
            ApiError::Unavailable(d) => Some(d.clone()),
            ApiError::Internal(e) => {
                tracing::error!(error = %e, "internal error");
                None
            }
            _ => None,
        };
        let (errors, retry) = match &self {
            ApiError::Validation(_, errs) => (errs.clone(), None),
            ApiError::RateLimited { retry_after_seconds } => (vec![], Some(*retry_after_seconds)),
            _ => (vec![], None),
        };
        let p = Problem {
            type_: format!("https://docs.nexora.example/errors/{}", self.code()),
            title: self.title().into(),
            status: status.as_u16(),
            code: self.code().into(),
            detail,
            errors,
            retry_after_seconds: retry,
        };
        let mut res = (status, serde_json::to_string(&p).unwrap_or_default()).into_response();
        res.headers_mut()
            .insert(header::CONTENT_TYPE, HeaderValue::from_static(PROBLEM_CT));
        if let Some(s) = retry {
            if let Ok(v) = HeaderValue::from_str(&s.to_string()) {
                res.headers_mut().insert(header::RETRY_AFTER, v);
            }
        }
        res
    }
}

pub type ApiResult<T> = Result<T, ApiError>;
