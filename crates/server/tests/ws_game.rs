//! In-process server tests over a real WebSocket.

use axum::body::Body;
use axum::http::{Request, StatusCode};
use futures_util::{SinkExt, StreamExt};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use server::{lock, router, AppState, Settings};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};
use tower::ServiceExt;

type Ws = WebSocketStream<MaybeTlsStream<TcpStream>>;

const TIMEOUT: Duration = Duration::from_secs(20);

async fn spawn_server(settings: Settings) -> (AppState, SocketAddr) {
    let state = AppState::new(settings);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let app = router(state.clone());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (state, addr)
}

async fn request(
    state: &AppState,
    method: &str,
    uri: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let req = Request::builder()
        .method(method)
        .uri(uri)
        .header("content-type", "application/json")
        .body(match body {
            Some(b) => Body::from(b.to_string()),
            None => Body::empty(),
        })
        .unwrap();
    let res = router(state.clone()).oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, value)
}

async fn create_room(state: &AppState, body: Value) -> String {
    let (status, info) = request(state, "POST", "/api/rooms", Some(body)).await;
    assert_eq!(status, StatusCode::CREATED, "{info}");
    info["room"].as_str().unwrap().to_string()
}

async fn connect(addr: SocketAddr) -> Ws {
    let (ws, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/api/ws"))
        .await
        .unwrap();
    ws
}

async fn send(ws: &mut Ws, msg: Value) {
    ws.send(Message::Text(msg.to_string().into()))
        .await
        .unwrap();
}

/// Next JSON message.
async fn recv(ws: &mut Ws) -> Value {
    loop {
        let msg = tokio::time::timeout(TIMEOUT, ws.next())
            .await
            .expect("message in time")
            .expect("open socket")
            .unwrap();
        if let Message::Text(t) = msg {
            return serde_json::from_str(t.as_str()).unwrap();
        }
    }
}

/// Next message of type `kind`, skipping others.
async fn recv_type(ws: &mut Ws, kind: &str) -> Value {
    loop {
        let m = recv(ws).await;
        if m["type"] == kind {
            return m;
        }
    }
}

/// Checks that a state message only holds the receiving seat's own view.
fn assert_own_view(state: &Value, seat: usize) {
    let view = &state["view"];
    assert_eq!(view["player"], seat);
    for p in view["players"].as_array().unwrap() {
        assert!(
            p.get("hand").is_none(),
            "public player entries carry no hand"
        );
        assert!(p["hand_size"].is_u64());
    }
    let own = view["players"][seat]["hand_size"].as_u64().unwrap();
    assert_eq!(view["hand"].as_array().unwrap().len() as u64, own);
}

#[tokio::test]
async fn health_and_room_endpoints() {
    let (state, _) = spawn_server(Settings::default()).await;
    let (status, body) = request(&state, "GET", "/api/health", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["status"], "ok");

    let code = create_room(&state, json!({"seats": 5, "bots": [1, 3], "sides": "B"})).await;
    let (status, info) = request(
        &state,
        "GET",
        &format!("/api/rooms/{}", code.to_lowercase()),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(info["ruleset"], "civ-draft");
    assert_eq!(info["sides"], "B");
    assert_eq!(info["status"], "lobby");
    assert_eq!(info["seats"][1]["kind"], "bot");
    assert_eq!(info["seats"][0]["kind"], "human");
    assert!(info.to_string().find("token").is_none());

    let (status, err) = request(&state, "GET", "/api/rooms/ZZZZZ", None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(err["code"], "room_not_found");
    let (status, _) = request(&state, "POST", "/api/rooms", Some(json!({"seats": 9}))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = request(
        &state,
        "POST",
        "/api/rooms",
        Some(json!({"seats": 3, "bots": [0, 1, 2]})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = request(&state, "GET", "/api/nope", None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn one_human_plays_a_full_game_against_bots() {
    let (state, addr) = spawn_server(Settings::default()).await;
    let code = create_room(
        &state,
        json!({"ruleset": "civ-draft", "seats": 4, "bots": [1, 2, 3], "sides": "random"}),
    )
    .await;
    let mut ws = connect(addr).await;
    send(
        &mut ws,
        json!({"type": "join", "room": code, "name": "Tester"}),
    )
    .await;
    let joined = recv_type(&mut ws, "joined").await;
    assert_eq!(joined["seat"], 0);
    let room = recv_type(&mut ws, "room").await;
    assert_eq!(room["host"], 0);
    assert_eq!(room["seats"][0]["name"], "Tester");

    // Acting before the game runs is refused.
    send(
        &mut ws,
        json!({"type": "act", "move": {"kind": "discard", "card": 0}}),
    )
    .await;
    assert_eq!(recv_type(&mut ws, "error").await["code"], "not_running");

    send(&mut ws, json!({"type": "start"})).await;
    let mut moves = 0usize;
    let over = loop {
        let m = recv(&mut ws).await;
        match m["type"].as_str().unwrap() {
            "state" => {
                assert_own_view(&m, 0);
                let legal = m["legal"].as_array().unwrap();
                if !legal.is_empty() && m["chosen"].is_null() {
                    // Rotate through the options to exercise every kind.
                    let mut mv = legal[moves % legal.len()].clone();
                    mv.as_object_mut().unwrap().remove("coins");
                    send(&mut ws, json!({"type": "act", "move": mv})).await;
                    moves += 1;
                }
            }
            "game_over" => break m,
            "room" => {}
            other => panic!("unexpected message {other}: {m}"),
        }
    };
    assert!(moves >= 18, "the human chose in every draft turn ({moves})");
    let scores = over["scores"].as_array().unwrap();
    assert_eq!(scores.len(), 4);
    assert!(scores.iter().all(|s| s["total"].is_i64()));
    assert!(!over["winners"].as_array().unwrap().is_empty());
    let room = state.room(&code).unwrap();
    let room = lock(&room);
    assert!(room
        .game()
        .unwrap()
        .players
        .iter()
        .all(|p| p.hand.is_empty()));
    assert_eq!(room.info().status, server::protocol::RoomStatus::Over);
}

#[tokio::test]
async fn players_only_receive_their_own_hand() {
    let (state, addr) = spawn_server(Settings::default()).await;
    // Three players: every card exists once, so the hands are disjoint.
    let code = create_room(&state, json!({"seats": 3, "bots": [2]})).await;
    let mut a = connect(addr).await;
    let mut b = connect(addr).await;
    send(&mut a, json!({"type": "join", "room": code})).await;
    recv_type(&mut a, "joined").await;
    send(&mut b, json!({"type": "join", "room": code})).await;
    let joined_b = recv_type(&mut b, "joined").await;
    assert_eq!(joined_b["seat"], 1);

    // Only the host may start.
    send(&mut b, json!({"type": "start"})).await;
    assert_eq!(recv_type(&mut b, "error").await["code"], "not_host");
    send(&mut a, json!({"type": "start"})).await;

    for _turn in 0..3 {
        let sa = recv_type(&mut a, "state").await;
        let sb = recv_type(&mut b, "state").await;
        assert_own_view(&sa, 0);
        assert_own_view(&sb, 1);
        let room = state.room(&code).unwrap();
        let (hand0, hand1, hand2) = {
            let room = lock(&room);
            let g = room.game().unwrap();
            (
                g.players[0].hand.clone(),
                g.players[1].hand.clone(),
                g.players[2].hand.clone(),
            )
        };
        let ids = |v: &Value| -> Vec<u16> {
            v["view"]["hand"]
                .as_array()
                .unwrap()
                .iter()
                .map(|c| c.as_u64().unwrap() as u16)
                .collect()
        };
        assert_eq!(ids(&sa), hand0);
        assert_eq!(ids(&sb), hand1);
        // No other hand appears anywhere in a player's messages.
        for (msg, others) in [(&sa, [&hand1, &hand2]), (&sb, [&hand0, &hand2])] {
            let view = &msg["view"];
            assert!(view["discard"].is_null());
            for hand in others {
                for c in hand.iter() {
                    assert!(!ids(msg).contains(c));
                }
            }
        }
        // Both humans discard their first card; the step resolves after B.
        let first = |s: &Value| s["view"]["hand"][0].clone();
        send(
            &mut a,
            json!({"type": "act", "move": {"kind": "discard", "card": first(&sa)}}),
        )
        .await;
        // A's choice is acknowledged, B is still waited for.
        let ack = recv_type(&mut a, "state").await;
        assert_eq!(ack["waiting"], json!([1]));
        assert_eq!(ack["chosen"]["kind"], "discard");
        recv_type(&mut b, "state").await;
        send(
            &mut b,
            json!({"type": "act", "move": {"kind": "discard", "card": first(&sb)}}),
        )
        .await;
    }
}

#[tokio::test]
async fn reconnect_with_token_keeps_the_seat() {
    let (state, addr) = spawn_server(Settings::default()).await;
    let code = create_room(&state, json!({"seats": 3, "bots": [1, 2], "sides": "A"})).await;
    let mut ws = connect(addr).await;
    send(&mut ws, json!({"type": "join", "room": code})).await;
    let token = recv_type(&mut ws, "joined").await["token"].clone();
    send(&mut ws, json!({"type": "start"})).await;
    let before = recv_type(&mut ws, "state").await;
    ws.close(None).await.unwrap();
    drop(ws);

    let mut again = connect(addr).await;
    send(
        &mut again,
        json!({"type": "join", "room": code, "token": token}),
    )
    .await;
    let joined = recv_type(&mut again, "joined").await;
    assert_eq!(joined["seat"], 0);
    assert_eq!(joined["token"], token);
    let after = recv_type(&mut again, "state").await;
    assert_eq!(after["view"], before["view"]);

    // A stranger cannot join a running game.
    let mut stranger = connect(addr).await;
    send(&mut stranger, json!({"type": "join", "room": code})).await;
    assert_eq!(
        recv_type(&mut stranger, "error").await["code"],
        "game_started"
    );
    // Garbage is answered with an error, the connection stays usable.
    send(&mut stranger, json!({"type": "dance"})).await;
    assert_eq!(
        recv_type(&mut stranger, "error").await["code"],
        "bad_request"
    );
}

#[tokio::test]
async fn idle_rooms_expire_and_static_client_is_served() {
    let dir = std::env::temp_dir().join(format!("bgs-static-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("index.html"), "<h1>boardgame-studio</h1>").unwrap();
    let settings = Settings {
        room_idle: Duration::from_millis(50),
        static_dir: Some(PathBuf::from(&dir)),
        ..Settings::default()
    };
    let (state, _) = spawn_server(settings).await;
    create_room(&state, json!({"seats": 3})).await;
    assert_eq!(state.room_count(), 1);
    assert_eq!(state.reap(), 0);
    tokio::time::sleep(Duration::from_millis(80)).await;
    assert_eq!(state.reap(), 1);
    assert_eq!(state.room_count(), 0);

    for path in ["/", "/r/ABCDE"] {
        let res = router(state.clone())
            .oneshot(Request::builder().uri(path).body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK, "{path}");
        let body = res.into_body().collect().await.unwrap().to_bytes();
        assert!(String::from_utf8_lossy(&body).contains("boardgame-studio"));
    }
    std::fs::remove_dir_all(&dir).ok();
}
