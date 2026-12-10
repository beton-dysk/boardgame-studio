//! Mission sessions over a real WebSocket, plus REST, token and media routes.

use axum::body::Body;
use axum::http::{Request, StatusCode};
use futures_util::{SinkExt, StreamExt};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use server::lab::LabSettings;
use server::{router, AppState, Settings};
use std::net::SocketAddr;
use std::time::Duration;
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};
use tower::ServiceExt;

type Ws = WebSocketStream<MaybeTlsStream<TcpStream>>;

const PASSWORD: &str = "secret";
const TIMEOUT: Duration = Duration::from_secs(10);

fn settings(lab: bool, media: Option<std::path::PathBuf>) -> Settings {
    let lab = lab.then(|| {
        let dir = std::env::temp_dir().join(format!("bgs-mission-{}", std::process::id()));
        LabSettings::new(dir, PASSWORD)
    });
    Settings {
        lab,
        mission_media_dir: media,
        ..Settings::default()
    }
}

async fn spawn(settings: Settings) -> (AppState, SocketAddr) {
    let state = AppState::new(settings);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let app = router(state.clone());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (state, addr)
}

async fn http(
    state: &AppState,
    method: &str,
    uri: &str,
    auth: bool,
) -> (StatusCode, Value, String) {
    let mut req = Request::builder().method(method).uri(uri);
    if auth {
        req = req.header("x-lab-password", PASSWORD);
    }
    let res = router(state.clone())
        .oneshot(req.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let text = String::from_utf8_lossy(&bytes).to_string();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null), text)
}

async fn connect(addr: SocketAddr, code: &str, role: &str, auth: bool) -> Result<Ws, String> {
    let mut req = format!("ws://{addr}/api/mission/ws?code={code}&role={role}")
        .into_client_request()
        .unwrap();
    if auth {
        req.headers_mut()
            .insert("x-lab-password", PASSWORD.parse().unwrap());
    }
    tokio_tungstenite::connect_async(req)
        .await
        .map(|(ws, _)| ws)
        .map_err(|e| e.to_string())
}

async fn recv(ws: &mut Ws) -> Value {
    loop {
        let m = tokio::time::timeout(TIMEOUT, ws.next())
            .await
            .expect("timeout")
            .expect("closed")
            .expect("ws error");
        if let Message::Text(t) = m {
            return serde_json::from_str(&t).unwrap();
        }
    }
}

async fn recv_type(ws: &mut Ws, ty: &str) -> Value {
    loop {
        let v = recv(ws).await;
        if v["type"] == ty {
            return v;
        }
    }
}

#[tokio::test]
async fn tv_and_controller_share_state_and_events() {
    let (state, addr) = spawn(settings(true, None)).await;
    let (status, body, _) = http(&state, "POST", "/api/mission/sessions", true).await;
    assert_eq!(status, StatusCode::CREATED);
    let code = body["code"].as_str().unwrap().to_string();

    let mut tv = connect(addr, &code, "tv", false).await.unwrap();
    let mut ctl = connect(addr, &code, "controller", true).await.unwrap();
    assert_eq!(recv(&mut tv).await["type"], "state");
    assert_eq!(recv(&mut ctl).await["type"], "state");

    let call = json!({"type": "tool_call", "call_id": "c1", "name": "register_players",
        "arguments": {"players": [{"name": "Ala"}, {"name": "Bartek"}]}});
    ctl.send(Message::text(call.to_string())).await.unwrap();

    let res = recv_type(&mut ctl, "tool_result").await;
    assert_eq!(res["call_id"], "c1");
    assert_eq!(res["output"]["ok"], true);
    assert!(res["summary"].as_str().unwrap().contains("Ala"));
    // Order on the wire: state first, then play.
    let tv_state = recv_type(&mut tv, "state").await;
    assert_eq!(tv_state["state"]["players"].as_array().unwrap().len(), 2);
    assert_eq!(tv_state["state"]["phase"], "playing");
    let play = recv_type(&mut tv, "play").await;
    assert_eq!(play["event"], "intro");
    let ctl_play = recv_type(&mut ctl, "play").await;
    assert_eq!(ctl_play["event"], "intro");

    // Manual action: custom trigger reaches both.
    ctl.send(Message::text(json!({"type": "trigger", "event": "wow"}).to_string()))
        .await
        .unwrap();
    assert_eq!(recv_type(&mut tv, "play").await["event"], "wow");

    // TV messages are ignored; REST sees the state.
    tv.send(Message::text("{\"type\":\"trigger\",\"event\":\"x\"}"))
        .await
        .unwrap();
    let (status, body, _) =
        http(&state, "GET", &format!("/api/mission/sessions/{code}"), false).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["state"]["players"][1]["name"], "Bartek");
}

#[tokio::test]
async fn controller_requires_auth() {
    let (state, addr) = spawn(settings(true, None)).await;
    let (_, body, _) = http(&state, "POST", "/api/mission/sessions", true).await;
    let code = body["code"].as_str().unwrap();
    assert!(connect(addr, code, "controller", false).await.is_err());
    assert!(connect(addr, code, "tv", false).await.is_ok());
    let (status, _, _) = http(&state, "POST", "/api/mission/sessions", false).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn login_cookie_authorizes_mission_routes() {
    let (state, _) = spawn(settings(true, None)).await;
    let res = router(state.clone())
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/lab/login")
                .header("content-type", "application/json")
                .body(Body::from(json!({ "password": PASSWORD }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let set_cookie = res
        .headers()
        .get("set-cookie")
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    assert!(set_cookie.contains("Path=/api;"), "{set_cookie}");
    let cookie = set_cookie.split(';').next().unwrap().to_string();
    let res = router(state.clone())
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/mission/sessions")
                .header("cookie", cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
}

#[tokio::test]
async fn controller_routes_are_404_without_lab() {
    let (state, _) = spawn(settings(false, None)).await;
    let (status, _, _) = http(&state, "POST", "/api/mission/sessions", true).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _, _) = http(&state, "POST", "/api/mission/realtime/token", true).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn token_without_key_is_503() {
    let (state, _) = spawn(settings(true, None)).await;
    let (status, body, _) = http(&state, "POST", "/api/mission/realtime/token", true).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(body["error"], "no_openai_key");
    let (status, _, _) = http(&state, "POST", "/api/mission/realtime/token", false).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn realtime_config_has_instructions_and_tools() {
    let (state, _) = spawn(settings(true, None)).await;
    let (status, body, _) = http(&state, "GET", "/api/mission/realtime/config", false).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body["instructions"].as_str().unwrap().contains("register_players"));
    assert_eq!(body["tools"].as_array().unwrap().len(), 5);
}

#[tokio::test]
async fn media_is_served_and_missing_is_404() {
    let dir = std::env::temp_dir().join(format!("bgs-media-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("clip.txt"), "hello").unwrap();
    let (state, _) = spawn(settings(false, Some(dir))).await;
    let (status, _, text) = http(&state, "GET", "/media/mission/clip.txt", false).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(text, "hello");
    let (status, _, _) = http(&state, "GET", "/media/mission/nope.mp4", false).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (state, _) = spawn(settings(false, None)).await;
    let (status, _, _) = http(&state, "GET", "/media/mission/nope.mp4", false).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}
