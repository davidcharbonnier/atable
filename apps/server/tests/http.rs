//! Login and the JSON the app will send, against a stand-in for Home Assistant.

use std::{collections::HashMap, str::FromStr};

use axum::{
    Form, Json, Router,
    body::{Body, to_bytes},
    extract::ws::{Message, WebSocket, WebSocketUpgrade},
    http::{Method, Request, StatusCode, header},
    response::Response,
    routing::{any, post},
};
use reqwest::Url;
use serde_json::{Value, json};
use server::{AppState, auth::HomeAssistant};
use sha2::{Digest, Sha256};
use sqlx::sqlite::SqliteConnectOptions;
use tokio::net::TcpListener;
use tower::ServiceExt;

/// HA's side of the login. The code names the user who "typed their password".
async fn fake_ha() -> Url {
    async fn token(Form(form): Form<HashMap<String, String>>) -> Result<Json<Value>, StatusCode> {
        let ok =
            form["grant_type"] == "authorization_code" && form["client_id"] == "http://atable/";
        if !ok || !["alex", "sam"].contains(&form["code"].as_str()) {
            return Err(StatusCode::BAD_REQUEST);
        }
        Ok(Json(
            json!({"access_token": form["code"], "refresh_token": "r"}),
        ))
    }
    async fn websocket(upgrade: WebSocketUpgrade) -> Response {
        upgrade.on_upgrade(talk)
    }
    async fn talk(mut socket: WebSocket) {
        async fn send(socket: &mut WebSocket, value: Value) {
            socket.send(Message::text(value.to_string())).await.unwrap();
        }
        async fn read(socket: &mut WebSocket) -> Value {
            let message = socket.recv().await.unwrap().unwrap();
            serde_json::from_str(message.to_text().unwrap()).unwrap()
        }
        send(&mut socket, json!({"type": "auth_required"})).await;
        let user = read(&mut socket).await["access_token"].clone();
        send(&mut socket, json!({"type": "auth_ok"})).await;
        assert_eq!(read(&mut socket).await["type"], "auth/current_user");
        let result = json!({"id": user, "name": user, "is_admin": user == "alex"});
        let reply = json!({"id": 1, "type": "result", "success": true, "result": result});
        send(&mut socket, reply).await;
    }

    let app = Router::new()
        .route("/auth/token", post(token))
        .route("/auth/revoke", post(|| async {}))
        .route("/api/websocket", any(websocket));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    url.parse().unwrap()
}

async fn app(ha: Option<Url>) -> Router {
    let db = server::open(SqliteConnectOptions::from_str("sqlite::memory:").unwrap())
        .await
        .unwrap();
    let ha = ha.map(|url| HomeAssistant {
        url: Some("https://ha.example/".parse().unwrap()),
        http_port: Some(8123),
        internal_url: url,
    });
    server::router(AppState::new(db, ha))
}

struct Reply {
    status: StatusCode,
    location: Option<Url>,
    body: Value,
}

async fn call(
    app: &Router,
    method: Method,
    uri: &str,
    token: Option<&str>,
    body: Option<Value>,
) -> Reply {
    let mut request = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::HOST, "atable")
        .header(header::CONTENT_TYPE, "application/json");
    if let Some(token) = token {
        request = request.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
    let body = body.map_or_else(Body::empty, |b| Body::from(b.to_string()));
    let response = app
        .clone()
        .oneshot(request.body(body).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let location = response
        .headers()
        .get(header::LOCATION)
        .map(|l| l.to_str().unwrap().parse().unwrap());
    let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    Reply {
        status,
        location,
        body: serde_json::from_slice(&bytes).unwrap_or_default(),
    }
}

fn param(url: &Url, name: &str) -> String {
    let found = url.query_pairs().find(|(k, _)| k == name);
    found.unwrap().1.into_owned()
}

fn challenge(verifier: &str) -> String {
    Sha256::digest(verifier.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Goes through the browser steps and returns the code the app receives.
async fn browser_login(app: &Router, ha_code: &str) -> String {
    let uri = format!("/auth/login?challenge={}", challenge("secret"));
    let to_ha = call(app, Method::GET, &uri, None, None)
        .await
        .location
        .unwrap();
    assert_eq!(to_ha.host_str(), Some("ha.example"));
    assert_eq!(param(&to_ha, "redirect_uri"), "http://atable/auth/callback");
    let uri = format!(
        "/auth/callback?code={ha_code}&state={}",
        param(&to_ha, "state")
    );
    let to_app = call(app, Method::GET, &uri, None, None)
        .await
        .location
        .unwrap();
    assert_eq!(to_app.scheme(), "atable");
    param(&to_app, "code")
}

async fn collect(app: &Router, code: &str, verifier: &str) -> Reply {
    let body = json!({"code": code, "verifier": verifier, "device_name": "Pixel"});
    call(app, Method::POST, "/auth/token", None, Some(body)).await
}

/// Returns (token, device ID).
async fn login(app: &Router, user: &str) -> (String, String) {
    let code = browser_login(app, user).await;
    let body = collect(app, &code, "secret").await.body;
    let text = |key: &str| body[key].as_str().unwrap().to_owned();
    (text("token"), text("device_id"))
}

#[tokio::test]
async fn a_logged_in_phone_syncs() {
    let app = app(Some(fake_ha().await)).await;
    let (token, _) = login(&app, "alex").await;
    let body = json!({"since": 0, "ops": [
        {"id": "1", "base_rev": 0, "type": "add", "item_id": "m", "name": "Milk", "quantity": null},
        {"id": "2", "base_rev": 0, "type": "set", "item_id": "m",
         "field": "quantity", "value": {"amount": 2.0, "unit": "L"}},
        {"id": "3", "base_rev": 0, "type": "set", "item_id": "m", "field": "checked", "value": true},
    ]});
    let reply = call(&app, Method::POST, "/sync", Some(&token), Some(body)).await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(
        reply.body["items"],
        json!([{"id": "m", "name": "Milk", "quantity": {"amount": 2.0, "unit": "L"},
                "checked": true, "deleted": false, "category": null, "in_basket": false,
                "place": {"store": null, "except": null, "once": false}}])
    );
    // What a phone updating from an older app asks for.
    let body = json!({"since": reply.body["revision"], "cursor": reply.body["cursor"],
                      "resync": true});
    let again = call(&app, Method::POST, "/sync", Some(&token), Some(body)).await;
    assert_eq!(again.body["full"], false);
    assert_eq!(again.body["items"], reply.body["items"]);
    assert_eq!(again.body["categories"].as_array().unwrap().len(), 12);
}

#[tokio::test]
async fn the_catalog_is_edited_with_a_token_and_reaches_phones() {
    let app = app(Some(fake_ha().await)).await;
    let change = json!({"type": "store", "id": "lufa", "name": " Lufa ", "archived": false});
    let refused = call(&app, Method::POST, "/catalog", None, Some(change.clone())).await;
    assert_eq!(refused.status, StatusCode::UNAUTHORIZED);
    let (token, _) = login(&app, "alex").await;
    let send = async |body: Value| {
        call(&app, Method::POST, "/catalog", Some(&token), Some(body))
            .await
            .status
    };
    assert_eq!(send(change).await, StatusCode::NO_CONTENT);
    let week = json!({"type": "store_schedule", "id": "lufa", "once": null,
                      "schedule": {"deadline": 7, "delivery": 0}});
    assert_eq!(send(week).await, StatusCode::UNPROCESSABLE_ENTITY);
    let missing = json!({"type": "store_order", "id": "nope", "category_order": []});
    assert_eq!(send(missing).await, StatusCode::NOT_FOUND);
    let reply = call(
        &app,
        Method::POST,
        "/sync",
        Some(&token),
        Some(json!({"since": 0})),
    )
    .await;
    assert_eq!(reply.body["stores"][0]["name"], "Lufa");
}

#[tokio::test]
async fn nothing_private_without_a_token() {
    let app = app(None).await;
    let body = json!({"since": 0});
    for token in [None, Some("made-up")] {
        let events = call(&app, Method::GET, "/events", token, None).await;
        assert_eq!(events.status, StatusCode::UNAUTHORIZED);
        let reply = call(&app, Method::POST, "/sync", token, Some(body.clone())).await;
        assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
    }
    let uri = format!("/auth/login?challenge={}", challenge("secret"));
    let reply = call(&app, Method::GET, &uri, None, None).await;
    assert_eq!(reply.status, StatusCode::SERVICE_UNAVAILABLE);
}

#[tokio::test]
async fn without_an_address_phones_are_sent_to_home_assistants_port_on_the_same_host() {
    let db = server::open(SqliteConnectOptions::from_str("sqlite::memory:").unwrap())
        .await
        .unwrap();
    let ha = HomeAssistant {
        url: None,
        http_port: Some(8124),
        internal_url: "http://homeassistant:8123/".parse().unwrap(),
    };
    let app = server::router(AppState::new(db, Some(ha)));
    let uri = format!("/auth/login?challenge={}", challenge("secret"));
    let to_ha = call(&app, Method::GET, &uri, None, None)
        .await
        .location
        .unwrap();
    assert_eq!(to_ha.origin().ascii_serialization(), "http://atable:8124");

    // Not from outside, where Home Assistant may be anywhere.
    let request = Request::get(&uri)
        .header(header::HOST, "atable.example:8443")
        .header("x-forwarded-proto", "https")
        .body(Body::empty())
        .unwrap();
    let response = app.oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
}

#[test]
fn saved_addresses_win_over_what_home_assistant_says() {
    let pick = |url, internal, core| {
        HomeAssistant::from_settings(url, internal, core)
            .unwrap()
            .map(|ha| (ha.internal_url.to_string(), ha.http_port))
    };
    let public = Some("https://ha.example");
    let found = |internal: &str, port| Some((internal.to_owned(), port));
    assert_eq!(
        pick(None, None, Some((false, 80))),
        found("http://homeassistant/", Some(80))
    );
    assert_eq!(
        pick(public, None, Some((false, 8123))),
        found("http://homeassistant:8123/", Some(8123))
    );
    assert_eq!(
        pick(public, Some("http://10.0.0.2"), Some((false, 80))),
        found("http://10.0.0.2/", Some(80))
    );
    assert_eq!(
        pick(public, None, Some((true, 8123))),
        found("https://ha.example/", None)
    );
    assert_eq!(pick(None, None, Some((true, 8123))), None);
    assert_eq!(pick(None, None, None), None);
    // No answer from Home Assistant: no port is guessed.
    assert_eq!(pick(public, None, None), found("https://ha.example/", None));
}

#[tokio::test]
async fn a_login_code_needs_its_verifier_and_works_once() {
    let app = app(Some(fake_ha().await)).await;
    let code = browser_login(&app, "alex").await;
    assert_eq!(
        collect(&app, &code, "guess").await.status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        collect(&app, &code, "secret").await.status,
        StatusCode::UNAUTHORIZED,
        "a failed attempt burns the code"
    );
    let code = browser_login(&app, "alex").await;
    assert_eq!(collect(&app, &code, "secret").await.status, StatusCode::OK);
    assert_eq!(
        collect(&app, &code, "secret").await.status,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn a_refusal_by_home_assistant_gives_no_code() {
    let app = app(Some(fake_ha().await)).await;
    let uri = format!("/auth/login?challenge={}", challenge("secret"));
    let to_ha = call(&app, Method::GET, &uri, None, None)
        .await
        .location
        .unwrap();
    let uri = format!(
        "/auth/callback?code=nobody&state={}",
        param(&to_ha, "state")
    );
    let reply = call(&app, Method::GET, &uri, None, None).await;
    assert_eq!(reply.status, StatusCode::BAD_GATEWAY);
    assert!(reply.location.is_none());
}

#[tokio::test]
async fn an_admin_can_sign_out_any_phone_and_others_only_their_own() {
    let app = app(Some(fake_ha().await)).await;
    let (admin, admin_phone) = login(&app, "alex").await;
    let (sam, sam_phone) = login(&app, "sam").await;

    let seen = |reply: Reply| reply.body.as_array().unwrap().len();
    assert_eq!(
        seen(call(&app, Method::GET, "/devices", Some(&admin), None).await),
        2
    );
    assert_eq!(
        seen(call(&app, Method::GET, "/devices", Some(&sam), None).await),
        1
    );

    let other = format!("/devices/{admin_phone}");
    let reply = call(&app, Method::DELETE, &other, Some(&sam), None).await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND);

    let lost = format!("/devices/{sam_phone}");
    let reply = call(&app, Method::DELETE, &lost, Some(&admin), None).await;
    assert_eq!(reply.status, StatusCode::NO_CONTENT);
    let reply = call(&app, Method::GET, "/devices", Some(&sam), None).await;
    assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn an_app_too_old_to_be_served_is_told_to_update() {
    let app = app(Some(fake_ha().await)).await;
    let (token, _) = login(&app, "alex").await;
    for (protocol, expected) in [("0", 426), ("nonsense", 426), ("1", 200), ("9", 200)] {
        let request = Request::post("/sync")
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .header(header::CONTENT_TYPE, "application/json")
            .header("x-atable-protocol", protocol)
            .body(Body::from(json!({"since": 0}).to_string()))
            .unwrap();
        let response = app.clone().oneshot(request).await.unwrap();
        assert_eq!(response.status().as_u16(), expected, "{protocol}");
    }
    // Even when this server cannot read what the old app sends.
    let request = Request::post("/sync")
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header(header::CONTENT_TYPE, "application/json")
        .header("x-atable-protocol", "0")
        .body(Body::from("an old format"))
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::UPGRADE_REQUIRED);
}
