use std::{env, time::Duration};

use server::{AppState, auth::HomeAssistant};
use sqlx::sqlite::SqliteConnectOptions;
use tokio::{net::TcpListener, signal};
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let options = options()?;
    // `debug` is for this server only: its libraries are far too chatty there.
    let level = match options["log_level"].as_str() {
        Some("debug") => "info,server=debug".to_owned(),
        Some(level) => level.to_owned(),
        None => "info".to_owned(),
    };
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| level.into()))
        .init();
    tracing::info!(version = env!("CARGO_PKG_VERSION"), "starting");

    let path = env::var("DATABASE_PATH").unwrap_or_else(|_| "atable.db".into());
    let pool = server::open(SqliteConnectOptions::new().filename(path)).await?;

    // Both addresses are optional in Home Assistant, which says where it listens.
    let setting = |var, key: &str| {
        let value = env::var(var)
            .ok()
            .or_else(|| options[key].as_str().map(Into::into));
        value.filter(|v: &String| !v.is_empty())
    };
    let core = core_info().await;
    let url = setting("HA_URL", "ha_url");
    let internal = setting("HA_INTERNAL_URL", "ha_internal_url");
    let ha = HomeAssistant::from_settings(url.as_deref(), internal.as_deref(), core)?;
    match &ha {
        Some(ha) => {
            tracing::info!(url = %ha.internal_url, "Home Assistant, as this server reaches it");
            match (&ha.url, ha.http_port) {
                (Some(url), _) => tracing::info!(%url, "Home Assistant, as phones reach it"),
                (None, Some(port)) => {
                    tracing::info!(
                        port,
                        "phones at home are sent to this port of the server's host"
                    )
                }
                (None, None) => tracing::warn!("set ha_url: phones cannot log in"),
            }
        }
        None => tracing::warn!("set ha_url: nobody can log in"),
    }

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

/// Whether Home Assistant uses SSL, and its port. `None` outside HA, or if it does not say.
async fn core_info() -> Option<(bool, u16)> {
    let token = env::var("SUPERVISOR_TOKEN").ok()?;
    let request = async {
        let response = reqwest::Client::new()
            .get("http://supervisor/core/info")
            .bearer_auth(token)
            .timeout(Duration::from_secs(10))
            .send()
            .await?;
        response
            .error_for_status()?
            .json::<serde_json::Value>()
            .await
    };
    let info = request
        .await
        .inspect_err(|e| tracing::warn!(error = ?e, "could not ask where Home Assistant listens"))
        .ok()?;
    let data = &info["data"];
    Some((
        data["ssl"].as_bool()?,
        data["port"].as_u64()?.try_into().ok()?,
    ))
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
