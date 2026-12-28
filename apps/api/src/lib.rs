pub mod sync;

use axum::{
    Json, Router,
    extract::State,
    http::StatusCode,
    routing::{get, post},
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

pub fn router(pool: SqlitePool) -> Router {
    Router::new()
        .route("/health", get(|| async { StatusCode::OK }))
        .route("/sync", post(sync_route))
        .with_state(pool)
}

async fn sync_route(
    State(pool): State<SqlitePool>,
    Json(request): Json<sync::Request>,
) -> Result<Json<sync::Response>, StatusCode> {
    sync::sync(&pool, request).await.map(Json).map_err(|e| {
        tracing::error!(error = %e, "sync failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })
}
