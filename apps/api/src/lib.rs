pub mod auth;
pub mod sync;

use std::sync::Arc;

use axum::{
    Extension, Json, Router,
    extract::State,
    http::StatusCode,
    middleware::from_fn_with_state,
    routing::{delete, get, post},
};
use sqlx::{
    SqlitePool,
    sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions},
};

/// Opens (or creates) the database and migrates it.
pub async fn open(options: SqliteConnectOptions) -> Result<SqlitePool, sqlx::Error> {
    // One connection: a household writes rarely, and it makes every sync strictly serial.
    // It never expires, so an in-memory database (tests) survives.
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .idle_timeout(None)
        .max_lifetime(None)
        .connect_with(
            options
                .create_if_missing(true)
                .journal_mode(SqliteJournalMode::Wal),
        )
        .await?;
    sqlx::migrate!().run(&pool).await?;
    Ok(pool)
}

#[derive(Clone)]
pub struct AppState {
    pool: SqlitePool,
    /// `None` until configured: nobody can log in, but logged-in phones keep working.
    ha: Option<Arc<auth::HomeAssistant>>,
    pending: auth::Pending,
}

impl AppState {
    pub fn new(pool: SqlitePool, ha: Option<auth::HomeAssistant>) -> Self {
        Self {
            pool,
            ha: ha.map(Arc::new),
            pending: auth::Pending::default(),
        }
    }
}

pub fn router(state: AppState) -> Router {
    let private = Router::new()
        .route("/sync", post(sync_route))
        .route("/devices", get(auth::devices))
        .route("/devices/{id}", delete(auth::revoke))
        .route_layer(from_fn_with_state(state.clone(), auth::require_device));

    Router::new()
        .route("/health", get(|| async { StatusCode::OK }))
        .route("/auth/login", get(auth::login))
        .route("/auth/callback", get(auth::callback))
        .route("/auth/token", post(auth::token))
        .merge(private)
        .with_state(state)
}

async fn sync_route(
    State(state): State<AppState>,
    Extension(session): Extension<auth::Session>,
    Json(request): Json<sync::Request>,
) -> Result<Json<sync::Response>, StatusCode> {
    sync::sync(&state.pool, &session.device_id, request)
        .await
        .map(Json)
        .map_err(|e| {
            tracing::error!(error = %e, "sync failed");
            StatusCode::INTERNAL_SERVER_ERROR
        })
}
