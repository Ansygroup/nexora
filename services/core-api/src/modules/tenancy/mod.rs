//! Tenancy: tenants, memberships, active tenant, RBAC (NX-009).
pub mod policy;
pub mod routes;

pub use policy::{Action, Actor, Role};

use crate::db::Tx;
use serde::Serialize;
use time::OffsetDateTime;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct Tenant {
    pub id: Uuid,
    pub name: String,
    pub slug: String,
    pub kind: String,
    pub locale: String,
    pub plan: String,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

#[derive(Debug, Clone, Serialize)]
pub struct MembershipSummary {
    pub tenant_id: Uuid,
    pub tenant_name: String,
    pub role: Role,
}

pub async fn get_tenant(tx: &mut Tx, id: Uuid) -> Result<Option<Tenant>, sqlx::Error> {
    sqlx::query_as::<_, Tenant>("SELECT id, name, slug, kind, locale, plan, created_at FROM app.tenants WHERE id = $1")
        .bind(id)
        .fetch_optional(&mut **tx)
        .await
}

/// Requires `app.user_id` set on the tx (policy member_self_read / tenant_member_read).
pub async fn memberships_of_user(tx: &mut Tx, user_id: Uuid) -> Result<Vec<MembershipSummary>, sqlx::Error> {
    let rows: Vec<(Uuid, String, String)> = sqlx::query_as(
        "SELECT m.tenant_id, t.name, m.role FROM app.memberships m
           JOIN app.tenants t ON t.id = m.tenant_id
          WHERE m.user_id = $1 AND t.status = 'active'
          ORDER BY m.created_at, m.tenant_id",
    )
    .bind(user_id)
    .fetch_all(&mut **tx)
    .await?;
    Ok(rows
        .into_iter()
        .filter_map(|(tenant_id, tenant_name, role)| {
            Role::parse(&role).map(|role| MembershipSummary {
                tenant_id,
                tenant_name,
                role,
            })
        })
        .collect())
}

/// Role of a user in the tx's tenant (tx must be tenant-scoped).
pub async fn role_in_tenant(tx: &mut Tx, tenant_id: Uuid, user_id: Uuid) -> Result<Option<Role>, sqlx::Error> {
    let r: Option<(String,)> = sqlx::query_as("SELECT role FROM app.memberships WHERE tenant_id = $1 AND user_id = $2")
        .bind(tenant_id)
        .bind(user_id)
        .fetch_optional(&mut **tx)
        .await?;
    Ok(r.and_then(|(s,)| Role::parse(&s)))
}

/// Slug from a tenant name: ascii [a-z0-9-]; non-latin names (e.g. Arabic) fall back to `t-<hex>`.
pub fn slugify(name: &str) -> String {
    let mut s = String::new();
    let mut dash = false;
    for c in name.chars().flat_map(|c| c.to_lowercase()) {
        if c.is_ascii_alphanumeric() {
            s.push(c);
            dash = false;
        } else if !dash && !s.is_empty() {
            s.push('-');
            dash = true;
        }
    }
    let s = s.trim_matches('-').chars().take(48).collect::<String>();
    if s.len() < 3 {
        format!("t-{}", &Uuid::now_v7().simple().to_string()[20..])
    } else {
        s
    }
}

#[cfg(test)]
mod tests {
    use super::slugify;
    #[test]
    fn slugs() {
        assert_eq!(slugify("Example Clinic!!"), "example-clinic");
        assert!(slugify("عيادة المثال").starts_with("t-"));
        let re_ok = |s: &str| {
            s.len() >= 2
                && s.chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        };
        assert!(re_ok(&slugify("عيادة")));
    }
}
