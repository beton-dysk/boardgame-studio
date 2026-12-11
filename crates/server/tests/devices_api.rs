//! `/api/devices` over the router: gating, validation, long-poll.

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use server::lab::LabSettings;
use server::{router, AppState, Settings};
use std::time::Duration;
use tower::ServiceExt;

const PASSWORD: &str = "pw";
const TOKEN: &str = "dev-token";

fn app(token: Option<&str>, lab: bool, poll_ms: u64) -> axum::Router {
    let dir = std::env::temp_dir().join(format!("bgs-dev-{}", std::process::id()));
    router(AppState::new(Settings {
        lab: lab.then(|| LabSettings::new(&dir, PASSWORD)),
        device_token: token.map(String::from),
        device_poll_timeout: Duration::from_millis(poll_ms),
        ..Settings::default()
    }))
}

async fn call(
    app: &axum::Router,
    method: &str,
    uri: &str,
    auth: Option<(&str, &str)>,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut req = Request::builder().method(method).uri(uri);
    if let Some((k, v)) = auth {
        req = req.header(k, v);
    }
    let req = match body {
        Some(b) => req
            .header("content-type", "application/json")
            .body(Body::from(b.to_string())),
        None => req.body(Body::empty()),
    }
    .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

const DEV: Option<(&str, &str)> = Some(("authorization", "Bearer dev-token"));
const PANEL: Option<(&str, &str)> = Some(("x-lab-password", PASSWORD));

#[tokio::test]
async fn disabled_without_token() {
    let a = app(None, true, 50);
    let (s, _) = call(&a, "GET", "/api/devices/e1/poll?rev=0", DEV, None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _) = call(&a, "GET", "/api/devices", PANEL, None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn device_auth_and_panel_auth() {
    let a = app(Some(TOKEN), true, 50);
    let (s, _) = call(&a, "GET", "/api/devices/e1/poll?rev=0", None, None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    let bad = Some(("authorization", "Bearer nope"));
    let (s, _) = call(&a, "GET", "/api/devices/e1/poll?rev=0", bad, None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    let (s, _) = call(&a, "GET", "/api/devices", None, None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    // The device token is not a panel credential.
    let (s, _) = call(&a, "GET", "/api/devices", DEV, None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    let (s, _) = call(&a, "GET", "/api/devices", PANEL, None).await;
    assert_eq!(s, StatusCode::OK);
    // No lab password configured: panel is 404.
    let a = app(Some(TOKEN), false, 50);
    let (s, _) = call(&a, "GET", "/api/devices", PANEL, None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn state_validation() {
    let a = app(Some(TOKEN), true, 50);
    let put = |b: Value| {
        let a = a.clone();
        async move { call(&a, "PUT", "/api/devices/e1/state", PANEL, Some(b)).await }
    };
    for pin in [0, 1, 3, 6, 11, 21, 22, 99] {
        let (s, _) = put(json!({"pins":[{"pin":pin,"mode":"output","value":1}]})).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "pin {pin}");
    }
    let (s, _) = put(json!({"pins":[{"pin":34,"mode":"output","value":1}]})).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, _) = put(json!({"pins":[{"pin":2,"mode":"output","value":2}]})).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, _) = put(json!({"pins":[{"pin":2,"mode":"off"},{"pin":2,"mode":"off"}]})).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, _) = put(json!({"lcd":{"brightness":256}})).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, _) = put(json!({"lcd":{"lines":["a"]}})).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, _) = call(&a, "POST", "/api/devices/e1/action", PANEL, Some(json!({"kind":"x"}))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, _) = call(&a, "PUT", "/api/devices/BAD_ID/state", PANEL, Some(json!({}))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);

    let (s, st) = put(json!({
        "lcd":{"lines":["0123456789abcdefXYZ","ł"],"brightness":10},
        "pins":[{"pin":25,"mode":"pwm","value":128},{"pin":34,"mode":"input"}]
    }))
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(st["rev"], 1);
    assert_eq!(st["lcd"]["lines"], json!(["0123456789abcdef", "ł"]));
    assert_eq!(st["lcd"]["brightness"], 10);
    assert_eq!(st["lcd"]["backlight"], true);
    let (_, st) = call(&a, "POST", "/api/devices/e1/action", PANEL, Some(json!({"kind":"blink"}))).await;
    assert_eq!(st["rev"], 2);
    assert_eq!(st["action"], json!({"seq":1,"kind":"blink"}));
}

#[tokio::test]
async fn poll_returns_immediately_on_mismatch_and_204_on_timeout() {
    let a = app(Some(TOKEN), true, 100);
    let (s, st) = call(&a, "GET", "/api/devices/e1/poll?rev=5", DEV, None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(st["rev"], 0);
    let t = std::time::Instant::now();
    let (s, _) = call(&a, "GET", "/api/devices/e1/poll?rev=0", DEV, None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    assert!(t.elapsed() >= Duration::from_millis(90));
}

#[tokio::test]
async fn poll_wakes_on_put_and_report_shows_in_list() {
    let a = app(Some(TOKEN), true, 5000);
    call(&a, "GET", "/api/devices/e1/poll", DEV, None).await;
    let a2 = a.clone();
    let waiter = tokio::spawn(async move {
        call(&a2, "GET", "/api/devices/e1/poll?rev=0", DEV, None).await
    });
    tokio::time::sleep(Duration::from_millis(100)).await;
    let t = std::time::Instant::now();
    call(&a, "PUT", "/api/devices/e1/state", PANEL, Some(json!({"lcd":{"backlight":false}}))).await;
    let (s, st) = waiter.await.unwrap();
    assert_eq!(s, StatusCode::OK);
    assert_eq!(st["rev"], 1);
    assert_eq!(st["lcd"]["backlight"], false);
    assert!(t.elapsed() < Duration::from_secs(2));

    let long = "x".repeat(300);
    let (s, _) = call(&a, "POST", "/api/devices/e1/report", DEV, Some(json!({"fw":"0.1.0","msg":long}))).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (_, l) = call(&a, "GET", "/api/devices", PANEL, None).await;
    let d = &l["devices"][0];
    assert_eq!(d["id"], "e1");
    assert_eq!(d["online"], true);
    assert_eq!(d["report"]["fw"], "0.1.0");
    assert_eq!(d["report"]["msg"].as_str().unwrap().len(), 200);
    assert!(d["report_ms_ago"].is_u64());
}
