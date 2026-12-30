//! "Log in with Home Assistant". The server runs HA's OAuth flow to learn who the user is, then
//! issues its own token per phone, so phones stay logged in while HA is down.
//!
//! 1. The app opens `/auth/login?challenge=<hex SHA-256 of a random verifier>` in a browser.
//! 2. HA sends the browser back to `/auth/callback`, which redirects to `atable://auth?code=…`.
//! 3. The app posts that code and the verifier to `/auth/token` and gets its token.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use axum::{
    Extension, Json,
    extract::{Path, Query, Request, State},
    http::{HeaderMap, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Redirect, Response},
};
use futures_util::{SinkExt, StreamExt};
use reqwest::Url;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::Row;
use tokio_tungstenite::tungstenite::Message;
use utoipa::ToSchema;

use crate::AppState;

/// Where the app receives the login code.
const APP_REDIRECT: &str = "atable://auth";
const PENDING_TTL: Duration = Duration::from_secs(10 * 60);
const PENDING_MAX: usize = 100;
const HA_TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Debug, Clone)]
pub struct HomeAssistant {
    /// As the phone's browser reaches it. `None`: `http_port` on the host the phone used for this
    /// server, which is right when both run on the same machine.
    pub url: Option<Url>,
    /// Where HA answers plain HTTP. `None` if it uses SSL, whose certificate would not match.
    pub http_port: Option<u16>,
    /// As the server reaches it.
    pub internal_url: Url,
}

impl HomeAssistant {
    /// From the two optional settings, and what HA says about itself: whether it uses SSL, and its
    /// port. `core` is `None` outside HA. `None` is returned when there is no way to reach HA.
    pub fn from_settings(
        url: Option<&str>,
        internal_url: Option<&str>,
        core: Option<(bool, u16)>,
    ) -> Result<Option<Self>, <Url as std::str::FromStr>::Err> {
        // With SSL, the certificate does not cover the local name: `url` has to do.
        let http_port = core.and_then(|(ssl, port)| (!ssl).then_some(port));
        let local = http_port.map(|port| format!("http://homeassistant:{port}"));
        let Some(internal) = internal_url.or(local.as_deref()).or(url) else {
            return Ok(None);
        };
        Ok(Some(Self {
            url: url.map(str::parse).transpose()?,
            internal_url: internal.parse()?,
            http_port,
        }))
    }
}

/// Logins in progress. In memory: a restart only means starting the login again.
#[derive(Default, Clone)]
pub struct Pending(Arc<Mutex<HashMap<String, (Instant, Step)>>>);

enum Step {
    /// The browser is at HA.
    AtHa {
        challenge: String,
        client_id: String,
    },
    /// HA confirmed the user; the app has not collected its token yet.
    Confirmed { challenge: String, user: User },
}

impl Pending {
    fn put(&self, step: Step) -> String {
        let key = random();
        let mut map = self.0.lock().expect("pending logins");
        map.retain(|_, (at, _)| at.elapsed() < PENDING_TTL);
        if map.len() >= PENDING_MAX {
            let oldest = map.iter().min_by_key(|(_, (at, _))| *at);
            if let Some(oldest) = oldest.map(|(k, _)| k.clone()) {
                map.remove(&oldest);
            }
        }
        map.insert(key.clone(), (Instant::now(), step));
        key
    }

    /// Each key works once.
    fn take(&self, key: &str) -> Option<Step> {
        let (at, step) = self.0.lock().expect("pending logins").remove(key)?;
        (at.elapsed() < PENDING_TTL).then_some(step)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct User {
    /// The HA user ID.
    pub id: String,
    pub name: String,
    pub is_admin: bool,
}

/// The phone making the request, and its user.
#[derive(Debug, Clone)]
pub struct Session {
    pub device_id: String,
    pub user_id: String,
    pub is_admin: bool,
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn random() -> String {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).expect("system random generator");
    hex(&bytes)
}

fn hash(secret: &str) -> String {
    hex(&Sha256::digest(secret.as_bytes()))
}

type Error = (StatusCode, &'static str);

fn internal(e: impl std::fmt::Display) -> Error {
    tracing::error!(error = %e, "login");
    (StatusCode::INTERNAL_SERVER_ERROR, "Server error")
}

fn home_assistant(s: &AppState) -> Result<&HomeAssistant, Error> {
    s.ha.as_deref().ok_or_else(|| {
        tracing::warn!("login refused: ha_url is not set");
        (
            StatusCode::SERVICE_UNAVAILABLE,
            "Set ha_url in the server settings",
        )
    })
}

/// This server as the phone reaches it: the home and external addresses both work, because the
/// OAuth client is whichever one started the login.
fn base_url(headers: &HeaderMap) -> Option<Url> {
    let get = |name| headers.get(name).and_then(|v| v.to_str().ok());
    let scheme = match get("x-forwarded-proto") {
        Some("https") => "https",
        _ => "http",
    };
    let host = get("host")?;
    let url = Url::parse(&format!("{scheme}://{host}/")).ok()?;
    (url.path() == "/" && url.username().is_empty()).then_some(url)
}

#[derive(Deserialize)]
pub struct LoginQuery {
    challenge: String,
}

pub async fn login(
    State(s): State<AppState>,
    Query(q): Query<LoginQuery>,
    headers: HeaderMap,
) -> Result<Redirect, Error> {
    let ha = home_assistant(&s)?;
    let bad = (StatusCode::BAD_REQUEST, "Invalid login request");
    if q.challenge.len() != 64 || !q.challenge.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(bad);
    }
    let client_id = base_url(&headers).ok_or(bad)?;
    let redirect = client_id.join("auth/callback").map_err(internal)?;
    let state = s.pending.put(Step::AtHa {
        challenge: q.challenge.to_lowercase(),
        client_id: client_id.to_string(),
    });
    let ha_url = match &ha.url {
        Some(url) => url.clone(),
        // Only at home: from outside, this would send the password to a guess, unencrypted.
        None => ha
            .http_port
            .filter(|_| client_id.scheme() == "http")
            .and_then(|port| {
                let mut url = client_id.clone();
                url.set_port(Some(port)).ok()?;
                Some(url)
            })
            .ok_or_else(|| {
                tracing::warn!(server = %client_id, "login refused: ha_url is not set");
                (
                    StatusCode::SERVICE_UNAVAILABLE,
                    "Set ha_url in the server settings to log in from this address",
                )
            })?,
    };
    let mut url = ha_url.join("auth/authorize").map_err(internal)?;
    url.query_pairs_mut()
        .append_pair("client_id", client_id.as_str())
        .append_pair("redirect_uri", redirect.as_str())
        .append_pair("state", &state);
    tracing::info!(server = %client_id, home_assistant = %ha_url, "login started");
    Ok(Redirect::to(url.as_str()))
}

#[derive(Deserialize)]
pub struct CallbackQuery {
    state: String,
    code: String,
}

pub async fn callback(
    State(s): State<AppState>,
    Query(q): Query<CallbackQuery>,
) -> Result<Redirect, Error> {
    let ha = home_assistant(&s)?;
    let Some(Step::AtHa {
        challenge,
        client_id,
    }) = s.pending.take(&q.state)
    else {
        tracing::warn!("Home Assistant came back to a login that is unknown or too old");
        return Err((StatusCode::BAD_REQUEST, "Login expired, start again"));
    };
    let user = tokio::time::timeout(HA_TIMEOUT, identify(ha, &client_id, &q.code))
        .await
        .map_err(|_| "timed out".to_owned())
        .and_then(|r| r)
        .map_err(|e| {
            tracing::warn!(error = %e, "Home Assistant login failed");
            (StatusCode::BAD_GATEWAY, "Home Assistant login failed")
        })?;
    let code = s.pending.put(Step::Confirmed { challenge, user });
    Ok(Redirect::to(&format!("{APP_REDIRECT}?code={code}")))
}

/// Trades HA's code for the user's identity, then gives HA's token back: nothing else is needed.
async fn identify(ha: &HomeAssistant, client_id: &str, code: &str) -> Result<User, String> {
    #[derive(Deserialize)]
    struct Tokens {
        access_token: String,
        refresh_token: String,
    }
    // `Debug` keeps the cause (DNS, refused, TLS), which `Display` leaves out.
    let text = |e: &dyn std::fmt::Debug| format!("{e:?}");
    let url = |path| ha.internal_url.join(path).map_err(|e| text(&e));
    let http = reqwest::Client::new();
    let tokens: Tokens = http
        .post(url("auth/token")?)
        .form(&[
            ("grant_type", "authorization_code"),
            ("code", code),
            ("client_id", client_id),
        ])
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|e| text(&e))?
        .json()
        .await
        .map_err(|e| text(&e))?;

    let user = current_user(url("api/websocket")?, &tokens.access_token).await;

    let revoked = http
        .post(url("auth/revoke")?)
        .form(&[("token", &tokens.refresh_token)])
        .send()
        .await
        .and_then(reqwest::Response::error_for_status);
    if let Err(e) = revoked {
        tracing::warn!(error = %e, "could not give the Home Assistant token back");
    }
    user
}

/// HA only says who a token belongs to over its WebSocket API.
async fn current_user(mut url: Url, access_token: &str) -> Result<User, String> {
    let scheme = if url.scheme() == "https" { "wss" } else { "ws" };
    url.set_scheme(scheme).map_err(|()| "bad HA address")?;
    let (mut socket, _) = tokio_tungstenite::connect_async(url.as_str())
        .await
        .map_err(|e| e.to_string())?;
    while let Some(message) = socket.next().await {
        let Message::Text(text) = message.map_err(|e| e.to_string())? else {
            continue;
        };
        let message: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
        let reply = match message["type"].as_str() {
            Some("auth_required") => json!({"type": "auth", "access_token": access_token}),
            Some("auth_ok") => json!({"id": 1, "type": "auth/current_user"}),
            Some("result") if message["success"] == true => {
                return serde_json::from_value(message["result"].clone())
                    .map_err(|e| e.to_string());
            }
            _ => return Err(format!("unexpected message: {message}")),
        };
        socket
            .send(Message::text(reply.to_string()))
            .await
            .map_err(|e| e.to_string())?;
    }
    Err("connection closed".into())
}

#[derive(Deserialize, ToSchema)]
pub struct TokenRequest {
    code: String,
    verifier: String,
    /// Shown in the list of phones, to recognise a lost one.
    device_name: String,
}

#[derive(Serialize, ToSchema)]
pub struct Token {
    token: String,
    device_id: String,
    user: User,
}

#[utoipa::path(post, path = "/auth/token", request_body = TokenRequest,
    responses((status = 200, body = Token), (status = 401)))]
pub async fn token(
    State(s): State<AppState>,
    Json(request): Json<TokenRequest>,
) -> Result<Json<Token>, Error> {
    let refused = (StatusCode::UNAUTHORIZED, "Login expired, start again");
    let Some(Step::Confirmed { challenge, user }) = s.pending.take(&request.code) else {
        return Err(refused);
    };
    if hash(&request.verifier) != challenge {
        tracing::warn!("login code presented with the wrong verifier");
        return Err(refused);
    }
    let token = random();
    let device_id = random();
    let mut tx = s.pool.begin().await.map_err(internal)?;
    sqlx::query(
        "INSERT INTO users (id, name, is_admin) VALUES (?, ?, ?)
         ON CONFLICT (id) DO UPDATE SET name = excluded.name, is_admin = excluded.is_admin",
    )
    .bind(&user.id)
    .bind(&user.name)
    .bind(user.is_admin)
    .execute(&mut *tx)
    .await
    .map_err(internal)?;
    sqlx::query("INSERT INTO devices (id, user_id, name, token_hash) VALUES (?, ?, ?, ?)")
        .bind(&device_id)
        .bind(&user.id)
        .bind(&request.device_name)
        .bind(hash(&token))
        .execute(&mut *tx)
        .await
        .map_err(internal)?;
    tx.commit().await.map_err(internal)?;
    tracing::info!(
        user = %user.name,
        user_id = %user.id,
        phone = %request.device_name,
        device = %device_id,
        "phone signed in"
    );
    Ok(Json(Token {
        token,
        device_id,
        user,
    }))
}

/// Guard: a valid, unrevoked phone token.
pub async fn require_device(
    State(s): State<AppState>,
    mut request: Request,
    next: Next,
) -> Response {
    match authenticate(&s, request.headers()).await {
        Ok(session) => {
            request.extensions_mut().insert(session);
            next.run(request).await
        }
        Err(e) => e.into_response(),
    }
}

async fn authenticate(s: &AppState, headers: &HeaderMap) -> Result<Session, Error> {
    let unauthorized = (StatusCode::UNAUTHORIZED, "Login required");
    let token = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .ok_or(unauthorized)?;
    let row = sqlx::query(
        "SELECT devices.id, user_id, is_admin FROM devices JOIN users ON users.id = user_id
         WHERE token_hash = ? AND NOT revoked",
    )
    .bind(hash(token))
    .fetch_optional(&s.pool)
    .await
    .map_err(internal)?
    .ok_or(unauthorized)?;
    Ok(Session {
        device_id: row.get("id"),
        user_id: row.get("user_id"),
        is_admin: row.get("is_admin"),
    })
}

#[derive(Serialize, ToSchema)]
pub struct Device {
    id: String,
    name: String,
    user_name: String,
    /// The phone asking.
    current: bool,
}

/// Admins see every phone, others their own.
#[utoipa::path(get, path = "/devices", responses((status = 200, body = Vec<Device>), (status = 401)))]
pub async fn devices(
    State(s): State<AppState>,
    Extension(session): Extension<Session>,
) -> Result<Json<Vec<Device>>, Error> {
    let rows = sqlx::query(
        "SELECT devices.id, devices.name, users.name AS user_name
         FROM devices JOIN users ON users.id = user_id
         WHERE NOT revoked AND (? OR user_id = ?) ORDER BY devices.rowid",
    )
    .bind(session.is_admin)
    .bind(&session.user_id)
    .fetch_all(&s.pool)
    .await
    .map_err(internal)?;
    let devices = rows.iter().map(|r| {
        let id: String = r.get("id");
        Device {
            current: id == session.device_id,
            id,
            name: r.get("name"),
            user_name: r.get("user_name"),
        }
    });
    Ok(Json(devices.collect()))
}

/// Signs a phone out: your own, or any as an HA admin.
#[utoipa::path(delete, path = "/devices/{id}", params(("id" = String, Path)),
    responses((status = 204), (status = 401), (status = 404)))]
pub async fn revoke(
    State(s): State<AppState>,
    Extension(session): Extension<Session>,
    Path(id): Path<String>,
) -> Result<StatusCode, Error> {
    let revoked = sqlx::query("UPDATE devices SET revoked = 1 WHERE id = ? AND (? OR user_id = ?)")
        .bind(&id)
        .bind(session.is_admin)
        .bind(&session.user_id)
        .execute(&s.pool)
        .await
        .map_err(internal)?
        .rows_affected();
    if revoked > 0 {
        tracing::info!(device = %id, by = %session.user_id, "phone signed out");
    }
    Ok(if revoked == 0 {
        StatusCode::NOT_FOUND
    } else {
        StatusCode::NO_CONTENT
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A missing or ambiguous TLS backend panics at the first `wss` connection, not at build.
    #[tokio::test]
    async fn tls_to_home_assistant_is_wired() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move { drop(listener.accept().await) });
        let url = format!("https://127.0.0.1:{port}/api/websocket");
        assert!(current_user(url.parse().unwrap(), "t").await.is_err());
    }
}
