//! Pools, tenant-scoped transactions (02 §2) and migrations check.
use sqlx::postgres::{PgPool, PgPoolOptions};
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

pub type Tx = Transaction<'static, Postgres>;

pub static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!("./migrations");

/// Applies the embedded migrations. Uses its own pool WITHOUT the `app` search_path: the
/// `_sqlx_migrations` bookkeeping table must always resolve to `public` (an `app, public` path
/// would make a second run create `app._sqlx_migrations` and re-apply 0001).
pub async fn migrate(url: &str) -> anyhow::Result<()> {
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .acquire_timeout(std::time::Duration::from_secs(10))
        .connect(url)
        .await?;
    MIGRATOR.run(&pool).await?;
    pool.close().await;
    Ok(())
}

pub async fn connect(url: &str, max: u32) -> anyhow::Result<PgPool> {
    let pool = PgPoolOptions::new()
        .max_connections(max)
        .acquire_timeout(std::time::Duration::from_secs(5))
        // every connection runs with the app schema first
        .after_connect(|conn, _| {
            Box::pin(async move {
                sqlx::query("SET search_path = app, public").execute(conn).await?;
                Ok(())
            })
        })
        .connect_lazy(url)?;
    Ok(pool)
}

/// Begin a transaction scoped to one tenant: `set_config('app.tenant_id', $1, true)`.
/// Every query on tenant-owned tables must run inside one of these (RLS fails closed otherwise).
pub async fn begin_tenant(pool: &PgPool, tenant_id: Uuid) -> Result<Tx, sqlx::Error> {
    let mut tx = pool.begin().await?;
    set_tenant(&mut tx, tenant_id).await?;
    Ok(tx)
}

pub async fn set_tenant(tx: &mut Tx, tenant_id: Uuid) -> Result<(), sqlx::Error> {
    sqlx::query("SELECT set_config('app.tenant_id', $1, true)")
        .bind(tenant_id.to_string())
        .execute(&mut **tx)
        .await?;
    Ok(())
}

/// Sets `app.user_id` (own memberships / tenant names become readable — 0002 policies).
pub async fn set_user(tx: &mut Tx, user_id: Uuid) -> Result<(), sqlx::Error> {
    sqlx::query("SELECT set_config('app.user_id', $1, true)")
        .bind(user_id.to_string())
        .execute(&mut **tx)
        .await?;
    Ok(())
}

/// Sets `app.role` for background tasks (outbox_relay, scheduler, agent_gateway).
pub async fn set_role(tx: &mut Tx, role: &str) -> Result<(), sqlx::Error> {
    sqlx::query("SELECT set_config('app.role', $1, true)")
        .bind(role)
        .execute(&mut **tx)
        .await?;
    Ok(())
}

/// true when every embedded migration is applied (used by /readyz).
pub async fn migrations_applied(pool: &PgPool) -> bool {
    let expected = MIGRATOR.iter().count() as i64;
    match sqlx::query_scalar::<_, i64>("SELECT count(*) FROM public._sqlx_migrations WHERE success")
        .fetch_one(pool)
        .await
    {
        Ok(n) => n >= expected,
        Err(_) => false,
    }
}
