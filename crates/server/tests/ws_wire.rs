//! Multi-game server tests: the game list and `wire-coop` rooms over a real
//! WebSocket.

use axum::body::Body;
use axum::http::{Request, StatusCode};
use futures_util::{SinkExt, StreamExt};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use server::{lock, router, AppState, Settings};
use std::net::SocketAddr;
use std::time::Duration;
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};
use tower::ServiceExt;

type Ws = WebSocketStream<MaybeTlsStream<TcpStream>>;

const TIMEOUT: Duration = Duration::from_secs(30);

async fn spawn_server(bot_delay: Duration) -> (AppState, SocketAddr) {
    let state = AppState::new(Settings {
        bot_delay,
        ..Settings::default()
    });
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
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

async fn create_room(state: &AppState, body: Value) -> String {
    let (status, info) = request(state, "POST", "/api/rooms", Some(body)).await;
    assert_eq!(status, StatusCode::CREATED, "{info}");
    info["room"].as_str().unwrap().to_string()
}

async fn join(addr: SocketAddr, code: &str, name: &str) -> Ws {
    let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/api/ws"))
        .await
        .unwrap();
    send(&mut ws, json!({"type": "join", "room": code, "name": name})).await;
    recv_type(&mut ws, "joined").await;
    ws
}

async fn send(ws: &mut Ws, msg: Value) {
    ws.send(Message::Text(msg.to_string().into()))
        .await
        .unwrap();
}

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

/// A move for the active seat: sometimes equipment, else a solo cut, else a
/// guess that walks through the options.
fn choose(state: &Value, n: usize) -> Value {
    let legal = state["legal"].as_array().unwrap();
    // The setup marks come first: one own wire gets a token.
    let marks: Vec<&Value> = legal.iter().filter(|m| m["kind"] == "mark").collect();
    if !marks.is_empty() {
        return marks[n % marks.len()].clone();
    }
    let free: Vec<&Value> = legal
        .iter()
        .filter(|m| {
            ["peek", "reveal_parity", "compare", "announce"].contains(&m["kind"].as_str().unwrap())
        })
        .collect();
    if n.is_multiple_of(3) && !free.is_empty() {
        return free[n % free.len()].clone();
    }
    if let Some(solo) = legal.iter().find(|m| m["kind"] == "solo_cut") {
        return solo.clone();
    }
    let guesses: Vec<&Value> = legal.iter().filter(|m| m["kind"] == "guess").collect();
    guesses[n % guesses.len()].clone()
}

/// Checks that a `state` shows `seat` only what the engine allows: a wire
/// value appears for the seat's own stands, for cut or marked wires, and for
/// wires the seat peeked at, and nowhere else. `room` holds the real deal and
/// must not change while the message is checked.
fn assert_no_leak(state: &Value, seat: usize, state_room: &server::room::Room) {
    let game = state_room.wire_game().unwrap();
    let view = &state["view"];
    assert_eq!(view["player"], seat);
    let stands = view["stands"].as_array().unwrap();
    assert_eq!(stands.len(), game.stands.len());
    assert_eq!(stands.len(), wire_coop::stand_count(game.players));
    assert_eq!(view["owners"], json!(game.owners));
    for (p, row) in stands.iter().enumerate() {
        let real = &game.stands[p];
        let row = row.as_array().unwrap();
        assert_eq!(row.len(), real.len());
        for (i, slot) in row.iter().enumerate() {
            let shown = slot["wire"].as_str();
            let state = serde_json::to_value(real[i].state).unwrap();
            assert_eq!(slot["state"], state, "state of wire {p}/{i}");
            let at = wire_coop::SlotRef { stand: p, slot: i };
            let allowed = game.owners[p] == seat || state != "hidden" || game.peeked(seat, at);
            match shown {
                Some(key) => {
                    assert!(allowed, "seat {seat} sees hidden wire {p}/{i} = {key}");
                    assert_eq!(key, game.wires[real[i].wire].key);
                }
                None => assert!(!allowed, "seat {seat} lacks wire {p}/{i}"),
            }
        }
    }
    // The log only holds public events: a look never carries the value.
    for e in view["log"].as_array().unwrap() {
        if e["type"] == "peek" {
            assert!(e.get("wire").is_none() && e.get("value").is_none());
        }
    }
    // Moves never point at a stand of the seat itself and always name an
    // own wire.
    for m in state["legal"].as_array().unwrap() {
        if m["kind"] == "guess" {
            let target = m["target"]["stand"].as_u64().unwrap() as usize;
            let own = m["own"]["stand"].as_u64().unwrap() as usize;
            assert_ne!(game.owners[target], seat);
            assert_eq!(game.owners[own], seat);
        }
    }
}

#[tokio::test]
async fn games_endpoint_lists_games_missions_and_equipment() {
    let (state, _) = spawn_server(Duration::ZERO).await;
    let (status, body) = request(&state, "GET", "/api/games", None).await;
    assert_eq!(status, StatusCode::OK);
    let games = body["games"].as_array().unwrap();
    let ids: Vec<&str> = games.iter().map(|g| g["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["civ-draft", "wire-coop"]);
    let civ = &games[0];
    assert_eq!(civ["players"], json!({"min": 3, "max": 7}));
    let wire = &games[1];
    assert_eq!(wire["name"], "Kable");
    assert_eq!(wire["players"], json!({"min": 2, "max": 5}));
    let missions = wire["options"]["missions"].as_array().unwrap();
    assert!(missions.len() >= 2);
    let basic = missions
        .iter()
        .find(|m| m["id"] == "example-basic")
        .unwrap();
    assert_eq!(basic["players"], json!({"min": 2, "max": 5}));
    assert!(basic["description"].is_string());
    let equipment = wire["options"]["equipment"].as_array().unwrap();
    assert!(equipment.iter().any(|c| c["id"] == "example-spyglass"));
    assert!(equipment.iter().all(|c| c["effect"]["type"].is_string()));
    assert!(missions
        .iter()
        .any(|m| m["id"] == wire["options"]["default_mission"]));
}

#[tokio::test]
async fn room_info_names_the_game() {
    let (state, _) = spawn_server(Duration::ZERO).await;
    // Without `game` a room is civ-draft, as before.
    let code = create_room(&state, json!({"seats": 3, "sides": "A"})).await;
    let (_, info) = request(&state, "GET", &format!("/api/rooms/{code}"), None).await;
    assert_eq!(info["game"], "civ-draft");
    assert_eq!(info["ruleset"], "civ-draft");
    assert_eq!(info["sides"], "A");
    assert!(info.get("config").is_none());

    let code = create_room(
        &state,
        json!({"game": "wire-coop", "seats": 3, "bots": [2], "config": {
            "mission": "example-hazard", "equipment": ["example-spyglass"], "seed": 99}}),
    )
    .await;
    let (_, info) = request(&state, "GET", &format!("/api/rooms/{code}"), None).await;
    assert_eq!(info["game"], "wire-coop");
    assert_eq!(info["status"], "lobby");
    assert!(info.get("sides").is_none());
    assert_eq!(
        info["config"],
        json!({"mission": "example-hazard", "equipment": ["example-spyglass"]})
    );
    assert!(!info.to_string().contains("99"), "the seed stays private");

    for body in [
        json!({"game": "wire-coop", "seats": 6}),
        json!({"game": "wire-coop", "seats": 2, "config": {"mission": "example-hazard"}}),
        json!({"game": "wire-coop", "seats": 3, "config": {"equipment": ["nope"]}}),
        json!({"game": "wire-coop", "seats": 3, "sides": "A"}),
        json!({"game": "chess", "seats": 3}),
        json!({"game": "civ-draft", "seats": 3, "config": {}}),
    ] {
        let (status, err) = request(&state, "POST", "/api/rooms", Some(body.clone())).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
        assert_eq!(err["code"], "bad_request");
    }
}

#[tokio::test]
async fn views_never_leak_hidden_wires_between_two_humans() {
    // No bot delay: bots move inside the call that needs them, so the real
    // deal can be compared with every message while nobody else moves.
    let (state, addr) = spawn_server(Duration::ZERO).await;
    let code = create_room(
        &state,
        json!({"game": "wire-coop", "seats": 3, "bots": [2], "config": {
            "mission": "example-blind-tokens",
            "equipment": ["example-spyglass", "example-parity-probe", "example-twin-guess"],
            "seed": 4}}),
    )
    .await;
    let mut a = join(addr, &code, "Ala").await;
    let mut b = join(addr, &code, "Bartek").await;

    // Nothing to act on before the start.
    send(
        &mut a,
        json!({"type": "act", "move": {"kind": "announce", "own": {"stand": 0, "slot": 0}}}),
    )
    .await;
    assert_eq!(recv_type(&mut a, "error").await["code"], "not_running");
    send(&mut a, json!({"type": "start"})).await;

    let room = state.room(&code).unwrap();
    let mut n = 0;
    let over = loop {
        let sa = recv_type(&mut a, "state").await;
        let sb = recv_type(&mut b, "state").await;
        {
            let room = lock(&room);
            assert_no_leak(&sa, 0, &room);
            assert_no_leak(&sb, 1, &room);
        }
        if !sa["view"]["outcome"].is_null() {
            assert!(sa["legal"].as_array().unwrap().is_empty());
            assert_eq!(sa["waiting"], json!([]));
            break recv_type(&mut a, "game_over").await;
        }
        let active = sa["view"]["active"].as_u64().unwrap() as usize;
        assert_eq!(sa["waiting"], json!([active]));
        let (ws, state_of_active, other) = if active == 0 {
            (&mut a, &sa, &sb)
        } else {
            (&mut b, &sb, &sa)
        };
        assert!(other["legal"].as_array().unwrap().is_empty());
        let mv = choose(state_of_active, n);
        n += 1;
        send(ws, json!({"type": "act", "move": mv})).await;
        assert!(n < 400, "the game ends");
    };
    assert!(n >= 3, "the humans took turns ({n} moves)");
    assert!(over["outcome"]["result"].is_string());
    assert_eq!(over["scores"].as_array().unwrap().len(), 3);
    assert!(over.get("rows").is_none(), "the end reveals no hidden wire");
    let room = lock(&room);
    assert_eq!(room.info().status, server::protocol::RoomStatus::Over);
    assert!(room.wire_game().unwrap().outcome.is_some());
}

#[tokio::test]
async fn only_the_active_seat_may_act_and_moves_are_checked() {
    let (state, addr) = spawn_server(Duration::ZERO).await;
    let code = create_room(
        &state,
        json!({"game": "wire-coop", "seats": 2, "config": {"seed": 8}}),
    )
    .await;
    let mut a = join(addr, &code, "Ala").await;
    let mut b = join(addr, &code, "Bartek").await;
    send(&mut a, json!({"type": "start"})).await;
    let sa = recv_type(&mut a, "state").await;
    let sb = recv_type(&mut b, "state").await;
    let active = sa["view"]["active"].as_u64().unwrap();
    let (ws_active, ws_other, st) = if active == 0 {
        (&mut a, &mut b, &sa)
    } else {
        (&mut b, &mut a, &sb)
    };
    let mv = choose(st, 1);
    send(ws_other, json!({"type": "act", "move": mv})).await;
    assert_eq!(recv_type(ws_other, "error").await["code"], "not_your_turn");
    send(
        ws_active,
        json!({"type": "act", "move": {"kind": "teleport"}}),
    )
    .await;
    assert_eq!(recv_type(ws_active, "error").await["code"], "bad_request");
    send(
        ws_active,
        json!({"type": "act", "move": {"kind": "peek", "equipment": "example-spyglass",
            "target": {"stand": 1 - active, "slot": 0}}}),
    )
    .await;
    assert_eq!(recv_type(ws_active, "error").await["code"], "bad_request");
    send(
        ws_active,
        json!({"type": "act", "move": {"kind": "solo_cut", "wire": "number:99"}}),
    )
    .await;
    assert_eq!(recv_type(ws_active, "error").await["code"], "bad_request");
    // A guess while the setup marks are going on is illegal (and so would be
    // a target on the actor's own stand).
    send(
        ws_active,
        json!({"type": "act", "move": {"kind": "guess", "target": {"stand": 0, "slot": 0},
            "own": {"stand": 0, "slot": 0}}}),
    )
    .await;
    assert_eq!(recv_type(ws_active, "error").await["code"], "illegal_move");
    // A legal move goes through and the turn passes.
    send(ws_active, json!({"type": "act", "move": mv})).await;
    let next = recv_type(ws_active, "state").await;
    assert_eq!(next["step"], 1);
    assert_ne!(next["view"]["active"].as_u64().unwrap(), active);
}

#[tokio::test]
async fn one_human_plays_a_full_game_against_delayed_bots() {
    let (state, addr) = spawn_server(Duration::from_millis(2)).await;
    let code = create_room(
        &state,
        json!({"game": "wire-coop", "seats": 4, "bots": [1, 2, 3], "config": {
            "mission": "example-basic", "equipment": ["example-spyglass"], "seed": 21}}),
    )
    .await;
    let mut ws = join(addr, &code, "Tester").await;
    send(&mut ws, json!({"type": "start"})).await;

    let mut last_acted = None;
    let mut my_moves = 0;
    let mut bot_events = 0;
    let mut steps_seen = std::collections::BTreeSet::new();
    let over = loop {
        let m = recv(&mut ws).await;
        match m["type"].as_str().unwrap() {
            "state" => {
                let step = m["step"].as_u64().unwrap();
                steps_seen.insert(step);
                assert_eq!(m["view"]["player"], 0);
                // The own stands are fully visible, the others are not (four
                // players hold one stand each).
                let stands = m["view"]["stands"].as_array().unwrap();
                assert_eq!(m["view"]["owners"], json!([0, 1, 2, 3]));
                assert!(stands[0]
                    .as_array()
                    .unwrap()
                    .iter()
                    .all(|s| s["wire"].is_string()));
                // Another seat's face-down wire is only known after a look
                // of this seat (`peek` in the log).
                let known = stands[1..]
                    .iter()
                    .flat_map(|row| row.as_array().unwrap())
                    .filter(|s| s["state"] == "hidden" && s["wire"].is_string())
                    .count();
                let looks = m["view"]["log"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|e| e["type"] == "peek" && e["actor"] == 0)
                    .count();
                assert!(known <= looks, "{known} known wires, {looks} looks");
                bot_events = m["view"]["log"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|e| e["actor"].as_u64().is_some_and(|a| a != 0))
                    .count();
                if m["waiting"] == json!([0]) && last_acted != Some(step) {
                    last_acted = Some(step);
                    my_moves += 1;
                    send(
                        &mut ws,
                        json!({"type": "act", "move": choose(&m, my_moves)}),
                    )
                    .await;
                }
            }
            "game_over" => break m,
            "room" => {}
            other => panic!("unexpected message {other}: {m}"),
        }
    };
    assert!(my_moves >= 1);
    assert!(bot_events >= 1, "bot moves show up in the log");
    // Bots moved on their own: states arrived for steps the human did not cause.
    assert!(steps_seen.len() > my_moves);
    assert!(over["outcome"]["result"].is_string());
    assert_eq!(over["scores"].as_array().unwrap().len(), 4);
    let room = state.room(&code).unwrap();
    assert_eq!(
        lock(&room).info().status,
        server::protocol::RoomStatus::Over
    );
}

#[tokio::test]
async fn reconnecting_to_a_wire_coop_game_restores_the_view() {
    let (state, addr) = spawn_server(Duration::ZERO).await;
    let code = create_room(
        &state,
        json!({"game": "wire-coop", "seats": 3, "bots": [1, 2], "config": {"seed": 5}}),
    )
    .await;
    let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/api/ws"))
        .await
        .unwrap();
    send(&mut ws, json!({"type": "join", "room": code})).await;
    let token = recv_type(&mut ws, "joined").await["token"].clone();
    send(&mut ws, json!({"type": "start"})).await;
    let before = recv_type(&mut ws, "state").await;
    drop(ws);

    let (mut again, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/api/ws"))
        .await
        .unwrap();
    send(
        &mut again,
        json!({"type": "join", "room": code, "token": token}),
    )
    .await;
    recv_type(&mut again, "joined").await;
    let after = recv_type(&mut again, "state").await;
    assert_eq!(after["view"], before["view"]);
    assert_eq!(after["legal"], before["legal"]);
}
