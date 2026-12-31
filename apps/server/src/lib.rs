pub mod auth;
pub mod catalog;
pub mod sync;

use std::{convert::Infallible, sync::Arc};

use axum::{
    Extension, Json, Router,
    extract::{FromRequestParts, Request, State},
    http::{StatusCode, request::Parts},
    middleware::{Next, from_fn, from_fn_with_state},
    response::{
        Response,
        sse::{Event, KeepAlive, Sse},
    },
    routing::{delete, get, post},
};
use futures_util::{Stream, stream};
use sqlx::{
    SqlitePool,
    sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions},
};
use tokio::sync::watch;
use utoipa::OpenApi;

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
    /// Counts the syncs that may have changed something. `None` once the server is stopping.
    changes: watch::Sender<Option<u64>>,
}

impl AppState {
    pub fn new(pool: SqlitePool, ha: Option<auth::HomeAssistant>) -> Self {
        Self {
            pool,
            ha: ha.map(Arc::new),
            pending: auth::Pending::default(),
            changes: watch::Sender::new(Some(0)),
        }
    }

    /// Tells listening phones to sync.
    fn changed(&self) {
        self.changes
            .send_if_modified(|count| count.as_mut().map(|c| *c += 1).is_some());
    }

    /// Ends the event streams, which would otherwise keep the server from stopping.
    pub fn close_events(&self) {
        self.changes.send_replace(None);
    }
}

/// Oldest app version still served, sent by the app as `x-atable-protocol`. Raise it only when
/// queued changes from older apps can no longer be applied.
const MIN_PROTOCOL: u32 = 1;

/// Refuses an app that is too old. It runs before the body is read, which such an app may have
/// written in a form this server no longer understands.
struct Supported;

impl<S: Send + Sync> FromRequestParts<S> for Supported {
    type Rejection = StatusCode;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, StatusCode> {
        // Absent means the first version, which did not have to say.
        let protocol = parts
            .headers
            .get("x-atable-protocol")
            .and_then(|v| v.to_str().ok())
            .map_or(Some(1), |v| v.parse::<u32>().ok());
        match protocol {
            Some(p) if p >= MIN_PROTOCOL => Ok(Self),
            _ => Err(StatusCode::UPGRADE_REQUIRED),
        }
    }
}

#[derive(OpenApi)]
#[openapi(paths(
    sync_route,
    catalog_route,
    events,
    auth::token,
    auth::devices,
    auth::revoke
))]
pub struct ApiDoc;

/// One line per request at `debug`. Without the query, which carries login codes.
async fn log_request(request: Request, next: Next) -> Response {
    let method = request.method().clone();
    let path = request.uri().path().to_owned();
    let response = next.run(request).await;
    let status = response.status().as_u16();
    tracing::debug!(%method, path, status, "request");
    response
}

pub fn router(state: AppState) -> Router {
    let private = Router::new()
        .route("/sync", post(sync_route))
        .route("/catalog", post(catalog_route))
        .route("/events", get(events))
        .route("/devices", get(auth::devices))
        .route("/devices/{id}", delete(auth::revoke))
        .route_layer(from_fn_with_state(state.clone(), auth::require_device));

    Router::new()
        .route("/health", get(|| async { StatusCode::OK }))
        .route("/auth/login", get(auth::login))
        .route("/auth/callback", get(auth::callback))
        .route("/auth/token", post(auth::token))
        .merge(private)
        .layer(from_fn(log_request))
        .with_state(state)
}

#[utoipa::path(post, path = "/sync", request_body = sync::Request,
    params(("x-atable-protocol" = Option<u32>, Header)),
    responses((status = 200, body = sync::Response), (status = 401),
        (status = 426, description = "The app is too old and must be updated")))]
async fn sync_route(
    State(state): State<AppState>,
    Extension(session): Extension<auth::Session>,
    _: Supported,
    Json(request): Json<sync::Request>,
) -> Result<Json<sync::Response>, StatusCode> {
    let sends_changes = !request.ops.is_empty();
    tracing::debug!(changes = request.ops.len(), "sync");
    let result = sync::sync(&state.pool, &session.device_id, request).await;
    // Even after a failure: the changes before the failing one are applied.
    if sends_changes {
        state.changed();
    }
    result.map(Json).map_err(|e| {
        tracing::error!(error = %e, "sync failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })
}

/// One change to the stores, categories or products. The phone then syncs to receive it.
#[utoipa::path(post, path = "/catalog", request_body = catalog::CatalogChange,
    responses((status = 204), (status = 401), (status = 404),
        (status = 409, description = "Another product already has that name"), (status = 422)))]
async fn catalog_route(
    State(state): State<AppState>,
    Extension(session): Extension<auth::Session>,
    Json(change): Json<catalog::CatalogChange>,
) -> StatusCode {
    use catalog::CatalogError;
    match catalog::change(&state.pool, &session.device_id, change).await {
        Ok(()) => {
            state.changed();
            StatusCode::NO_CONTENT
        }
        Err(CatalogError::Unknown) => StatusCode::NOT_FOUND,
        Err(CatalogError::NameTaken) => StatusCode::CONFLICT,
        Err(CatalogError::Invalid) => StatusCode::UNPROCESSABLE_ENTITY,
        Err(CatalogError::Database(e)) => {
            tracing::error!(error = %e, "catalog change failed");
            StatusCode::INTERNAL_SERVER_ERROR
        }
    }
}

/// Server-sent events telling an open app to sync: one on connecting, for what it missed, then
/// one after each sync that brought changes. They carry no data about the list.
#[utoipa::path(get, path = "/events",
    responses((status = 200, content_type = "text/event-stream", body = String), (status = 401)))]
async fn events(
    State(state): State<AppState>,
) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    let mut changes = state.changes.subscribe();
    changes.mark_changed();
    let events = stream::unfold(changes, |mut changes| async move {
        changes.changed().await.ok()?;
        let count = (*changes.borrow_and_update())?;
        Some((Ok(Event::default().data(count.to_string())), changes))
    });
    Sse::new(events).keep_alive(KeepAlive::default())
}
