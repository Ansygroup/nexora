use nexora_core::config::Config;
use nexora_core::{db, http, AppState};
use std::net::SocketAddr;
use tracing_subscriber::{fmt, EnvFilter};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    fmt()
        .json()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info,tower_http=info,sqlx=warn")),
        )
        .init();

    let cmd = std::env::args().nth(1).unwrap_or_else(|| "serve".into());
    match cmd.as_str() {
        // run SQLx migrations with DATABASE_URL_MIGRATE (owner role) or DATABASE_URL
        "migrate" => {
            let url = std::env::var("DATABASE_URL_MIGRATE").or_else(|_| std::env::var("DATABASE_URL"))?;
            db::migrate(&url).await?;
            tracing::info!("migrations applied");
            Ok(())
        }
        // print implemented public routes (used by tools/check-openapi-routes.py in CI)
        "routes" => {
            for (m, p) in http::router::ROUTES {
                println!("{m} {p}");
            }
            Ok(())
        }
        "serve" => {
            let cfg = Config::from_env()?;
            let addr: SocketAddr = cfg.bind_addr.parse()?;
            let run_bg = cfg.run_background_tasks;
            let st = AppState::build(cfg).await?;
            if run_bg {
                nexora_core::spawn_background(&st);
            }
            let app = http::router::router(st);
            let listener = tokio::net::TcpListener::bind(addr).await?;
            tracing::info!(%addr, "nexora-core listening");
            axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>())
                .with_graceful_shutdown(async {
                    let _ = tokio::signal::ctrl_c().await;
                })
                .await?;
            Ok(())
        }
        other => anyhow::bail!("unknown command {other} (serve | migrate | routes)"),
    }
}
