use std::env;

use server::{AppState, auth::HomeAssistant};
use sqlx::sqlite::SqliteConnectOptions;
use tokio::{net::TcpListener, signal};
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();

    let path = env::var("DATABASE_PATH").unwrap_or_else(|_| "atable.db".into());
    let pool = server::open(SqliteConnectOptions::new().filename(path)).await?;

    // The HA address as phones reach it, and optionally as the server does.
    let options = options()?;
    let setting = |var, key: &str| {
        let value = env::var(var)
            .ok()
            .or_else(|| options[key].as_str().map(Into::into));
        value.filter(|v: &String| !v.is_empty())
    };
    let ha = match setting("HA_URL", "ha_url") {
        Some(url) => {
            let internal = setting("HA_INTERNAL_URL", "ha_internal_url").unwrap_or(url.clone());
            Some(HomeAssistant {
                url: url.parse()?,
                internal_url: internal.parse()?,
            })
        }
        None => {
            tracing::warn!("The Home Assistant address is not set: nobody can log in");
            None
        }
    };

    let addr = env::var("LISTEN_ADDR").unwrap_or_else(|_| "127.0.0.1:8080".into());
    let listener = TcpListener::bind(&addr).await?;
    tracing::info!(%addr, "listening");
    let state = AppState::new(pool.clone(), ha);
    axum::serve(listener, server::router(state.clone()))
        .with_graceful_shutdown(async move {
            shutdown().await;
            state.close_events();
        })
        .await?;
    pool.close().await;
    Ok(())
}

/// The HA app's Configuration tab, which Supervisor writes to a file. `null` outside HA.
fn options() -> Result<serde_json::Value, Box<dyn std::error::Error>> {
    match std::fs::read("/data/options.json") {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(serde_json::Value::Null),
        Err(e) => Err(e.into()),
    }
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
