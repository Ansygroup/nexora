//! Config from environment (validated at boot). Open product decisions (email provider, AI
//! provider, domain, hosting) are env-driven with no hard-coded vendor.
use std::env;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EmailProvider {
    /// Writes emails to the log (default; no external send).
    Log,
    /// Plain SMTP without auth/TLS — dev only (mailpit on localhost:1025).
    SmtpDev { host: String, port: u16 },
    /// In-memory outbox used by tests.
    Memory,
}

#[derive(Clone, Debug)]
pub struct Config {
    pub bind_addr: String,
    pub database_url: String,
    pub database_url_worker: String,
    pub redis_url: Option<String>,
    pub events_stream: String,
    /// Redis key prefix for rate-limit windows (RATE_LIMIT_PREFIX, default `rl`)
    pub rate_limit_prefix: String,
    pub session_cookie_domain: Option<String>,
    pub cookie_secure: bool,
    pub internal_api_token: Option<String>,
    pub email_provider: EmailProvider,
    pub email_from: String,
    pub app_base_url: String,
    pub trust_proxy_headers: bool,
    pub run_background_tasks: bool,
    pub agents_enabled: bool,
}

fn var(name: &str) -> Option<String> {
    env::var(name).ok().filter(|v| !v.trim().is_empty())
}

impl Config {
    pub fn from_env() -> anyhow::Result<Self> {
        let database_url = var("DATABASE_URL").ok_or_else(|| anyhow::anyhow!("DATABASE_URL is required"))?;
        let database_url_worker = var("DATABASE_URL_WORKER").unwrap_or_else(|| database_url.clone());
        let email_provider = match var("EMAIL_PROVIDER").as_deref().unwrap_or("log") {
            "log" => EmailProvider::Log,
            "memory" => EmailProvider::Memory,
            "smtp_dev" => EmailProvider::SmtpDev {
                host: var("SMTP_HOST").unwrap_or_else(|| "127.0.0.1".into()),
                port: var("SMTP_PORT").and_then(|p| p.parse().ok()).unwrap_or(1025),
            },
            other => anyhow::bail!(
                "EMAIL_PROVIDER={other} is not implemented yet (supported: log, smtp_dev, memory). \
                 The production email provider is an open decision."
            ),
        };
        Ok(Self {
            bind_addr: var("BIND_ADDR").unwrap_or_else(|| "0.0.0.0:8080".into()),
            database_url,
            database_url_worker,
            redis_url: var("REDIS_URL"),
            events_stream: var("EVENTS_STREAM").unwrap_or_else(|| "nexora:events".into()),
            rate_limit_prefix: var("RATE_LIMIT_PREFIX").unwrap_or_else(|| "rl".into()),
            session_cookie_domain: var("SESSION_COOKIE_DOMAIN"),
            cookie_secure: var("COOKIE_SECURE").map(|v| v != "false").unwrap_or(true),
            internal_api_token: var("INTERNAL_API_TOKEN"),
            email_provider,
            email_from: var("EMAIL_FROM").unwrap_or_else(|| "NEXORA <no-reply@localhost>".into()),
            app_base_url: var("APP_BASE_URL").unwrap_or_else(|| "http://localhost:3000".into()),
            trust_proxy_headers: var("TRUST_PROXY_HEADERS").map(|v| v == "true").unwrap_or(false),
            run_background_tasks: var("RUN_BACKGROUND_TASKS").map(|v| v != "false").unwrap_or(true),
            agents_enabled: var("AGENTS_ENABLED").map(|v| v != "false").unwrap_or(true),
        })
    }

    /// Config for tests / embedding: explicit values, no env.
    pub fn for_tests(database_url: &str, worker_url: &str, redis_url: Option<String>) -> Self {
        Self {
            bind_addr: "127.0.0.1:0".into(),
            database_url: database_url.into(),
            database_url_worker: worker_url.into(),
            redis_url,
            events_stream: format!("nexora:test:{}", uuid::Uuid::now_v7().simple()),
            rate_limit_prefix: format!("rl-test-{}", uuid::Uuid::now_v7().simple()),
            session_cookie_domain: None,
            cookie_secure: true,
            internal_api_token: Some("test-internal-token-not-a-secret".into()),
            email_provider: EmailProvider::Memory,
            email_from: "NEXORA <no-reply@localhost>".into(),
            app_base_url: "http://localhost:3000".into(),
            trust_proxy_headers: true,
            run_background_tasks: false,
            agents_enabled: true,
        }
    }
}
