//! Audit log writer (02 §6). Append-only (DB trigger + revoked UPDATE/DELETE grants).
use crate::db::Tx;
use serde_json::Value;
use uuid::Uuid;

#[derive(Debug, Clone)]
pub struct AuditEntry<'a> {
    pub tenant_id: Option<Uuid>,
    pub actor_type: &'a str, // user | agent | system | public
    pub actor_id: Option<String>,
    pub action: &'a str,
    pub subject_type: Option<&'a str>,
    pub subject_id: Option<String>,
    pub data: Value,
    pub ip: Option<String>,
    pub request_id: Option<String>,
}

/// Keys never written to audit data, whatever the caller passes.
const REDACT: &[&str] = &["password", "token", "secret", "api_key", "authorization", "cookie"];

fn redact(v: Value) -> Value {
    match v {
        Value::Object(m) => Value::Object(
            m.into_iter()
                .filter(|(k, _)| !REDACT.iter().any(|r| k.to_ascii_lowercase().contains(r)))
                .map(|(k, v)| (k, redact(v)))
                .collect(),
        ),
        Value::Array(a) => Value::Array(a.into_iter().map(redact).collect()),
        other => other,
    }
}

/// Written in the same transaction as the action.
pub async fn record(tx: &mut Tx, e: AuditEntry<'_>) -> Result<(), sqlx::Error> {
    let ip = e.ip.filter(|ip| ip.parse::<std::net::IpAddr>().is_ok());
    sqlx::query(
        "INSERT INTO app.audit_log (tenant_id, actor_type, actor_id, action, subject_type, subject_id, data, ip, request_id)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8::inet, $9)",
    )
    .bind(e.tenant_id)
    .bind(e.actor_type)
    .bind(e.actor_id)
    .bind(e.action)
    .bind(e.subject_type)
    .bind(e.subject_id)
    .bind(redact(e.data))
    .bind(ip)
    .bind(e.request_id)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn redacts_secret_like_keys() {
        let v = redact(serde_json::json!({"email":"a@b.c","password":"x","nested":{"reset_token":"y","ok":1}}));
        assert_eq!(v, serde_json::json!({"email":"a@b.c","nested":{"ok":1}}));
    }
}
