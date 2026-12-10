//! `/api/mission` routes and WebSocket. See `docs/mission-protocol.md`.

use super::engine::{instructions, tool_schemas, Setup, ToolOutput};
use super::session::Session;
use crate::{lab, AppState};
use axum::extract::ws::{Message, WebSocket};
use axum::extract::{Path, Query, State, WebSocketUpgrade};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;
use tokio::sync::broadcast::error::RecvError;

const MAX_WS_MESSAGE: usize = 16 * 1024;
const REALTIME_MODEL: &str = "gpt-realtime";

fn err(status: StatusCode, code: &str) -> Response {
    (status, Json(json!({"error": code}))).into_response()
}

fn no_session() -> Response {
    err(StatusCode::NOT_FOUND, "session_not_found")
}

async fn create_session(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Err(r) = lab::authorize(&state, &headers) {
        return r;
    }
    match state.missions().create() {
        Some(code) => (StatusCode::CREATED, Json(json!({"code": code}))).into_response(),
        None => err(StatusCode::SERVICE_UNAVAILABLE, "too_many_sessions"),
    }
}

async fn get_session(State(state): State<AppState>, Path(code): Path<String>) -> Response {
    match state.missions().get(&code) {
        Some(s) => Json(s.snapshot()).into_response(),
        None => no_session(),
    }
}

async fn realtime_config() -> Json<Value> {
    Json(json!({"instructions": instructions(), "tools": tool_schemas()}))
}

async fn realtime_token(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Err(r) = lab::authorize(&state, &headers) {
        return r;
    }
    let settings = state.settings();
    let Some(key) = settings.openai_api_key.as_deref().filter(|k| !k.is_empty()) else {
        return err(StatusCode::SERVICE_UNAVAILABLE, "no_openai_key");
    };
    let body = json!({"session": {
        "type": "realtime",
        "model": REALTIME_MODEL,
        "output_modalities": ["text"],
        "instructions": instructions(),
        "tools": tool_schemas(),
        "tool_choice": "auto",
        "audio": {"input": {
            "turn_detection": {"type": "server_vad"},
            "transcription": {"model": "gpt-4o-mini-transcribe", "language": "pl"},
        }},
    }});
    let url = format!(
        "{}/v1/realtime/client_secrets",
        settings.openai_base_url.trim_end_matches('/')
    );
    let res = reqwest::Client::new()
        .post(url)
        .bearer_auth(key)
        .timeout(std::time::Duration::from_secs(15))
        .json(&body)
        .send()
        .await;
    let res = match res {
        Ok(r) => r,
        Err(e) => {
            eprintln!("openai token request failed: {e}");
            return err(StatusCode::BAD_GATEWAY, "openai_unreachable");
        }
    };
    let status = res.status();
    let json: Value = res.json().await.unwrap_or(Value::Null);
    let value = json.get("value").and_then(Value::as_str);
    match (status.is_success(), value) {
        (true, Some(value)) => Json(json!({
            "value": value,
            "expires_at": json.get("expires_at").cloned().unwrap_or(Value::Null),
            "model": REALTIME_MODEL,
        }))
        .into_response(),
        _ => {
            eprintln!("openai token request rejected: {status}");
            err(StatusCode::BAD_GATEWAY, "openai_error")
        }
    }
}

#[derive(Deserialize)]
struct WsQuery {
    code: String,
    #[serde(default)]
    role: String,
}

async fn ws_upgrade(
    ws: WebSocketUpgrade,
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<WsQuery>,
) -> Response {
    let controller = match q.role.as_str() {
        "controller" => true,
        "tv" => false,
        _ => return err(StatusCode::BAD_REQUEST, "bad_role"),
    };
    if controller {
        if let Err(r) = lab::authorize(&state, &headers) {
            return r;
        }
    }
    let Some(session) = state.missions().get(&q.code) else {
        return no_session();
    };
    ws.max_message_size(MAX_WS_MESSAGE)
        .on_upgrade(move |socket| run_socket(socket, session, controller))
}

/// Controller -> server messages.
#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum ClientMsg {
    ToolCall {
        #[serde(default)]
        call_id: String,
        name: String,
        #[serde(default)]
        arguments: Value,
    },
    AdjustWires {
        player: String,
        delta: i32,
    },
    AdjustPool {
        value: Value,
        delta: i32,
    },
    AdjustMistakes {
        delta: i32,
    },
    Trigger {
        event: String,
    },
    Reset {
        #[serde(default)]
        setup: Setup,
    },
}

async fn send(socket: &mut WebSocket, v: impl AsRef<str>) -> bool {
    socket
        .send(Message::text(v.as_ref().to_string()))
        .await
        .is_ok()
}

async fn run_socket(mut socket: WebSocket, session: Arc<Session>, controller: bool) {
    let mut rx = session.subscribe();
    if !send(&mut socket, session.state_msg()).await {
        return;
    }
    loop {
        tokio::select! {
            msg = rx.recv() => match msg {
                Ok(m) => {
                    if !send(&mut socket, &*m).await {
                        return;
                    }
                }
                Err(RecvError::Lagged(_)) => {
                    if !send(&mut socket, session.state_msg()).await {
                        return;
                    }
                }
                Err(RecvError::Closed) => return,
            },
            incoming = socket.recv() => match incoming {
                Some(Ok(Message::Text(text))) => {
                    session.touch();
                    if !controller {
                        continue;
                    }
                    for reply in handle_client(&session, &text) {
                        if !send(&mut socket, reply).await {
                            return;
                        }
                    }
                }
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => return,
                Some(Ok(_)) => {}
            },
        }
    }
}

fn error_msg(message: &str) -> String {
    json!({"type": "error", "message": message}).to_string()
}

/// Applies one controller message; returns replies to the sender only.
fn handle_client(session: &Session, text: &str) -> Vec<String> {
    let msg: ClientMsg = match serde_json::from_str(text) {
        Ok(m) => m,
        Err(e) => return vec![error_msg(&format!("bad message: {e}"))],
    };
    if let ClientMsg::ToolCall { call_id, name, arguments } = &msg {
        let (out, summary) = session.apply(|e| e.apply_tool(name, arguments));
        return vec![
            json!({"type": "tool_result", "call_id": call_id, "output": out, "summary": summary})
                .to_string(),
        ];
    }
    let (out, _) = session.apply(|e| match msg {
        ClientMsg::AdjustWires { player, delta } => e.adjust_wires(&player, delta),
        ClientMsg::AdjustPool { value, delta } => {
            let v = match &value {
                Value::String(s) => s.clone(),
                v => v.to_string(),
            };
            e.adjust_pool(&v, delta)
        }
        ClientMsg::AdjustMistakes { delta } => e.adjust_mistakes(delta),
        ClientMsg::Trigger { event } => e.trigger(&event),
        ClientMsg::Reset { setup } => {
            e.reset(&setup);
            ToolOutput {
                ok: true,
                message: "Zresetowano misję.".into(),
                events: Vec::new(),
            }
        }
        ClientMsg::ToolCall { .. } => unreachable!("handled above"),
    });
    if out.ok {
        Vec::new()
    } else {
        vec![error_msg(&out.message)]
    }
}

/// Routes under `/api/mission`.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/sessions", post(create_session))
        .route("/sessions/{code}", get(get_session))
        .route("/realtime/token", post(realtime_token))
        .route("/realtime/config", get(realtime_config))
        .route("/ws", get(ws_upgrade))
}
