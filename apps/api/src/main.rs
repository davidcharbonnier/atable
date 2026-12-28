use std::env;

use api::{AppState, auth::HomeAssistant};
use sqlx::sqlite::SqliteConnectOptions;
use tokio::{net::TcpListener, signal};
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();

    let path = env::var("DATABASE_PATH").unwrap_or_else(|_| "atable.db".into());
    let pool = api::open(SqliteConnectOptions::new().filename(path)).await?;

    // The HA address as phones reach it. HA_INTERNAL_URL, if set, is how the server reaches it.
    let ha = match env::var("HA_URL") {
        Ok(url) if !url.is_empty() => {
            let internal = env::var("HA_INTERNAL_URL").unwrap_or_else(|_| url.clone());
            Some(HomeAssistant {
                url: url.parse()?,
                internal_url: internal.parse()?,
            })
        }
        _ => {
            tracing::warn!("HA_URL is not set: nobody can log in");
            None
        }
    };

    let addr = env::var("LISTEN_ADDR").unwrap_or_else(|_| "127.0.0.1:8080".into());
    let listener = TcpListener::bind(&addr).await?;
    tracing::info!(%addr, "listening");
    axum::serve(listener, api::router(AppState::new(pool.clone(), ha)))
        .with_graceful_shutdown(shutdown())
        .await?;
    pool.close().await;
    Ok(())
}

async fn shutdown() {
    let ctrl_c = async { signal::ctrl_c().await.expect("ctrl_c handler") };
    let term = async {
        signal::unix::signal(signal::unix::SignalKind::terminate())
            .expect("SIGTERM handler")
            .recv()
            .await;
    };
    tokio::select! { _ = ctrl_c => {}, _ = term => {} }
}
