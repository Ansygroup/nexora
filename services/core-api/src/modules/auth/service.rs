//! Auth service (NX-006/007/008): signup, login (+legacy PBKDF2 upgrade), sessions, reset.
use super::password;
use crate::db;
use crate::http::error::ApiError;
use crate::http::extract::AuthCtx;
use crate::modules::audit::{self, AuditEntry};
use crate::modules::notifications::Email;
use crate::modules::tenancy::{self, MembershipSummary, Role, Tenant};
use crate::state::AppState;
use base64::Engine;
use rand::RngCore;
use serde::Serialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

pub const SESSION_COOKIE: &str = "nx_session";
pub const CSRF_COOKIE: &str = "nx_csrf";
pub const SESSION_DAYS: i64 = 30;
pub const SLIDE_WHEN_LESS_THAN_DAYS: i64 = 7;
pub const RESET_TTL_MINUTES: i64 = 60;
pub const GENERIC_LOGIN_ERROR: &str = "invalid email or password";

pub fn random_token() -> String {
    let mut b = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut b);
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(b)
}

pub fn sha256(s: &str) -> Vec<u8> {
    Sha256::digest(s.as_bytes()).to_vec()
}

pub fn ct_eq(a: &str, b: &str) -> bool {
    a.len() == b.len() && bool::from(a.as_bytes().ct_eq(b.as_bytes()))
}

pub fn normalize_email(raw: &str) -> Result<String, ApiError> {
    let e = raw.trim().to_lowercase();
    let valid = e.len() <= 254
        && e.split_once('@').is_some_and(|(l, d)| {
            !l.is_empty()
                && d.contains('.')
                && !d.starts_with('.')
                && !d.ends_with('.')
                && !d.contains(' ')
                && !l.contains(' ')
        });
    if valid {
        Ok(e)
    } else {
        Err(ApiError::validation("email", "invalid email"))
    }
}

#[derive(Serialize, Clone, Debug)]
pub struct MeUser {
    pub id: Uuid,
    pub email: String,
    pub name: Option<String>,
    pub email_verified: bool,
}

#[derive(Serialize, Clone, Debug)]
pub struct Me {
    pub user: MeUser,
    pub tenant: Tenant,
    pub role: Role,
    pub memberships: Vec<MembershipSummary>,
}

#[derive(Serialize, Debug)]
pub struct SessionResponse {
    pub token: String,
    #[serde(with = "time::serde::rfc3339")]
    pub expires_at: OffsetDateTime,
    pub me: Me,
    #[serde(skip)]
    pub csrf: String,
}

pub struct SignupInput {
    pub email: String,
    pub password: String,
    pub name: Option<String>,
    pub tenant_name: String,
    pub tenant_kind: String,
    pub locale: String,
}

pub struct ReqMeta {
    pub ip: String,
    pub user_agent: Option<String>,
    pub request_id: String,
}

fn ip_opt(ip: &str) -> Option<String> {
    ip.parse::<std::net::IpAddr>().ok().map(|_| ip.to_string())
}

async fn load_me(st: &AppState, user_id: Uuid, tenant_id: Uuid) -> Result<(Me, Role), ApiError> {
    let mut tx = db::begin_tenant(&st.db, tenant_id).await?;
    db::set_user(&mut tx, user_id).await?;
    let u: (Uuid, String, Option<String>, Option<OffsetDateTime>) =
        sqlx::query_as("SELECT id, email, name, email_verified_at FROM app.users WHERE id = $1")
            .bind(user_id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(ApiError::Unauthenticated)?;
    let role = tenancy::role_in_tenant(&mut tx, tenant_id, user_id)
        .await?
        .ok_or(ApiError::Unauthenticated)?;
    let tenant = tenancy::get_tenant(&mut tx, tenant_id)
        .await?
        .ok_or(ApiError::Unauthenticated)?;
    let memberships = tenancy::memberships_of_user(&mut tx, user_id).await?;
    tx.commit().await?;
    Ok((
        Me {
            user: MeUser {
                id: u.0,
                email: u.1,
                name: u.2,
                email_verified: u.3.is_some(),
            },
            tenant,
            role,
            memberships,
        },
        role,
    ))
}

pub async fn me(st: &AppState, ctx: &AuthCtx) -> Result<Me, ApiError> {
    Ok(load_me(st, ctx.user_id, ctx.tenant_id).await?.0)
}

async fn create_session(
    tx: &mut db::Tx,
    user_id: Uuid,
    tenant_id: Uuid,
    meta: &ReqMeta,
) -> Result<(String, OffsetDateTime), sqlx::Error> {
    let token = random_token();
    let expires_at = OffsetDateTime::now_utc() + Duration::days(SESSION_DAYS);
    sqlx::query(
        "INSERT INTO app.sessions (id, user_id, tenant_id, token_hash, user_agent, ip, expires_at)
         VALUES ($1, $2, $3, $4, $5, $6::inet, $7)",
    )
    .bind(Uuid::now_v7())
    .bind(user_id)
    .bind(tenant_id)
    .bind(sha256(&token))
    .bind(
        meta.user_agent
            .as_deref()
            .map(|s| s.chars().take(300).collect::<String>()),
    )
    .bind(ip_opt(&meta.ip))
    .bind(expires_at)
    .execute(&mut **tx)
    .await?;
    Ok((token, expires_at))
}

pub async fn signup(st: &AppState, inp: SignupInput, meta: ReqMeta) -> Result<SessionResponse, ApiError> {
    let email = normalize_email(&inp.email)?;
    password::password_policy(&inp.password).map_err(|m| ApiError::validation("password", m))?;
    let tenant_name = inp.tenant_name.trim().to_string();
    if tenant_name.is_empty() || tenant_name.chars().count() > 120 {
        return Err(ApiError::validation(
            "tenant_name",
            "tenant_name must be 1-120 characters",
        ));
    }
    if !matches!(inp.tenant_kind.as_str(), "business" | "agency") {
        return Err(ApiError::validation(
            "tenant_kind",
            "tenant_kind must be business or agency",
        ));
    }
    if !matches!(inp.locale.as_str(), "ar" | "en") {
        return Err(ApiError::validation("locale", "locale must be ar or en"));
    }
    let name = inp
        .name
        .map(|n| n.trim().chars().take(120).collect::<String>())
        .filter(|n| !n.is_empty());
    let hash = password::hash_password(&inp.password)?;
    let user_id = Uuid::now_v7();
    let tenant_id = Uuid::now_v7();

    let mut tx = db::begin_tenant(&st.db, tenant_id).await?;
    let inserted = sqlx::query(
        "INSERT INTO app.users (id, email, name, password_hash) VALUES ($1, $2, $3, $4) ON CONFLICT (email) DO NOTHING",
    )
    .bind(user_id)
    .bind(&email)
    .bind(&name)
    .bind(&hash)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if inserted == 0 {
        return Err(ApiError::Conflict("email_already_registered".into()));
    }
    // slug uniqueness: the unique index is enforced regardless of RLS, so ON CONFLICT is safe
    let base = tenancy::slugify(&tenant_name);
    let mut created = false;
    for i in 1..50 {
        let slug = if i == 1 { base.clone() } else { format!("{base}-{i}") };
        let n = sqlx::query(
            "INSERT INTO app.tenants (id, name, slug, kind, locale) VALUES ($1, $2, $3, $4, $5) ON CONFLICT (slug) DO NOTHING",
        )
        .bind(tenant_id)
        .bind(&tenant_name)
        .bind(&slug)
        .bind(&inp.tenant_kind)
        .bind(&inp.locale)
        .execute(&mut *tx)
        .await?
        .rows_affected();
        if n == 1 {
            created = true;
            break;
        }
    }
    if !created {
        return Err(ApiError::Conflict("slug_unavailable".into()));
    }
    sqlx::query("INSERT INTO app.memberships (tenant_id, user_id, role) VALUES ($1, $2, 'owner')")
        .bind(tenant_id)
        .bind(user_id)
        .execute(&mut *tx)
        .await?;
    let (token, expires_at) = create_session(&mut tx, user_id, tenant_id, &meta).await?;
    audit::record(
        &mut tx,
        AuditEntry {
            tenant_id: Some(tenant_id),
            actor_type: "user",
            actor_id: Some(user_id.to_string()),
            action: "auth.signup",
            subject_type: Some("user"),
            subject_id: Some(user_id.to_string()),
            data: json!({"tenant_kind": inp.tenant_kind}),
            ip: Some(meta.ip.clone()),
            request_id: Some(meta.request_id.clone()),
        },
    )
    .await?;
    tx.commit().await?;
    let (me, _) = load_me(st, user_id, tenant_id).await?;
    Ok(SessionResponse {
        token,
        expires_at,
        me,
        csrf: random_token(),
    })
}

type UserRow = (Uuid, Option<String>, Option<String>, Option<String>);

pub async fn login(st: &AppState, email: &str, pw: &str, meta: ReqMeta) -> Result<SessionResponse, ApiError> {
    let email = normalize_email(email).map_err(|_| ApiError::Unauthenticated)?;
    let mut tx = st.db.begin().await?;
    let user: Option<UserRow> = sqlx::query_as(
        "SELECT id, password_hash, legacy_pbkdf2_hash, legacy_pbkdf2_salt FROM app.users WHERE email = $1",
    )
    .bind(&email)
    .fetch_optional(&mut *tx)
    .await?;
    let verified = match &user {
        Some((_, Some(phc), _, _)) => password::verify_password(pw, phc),
        Some((id, None, Some(h), Some(s))) => {
            if password::verify_legacy_pbkdf2(pw, h, s) {
                // NX-007: upgrade to argon2id and clear legacy fields
                let new_hash = password::hash_password(pw)?;
                sqlx::query(
                    "UPDATE app.users SET password_hash = $2, legacy_pbkdf2_hash = NULL, legacy_pbkdf2_salt = NULL WHERE id = $1",
                )
                .bind(id)
                .bind(new_hash)
                .execute(&mut *tx)
                .await?;
                true
            } else {
                false
            }
        }
        _ => {
            // equalize timing for unknown emails
            let _ = password::verify_password(
                pw,
                "$argon2id$v=19$m=19456,t=2,p=1$c29tZXNhbHRzb21lc2FsdA$uDdmS0y1aKXgxAqXKN1MBRUzy1wUHtCQ3dOtKM7tfyU",
            );
            false
        }
    };
    if !verified {
        audit::record(
            &mut tx,
            AuditEntry {
                tenant_id: None,
                actor_type: "public",
                actor_id: None,
                action: "auth.login_failed",
                subject_type: Some("user"),
                subject_id: user.as_ref().map(|u| u.0.to_string()),
                data: json!({}),
                ip: Some(meta.ip.clone()),
                request_id: Some(meta.request_id.clone()),
            },
        )
        .await?;
        tx.commit().await?;
        return Err(ApiError::Unauthenticated);
    }
    let user_id = user.expect("verified implies user").0;
    db::set_user(&mut tx, user_id).await?;
    let ms = tenancy::memberships_of_user(&mut tx, user_id).await?;
    let Some(first) = ms.first() else {
        tx.commit().await?;
        return Err(ApiError::Forbidden("no_active_tenant".into()));
    };
    let tenant_id = first.tenant_id;
    db::set_tenant(&mut tx, tenant_id).await?;
    let (token, expires_at) = create_session(&mut tx, user_id, tenant_id, &meta).await?;
    audit::record(
        &mut tx,
        AuditEntry {
            tenant_id: Some(tenant_id),
            actor_type: "user",
            actor_id: Some(user_id.to_string()),
            action: "auth.login",
            subject_type: Some("user"),
            subject_id: Some(user_id.to_string()),
            data: json!({}),
            ip: Some(meta.ip.clone()),
            request_id: Some(meta.request_id.clone()),
        },
    )
    .await?;
    tx.commit().await?;
    let (me, _) = load_me(st, user_id, tenant_id).await?;
    Ok(SessionResponse {
        token,
        expires_at,
        me,
        csrf: random_token(),
    })
}

type SessionRow = (Uuid, Uuid, Uuid, OffsetDateTime, OffsetDateTime);

/// Resolve a token to an AuthCtx; sliding 30-day expiry (renew when < 7 days left).
pub async fn authenticate(st: &AppState, token: &str, via_cookie: bool) -> Result<AuthCtx, ApiError> {
    if token.is_empty() || token.len() > 200 {
        return Err(ApiError::Unauthenticated);
    }
    let mut tx = st.db.begin().await?;
    let row: Option<SessionRow> = sqlx::query_as(
        "SELECT id, user_id, tenant_id, expires_at, created_at FROM app.sessions
          WHERE token_hash = $1 AND revoked_at IS NULL AND expires_at > now()",
    )
    .bind(sha256(token))
    .fetch_optional(&mut *tx)
    .await?;
    let (session_id, user_id, tenant_id, expires_at, created_at) = row.ok_or(ApiError::Unauthenticated)?;
    if expires_at - OffsetDateTime::now_utc() < Duration::days(SLIDE_WHEN_LESS_THAN_DAYS) {
        sqlx::query("UPDATE app.sessions SET expires_at = now() + interval '30 days' WHERE id = $1")
            .bind(session_id)
            .execute(&mut *tx)
            .await?;
    }
    db::set_tenant(&mut tx, tenant_id).await?;
    let role = tenancy::role_in_tenant(&mut tx, tenant_id, user_id)
        .await?
        .ok_or(ApiError::Unauthenticated)?;
    tx.commit().await?;
    Ok(AuthCtx {
        user_id,
        tenant_id,
        role,
        session_id,
        session_created_at: created_at,
        via_cookie,
    })
}

pub async fn logout(st: &AppState, ctx: &AuthCtx) -> Result<(), ApiError> {
    sqlx::query("UPDATE app.sessions SET revoked_at = now() WHERE id = $1 AND revoked_at IS NULL")
        .bind(ctx.session_id)
        .execute(&st.db)
        .await?;
    Ok(())
}

pub async fn switch_tenant(st: &AppState, ctx: &AuthCtx, tenant_id: Uuid) -> Result<Me, ApiError> {
    let mut tx = db::begin_tenant(&st.db, tenant_id).await?;
    let role = tenancy::role_in_tenant(&mut tx, tenant_id, ctx.user_id).await?;
    if role.is_none() {
        return Err(ApiError::Forbidden("not_a_member".into()));
    }
    sqlx::query("UPDATE app.sessions SET tenant_id = $2 WHERE id = $1")
        .bind(ctx.session_id)
        .bind(tenant_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(load_me(st, ctx.user_id, tenant_id).await?.0)
}

/// Always succeeds from the caller's point of view (no account enumeration).
pub async fn request_password_reset(st: &AppState, email: &str, meta: &ReqMeta) -> Result<(), ApiError> {
    let Ok(email) = normalize_email(email) else {
        return Ok(());
    };
    let user: Option<(Uuid,)> = sqlx::query_as("SELECT id FROM app.users WHERE email = $1")
        .bind(&email)
        .fetch_optional(&st.db)
        .await?;
    let Some((user_id,)) = user else { return Ok(()) };
    let token = random_token();
    sqlx::query(
        "INSERT INTO app.password_resets (id, user_id, token_hash, expires_at) VALUES ($1, $2, $3, now() + make_interval(mins => $4))",
    )
    .bind(Uuid::now_v7())
    .bind(user_id)
    .bind(sha256(&token))
    .bind(RESET_TTL_MINUTES as i32)
    .execute(&st.db)
    .await?;
    let link = format!(
        "{}/reset-password?token={}",
        st.cfg.app_base_url.trim_end_matches('/'),
        token
    );
    let sent = st
        .mailer
        .send(Email {
            to: email,
            subject: "NEXORA — إعادة تعيين كلمة المرور / Password reset".into(),
            text: format!(
                "لإعادة تعيين كلمة المرور افتح الرابط التالي (صالح لمدة ساعة):\n{link}\n\nTo reset your password open the link above (valid for 1 hour).\nIf you did not ask for this, ignore this email."
            ),
        })
        .await;
    if let Err(e) = sent {
        tracing::warn!(error = %e, request_id = %meta.request_id, "reset email failed");
    }
    Ok(())
}

pub async fn confirm_password_reset(
    st: &AppState,
    token: &str,
    new_password: &str,
    meta: &ReqMeta,
) -> Result<(), ApiError> {
    password::password_policy(new_password).map_err(|m| ApiError::validation("password", m))?;
    let hash = password::hash_password(new_password)?;
    let mut tx = st.db.begin().await?;
    // atomic single-use claim (same logic as the live Worker)
    let claimed: Option<(Uuid,)> = sqlx::query_as(
        "UPDATE app.password_resets SET used_at = now()
          WHERE token_hash = $1 AND used_at IS NULL AND expires_at > now() RETURNING user_id",
    )
    .bind(sha256(token))
    .fetch_optional(&mut *tx)
    .await?;
    let Some((user_id,)) = claimed else {
        return Err(ApiError::validation("token", "invalid or expired token"));
    };
    sqlx::query(
        "UPDATE app.users SET password_hash = $2, legacy_pbkdf2_hash = NULL, legacy_pbkdf2_salt = NULL WHERE id = $1",
    )
    .bind(user_id)
    .bind(hash)
    .execute(&mut *tx)
    .await?;
    sqlx::query("UPDATE app.sessions SET revoked_at = now() WHERE user_id = $1 AND revoked_at IS NULL")
        .bind(user_id)
        .execute(&mut *tx)
        .await?;
    audit::record(
        &mut tx,
        AuditEntry {
            tenant_id: None,
            actor_type: "user",
            actor_id: Some(user_id.to_string()),
            action: "auth.password_reset",
            subject_type: Some("user"),
            subject_id: Some(user_id.to_string()),
            data: json!({}),
            ip: Some(meta.ip.clone()),
            request_id: Some(meta.request_id.clone()),
        },
    )
    .await?;
    tx.commit().await?;
    Ok(())
}
