//! Integration-test harness: a fresh database per test on a real PostgreSQL (+ Redis when set).
//! Env: NEXORA_TEST_DATABASE_URL = owner URL, e.g. postgres://nexora_owner@127.0.0.1:55432/postgres
//!      NEXORA_TEST_REDIS_URL    = redis://127.0.0.1:56379 (tests needing Redis are skipped without it)
//! Runtime pools connect as nexora_app / nexora_worker (NOBYPASSRLS) exactly like production.
#![allow(dead_code)]
use axum::body::Body;
use axum::http::{HeaderMap, Method, Request, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use nexora_core::config::Config;
use nexora_core::modules::notifications::MemoryMailer;
use nexora_core::{db, http::router::router, AppState};
use serde_json::{json, Value};
use sqlx::{Connection, PgPool};
use tower::ServiceExt;
use uuid::Uuid;

pub const ROLES_SQL: &str = include_str!("../../../../../infrastructure/compose/initdb/00_roles.sql");

pub struct TestApp {
    pub app: Router,
    pub state: AppState,
    /// owner/superuser pool on the test database (bypasses RLS: for setup & assertions only)
    pub owner: PgPool,
    pub db_name: String,
    pub mail: MemoryMailer,
}

pub struct Resp {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub body: Value,
}

impl Resp {
    pub fn cookies(&self) -> Vec<String> {
        self.headers
            .get_all("set-cookie")
            .iter()
            .filter_map(|v| v.to_str().ok().map(str::to_string))
            .collect()
    }
    pub fn cookie(&self, name: &str) -> Option<String> {
        self.cookies().iter().find_map(|c| {
            let first = c.split(';').next()?;
            let (k, v) = first.split_once('=')?;
            (k == name).then(|| v.to_string())
        })
    }
}

fn split_url(url: &str) -> (String, String) {
    // postgres://user[:pw]@host:port/db -> (scheme, host:port)
    let rest = url
        .strip_prefix("postgres://")
        .or_else(|| url.strip_prefix("postgresql://"))
        .expect("postgres url");
    let after_at = rest.rsplit_once('@').map(|(_, h)| h).unwrap_or(rest);
    let hostport = after_at.split('/').next().unwrap().to_string();
    ("postgres".into(), hostport)
}

pub fn role_url(base: &str, role: &str, db: &str) -> String {
    let (_, hp) = split_url(base);
    match std::env::var("NEXORA_TEST_ROLE_PASSWORD") {
        Ok(pw) if !pw.is_empty() => format!("postgres://{role}:{pw}@{hp}/{db}"),
        _ => format!("postgres://{role}@{hp}/{db}"),
    }
}

pub fn owner_url_for(base: &str, db: &str) -> String {
    let i = base.rfind('/').expect("db in url");
    format!("{}/{}", &base[..i], db)
}

pub fn redis_url() -> Option<String> {
    std::env::var("NEXORA_TEST_REDIS_URL").ok().filter(|s| !s.is_empty())
}

/// Returns None (test is skipped) when NEXORA_TEST_DATABASE_URL is not set.
pub async fn spawn() -> Option<TestApp> {
    spawn_with(|_| {}).await
}

pub async fn spawn_with(tweak: impl FnOnce(&mut Config)) -> Option<TestApp> {
    let Ok(base) = std::env::var("NEXORA_TEST_DATABASE_URL") else {
        eprintln!("SKIP: NEXORA_TEST_DATABASE_URL not set");
        return None;
    };
    let db_name = format!("nx_test_{}", Uuid::now_v7().simple());
    {
        let mut c = sqlx::PgConnection::connect(&base).await.expect("connect owner");
        // tests run in parallel: serialize the cluster-wide role DDL
        sqlx::query("SELECT pg_advisory_lock(424242)")
            .execute(&mut c)
            .await
            .expect("lock");
        sqlx::raw_sql(ROLES_SQL).execute(&mut c).await.expect("roles");
        // CI (password auth): give the runtime roles the CI-only password
        if let Ok(pw) = std::env::var("NEXORA_TEST_ROLE_PASSWORD") {
            if !pw.is_empty() {
                for r in ["nexora_app", "nexora_worker", "nexora_admin"] {
                    let lit = pw.replace('\'', "''");
                    sqlx::raw_sql(&format!("ALTER ROLE {r} PASSWORD '{lit}'"))
                        .execute(&mut c)
                        .await
                        .expect("role password");
                }
            }
        }
        drop_stale_test_dbs(&mut c).await;
        sqlx::query("SELECT pg_advisory_unlock(424242)")
            .execute(&mut c)
            .await
            .expect("unlock");
        sqlx::query(&format!("CREATE DATABASE {db_name}"))
            .execute(&mut c)
            .await
            .expect("create db");
    }
    let owner_url = owner_url_for(&base, &db_name);
    db::migrate(&owner_url).await.expect("migrations");
    // migrations are idempotent: a second run (every deploy) is a no-op
    db::migrate(&owner_url).await.expect("migrations re-run");
    let owner = PgPool::connect(&owner_url).await.expect("owner pool");
    let mut cfg = Config::for_tests(
        &role_url(&base, "nexora_app", &db_name),
        &role_url(&base, "nexora_worker", &db_name),
        redis_url(),
    );
    tweak(&mut cfg);
    let state = AppState::build(cfg).await.expect("state");
    let mail = state.memory_mailer.clone().expect("memory mailer");
    Some(TestApp {
        app: router(state.clone()),
        state,
        owner,
        db_name,
        mail,
    })
}

impl TestApp {
    pub async fn call(&self, method: &str, path: &str, body: Option<Value>, headers: &[(&str, String)]) -> Resp {
        let mut b = Request::builder()
            .method(Method::from_bytes(method.as_bytes()).unwrap())
            .uri(path);
        for (k, v) in headers {
            b = b.header(*k, v);
        }
        let req = match body {
            Some(v) => b
                .header("content-type", "application/json")
                .body(Body::from(v.to_string()))
                .unwrap(),
            None => b.body(Body::empty()).unwrap(),
        };
        self.raw(req).await
    }

    pub async fn raw(&self, req: Request<Body>) -> Resp {
        let res = self.app.clone().oneshot(req).await.unwrap();
        let status = res.status();
        let headers = res.headers().clone();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        let body = if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes).unwrap_or(Value::String(String::from_utf8_lossy(&bytes).into()))
        };
        Resp { status, headers, body }
    }

    pub async fn signup(&self, email: &str, tenant: &str) -> Session {
        let r = self
            .call(
                "POST",
                "/v1/auth/signup",
                Some(json!({"email": email, "password": "a-long-unique-phrase", "name": "Test", "tenant_name": tenant, "tenant_kind": "business", "locale": "ar"})),
                &[("x-forwarded-for", format!("10.0.{}.{}", rand_octet(), rand_octet()))],
            )
            .await;
        assert_eq!(r.status, StatusCode::CREATED, "signup: {}", r.body);
        Session::from_resp(&r)
    }

    pub async fn login(&self, email: &str, password: &str) -> Resp {
        self.call(
            "POST",
            "/v1/auth/login",
            Some(json!({"email": email, "password": password})),
            &[("x-forwarded-for", format!("10.1.{}.{}", rand_octet(), rand_octet()))],
        )
        .await
    }

    /// Add an existing user to a tenant with a role (owner pool: setup only).
    pub async fn add_member(&self, tenant_id: Uuid, user_id: Uuid, role: &str) {
        sqlx::query("INSERT INTO app.memberships (tenant_id, user_id, role) VALUES ($1, $2, $3)")
            .bind(tenant_id)
            .bind(user_id)
            .bind(role)
            .execute(&self.owner)
            .await
            .unwrap();
    }

    /// Create a user with a session in `tenant_id` (owner pool) and return the bearer token.
    pub async fn member_session(&self, tenant_id: Uuid, role: &str) -> Session {
        let email = format!("m{}@example.com", Uuid::now_v7().simple());
        let other = self.signup(&email, "Other Co").await;
        self.add_member(tenant_id, other.user_id, role).await;
        let r = self
            .call(
                "PUT",
                "/v1/me/active-tenant",
                Some(json!({"tenant_id": tenant_id})),
                &other.bearer(),
            )
            .await;
        assert_eq!(r.status, StatusCode::OK, "{}", r.body);
        Session { tenant_id, ..other }
    }
}

/// Test databases are left behind for debugging; drop the ones older than 20 minutes
/// (age read from the UUIDv7 in the name) so local runs don't fill the disk.
async fn drop_stale_test_dbs(c: &mut sqlx::PgConnection) {
    let names: Vec<String> = sqlx::query_scalar("SELECT datname::text FROM pg_database WHERE datname LIKE 'nx_test_%'")
        .fetch_all(&mut *c)
        .await
        .unwrap_or_default();
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;
    for n in names {
        let Ok(u) = Uuid::parse_str(&n["nx_test_".len()..]) else {
            continue;
        };
        let Some(ts) = u.get_timestamp() else { continue };
        let (secs, nanos) = ts.to_unix();
        let ms = secs * 1000 + (nanos / 1_000_000) as u64;
        if now_ms.saturating_sub(ms) > 20 * 60 * 1000 {
            let _ = sqlx::query(&format!("DROP DATABASE IF EXISTS {n} WITH (FORCE)"))
                .execute(&mut *c)
                .await;
        }
    }
}

fn rand_octet() -> u8 {
    (Uuid::new_v4().as_bytes()[0] % 250) + 1
}

#[derive(Clone, Debug)]
pub struct Session {
    pub token: String,
    pub csrf: Option<String>,
    pub user_id: Uuid,
    pub tenant_id: Uuid,
}

impl Session {
    pub fn from_resp(r: &Resp) -> Self {
        Session {
            token: r.body["token"].as_str().unwrap().to_string(),
            csrf: r.cookie("nx_csrf"),
            user_id: Uuid::parse_str(r.body["me"]["user"]["id"].as_str().unwrap()).unwrap(),
            tenant_id: Uuid::parse_str(r.body["me"]["tenant"]["id"].as_str().unwrap()).unwrap(),
        }
    }
    pub fn bearer(&self) -> Vec<(&'static str, String)> {
        vec![("authorization", format!("Bearer {}", self.token))]
    }
}
