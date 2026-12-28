//! The JSON the app will send.

use std::str::FromStr;

use axum::{
    body::{Body, to_bytes},
    http::{Request, header::CONTENT_TYPE},
};
use serde_json::{Value, json};
use sqlx::sqlite::SqliteConnectOptions;
use tower::ServiceExt;

#[tokio::test]
async fn sync_over_http() {
    let db = api::open(SqliteConnectOptions::from_str("sqlite::memory:").unwrap())
        .await
        .unwrap();
    let body = json!({"device_id": "a", "since": 0, "ops": [
        {"id": "1", "base_rev": 0, "type": "add", "item_id": "m", "name": "Milk", "quantity": null},
        {"id": "2", "base_rev": 0, "type": "set", "item_id": "m",
         "field": "quantity", "value": {"amount": 2.0, "unit": "L"}},
        {"id": "3", "base_rev": 0, "type": "set", "item_id": "m", "field": "checked", "value": true},
    ]});
    let request = Request::post("/sync")
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();
    let response = api::router(db).oneshot(request).await.unwrap();
    assert_eq!(response.status(), 200);
    let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(
        body["items"],
        json!([{"id": "m", "name": "Milk", "quantity": {"amount": 2.0, "unit": "L"},
                "checked": true, "deleted": false}])
    );
}
