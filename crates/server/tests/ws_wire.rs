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
    spawn_with_settings(Settings {
        bot_delay,
        ..Settings::default()
    }).await
}

async fn spawn_with_settings(settings: Settings) -> (AppState, SocketAddr) {
    let state = AppState::new(settings);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let app = router(state.clone());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (state, addr)
}

#[tokio::test]
async fn published_mission_parameters_are_used_and_pinned_when_a_room_is_created() {
    let file = std::env::temp_dir().join(format!("wire-mission-bundle-{}.json", std::process::id()));
    let values = |limit| json!({
        "number": 1, "title": "Test mission", "story": "Setup", "components": "Wires",
        "setup": "Deal", "rules": "Cut all wires", "min_players": 2, "max_players": 2,
        "wire_copies": 4, "failure_limit": limit
    });
    let colored = json!({
        "number": 2, "title": "Colored wires", "story": "Setup", "components": "Wires",
        "setup": "Deal", "rules": "Avoid the hazard", "min_players": 2, "max_players": 2,
        "wire_copies": 4, "hazard_copies": 1, "neutral_copies": 1, "failure_limit": 3
    });
    let bundle = |limit| json!({
        "format": "card-forge-game/1",
        "id": "test-game",
        "sets": ["base", "expansion:test"],
        "game": {"expansions": {"test": {"variants": [
            {"element": "missions", "base": "base-mission", "card": "test-mission"}
        ]}}},
        "elements": [
            {"id": "missions", "set": "base", "cards": [
                {"id": "base-mission", "values": values(1)},
                {"id": "test-mission", "set": "expansion:test", "values": values(limit)},
                {"id": "colored-test", "values": colored}
            ]},
            {"id": "helpers", "set": "base", "cards": [
                {"id": "helper-sapper", "values": {}},
                {"id": "helper-electrician", "set": "draft", "values": {}}
            ]},
            {"id": "equipment", "set": "base", "cards": [
                {"id": "example-spyglass", "values": {}}
            ]},
            {"id": "wires", "set": "base", "cards": [
                {"id": "wire-5", "values": {"number": 5}, "count": 4}
            ]},
            {"id": "markers", "set": "base", "cards": [
                {"id": "mark-5", "values": {"number": 5}, "count": 2}
            ]},
            {"id": "hazard-wires", "set": "base", "cards": [
                {"id": "hazard-1-5", "values": {"position": 1.5}, "count": 1}
            ]},
            {"id": "neutral-wires", "set": "base", "cards": [
                {"id": "neutral-1-25", "values": {"position": 1.25}, "count": 2}
            ]}
        ]
    });
    std::fs::write(&file, bundle(3).to_string()).unwrap();
    let (state, addr) = spawn_with_settings(Settings {
        wire_mission_bundle: Some(file.clone()), bot_delay: Duration::ZERO, ..Settings::default()
    }).await;
    let (_, catalog) = request(&state, "GET", "/api/games", None).await;
    let missions = catalog["games"][1]["options"]["missions"].as_array().unwrap();
    let mission = missions.iter().find(|row| row["id"] == "test-mission").unwrap();
    assert_eq!(mission["card_forge_deck"], "test-game-missions");
    let options = &catalog["games"][1]["options"];
    let find = |category: &str, id: &str| {
        options[category].as_array().unwrap().iter().find(|card| card["id"] == id).unwrap()
    };
    assert_eq!(find("helpers", "helper-sapper")["card_forge_deck"], "test-game-helpers");
    assert!(find("helpers", "helper-electrician")["card_forge_deck"].is_null());
    assert_eq!(find("equipment", "example-spyglass")["card_forge_deck"], "test-game-equipment");
    assert_eq!(options["card_forge_decks"]["wires"], "test-game-wires");
    assert_eq!(options["card_forge_decks"]["markers"], "test-game-markers");
    assert_eq!(options["card_forge_decks"]["hazard-wires"], "test-game-hazard-wires");
    assert_eq!(options["card_forge_decks"]["neutral-wires"], "test-game-neutral-wires");
    assert!(missions.iter().any(|row| row["id"] == "colored-test"));
    assert!(!missions.iter().any(|row| row["id"] == "base-mission"));
    let req = json!({"game": "wire-coop", "seats": 2, "bots": [1], "config": {"mission": "test-mission", "seed": 42}});
    let first = create_room(&state, req.clone()).await;
    std::fs::write(&file, bundle(5).to_string()).unwrap();
    let second = create_room(&state, req).await;
    for (room, limit) in [(first, 3), (second, 5)] {
        let mut ws = join(addr, &room, "Player").await;
        send(&mut ws, json!({"type": "start"})).await;
        assert_eq!(recv_type(&mut ws, "state").await["view"]["failure_limit"], limit);
    }
    let colored_room = create_room(&state, json!({"game": "wire-coop", "seats": 2, "config": {"mission": "colored-test"}})).await;
    assert!(!colored_room.is_empty());
    std::fs::remove_file(file).unwrap();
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
    // The helper card: its double detector is a main action.
    let detectors: Vec<&Value> = legal
        .iter()
        .filter(|m| m["kind"] == "double_detector")
        .collect();
    if n % 4 == 1 && !detectors.is_empty() {
        return detectors[n % detectors.len()].clone();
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
            // Tokens are public; a token that may not show the true type
            // (setup marks under `mark_value: adjacent`) hides the wire.
            let exact = real[i].mark.is_none_or(|m| m.exact);
            let allowed = game.owners[p] == seat
                || state == "cut"
                || (state == "marked" && exact)
                || game.peeked(seat, at);
            match real[i].mark {
                Some(m) => assert_eq!(
                    slot["mark"],
                    json!({"wire": game.wires[m.value].key, "exact": m.exact}),
                    "mark of wire {p}/{i}"
                ),
                None => assert!(slot["mark"].is_null(), "mark of wire {p}/{i}"),
            }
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
    let stand_of = |m: &Value, field: &str| m[field]["stand"].as_u64().unwrap() as usize;
    for m in state["legal"].as_array().unwrap() {
        match m["kind"].as_str().unwrap() {
            "guess" => {
                assert_ne!(game.owners[stand_of(m, "target")], seat);
                assert_eq!(game.owners[stand_of(m, "own")], seat);
            }
            "double_detector" => {
                // Two different wires on one stand of another seat.
                assert_eq!(stand_of(m, "a"), stand_of(m, "b"));
                assert_ne!(m["a"]["slot"], m["b"]["slot"]);
                assert_ne!(game.owners[stand_of(m, "a")], seat);
                assert_eq!(game.owners[stand_of(m, "own")], seat);
            }
            "mark" => assert_eq!(game.owners[stand_of(m, "own")], seat),
            _ => {}
        }
    }
    // Helpers are public: one per seat, with the uses left.
    let helpers = view["helpers"].as_array().unwrap();
    assert_eq!(helpers.len(), game.players);
    for (p, h) in helpers.iter().enumerate() {
        assert_eq!(h["seat"], p);
        assert_eq!(h["uses"], 1);
        assert_eq!(h["uses_left"], u32::from(!game.helper_used[p]));
        assert_eq!(h["used"], game.helper_used[p]);
        assert_eq!(
            h["side"],
            if game.helper_used[p] { "back" } else { "front" }
        );
    }
    // The setup marking: whose turn, who has marked, pool counts.
    assert_eq!(view["marking"], game.marking);
    let marked = view["marked"].as_array().unwrap();
    assert_eq!(marked.len(), game.players);
    if game.marking {
        assert_eq!(view["active"], game.active);
        assert!(marked[game.active..].iter().all(|m| *m == false));
        assert!(state["legal"]
            .as_array()
            .unwrap()
            .iter()
            .all(|m| m["kind"] == "mark"));
    } else if game.rules.setup_marks {
        assert!(marked.iter().all(|m| *m == true));
    }
    for (key, left) in view["tokens_left"].as_object().unwrap() {
        assert!(left.as_u64().unwrap() <= 2, "{key} has at most 2 tokens");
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
    // Mission cards: number, Polish title and the two sides, sorted by number.
    let numbers: Vec<u64> = missions
        .iter()
        .map(|m| m["number"].as_u64().unwrap())
        .collect();
    assert!(numbers.windows(2).all(|w| w[0] < w[1]), "{numbers:?}");
    assert_eq!(numbers[0], 1);
    for m in missions {
        assert!(!m["title"].as_str().unwrap().is_empty());
        assert!(!m["card"]["front"].as_str().unwrap().is_empty());
        assert!(!m["card"]["back"].as_str().unwrap().is_empty());
    }
    let helpers = wire["options"]["helpers"].as_array().unwrap();
    assert!(!helpers.is_empty());
    assert!(helpers.iter().all(|h| h["id"].is_string()
        && h["name"].is_string()
        && h["description"].is_string()
        && h["effect"]["type"] == "double_detector"));
    let equipment = wire["options"]["equipment"].as_array().unwrap();
    assert!(equipment.iter().any(|c| c["id"] == "example-spyglass"));
    assert!(equipment.iter().all(|c| c["effect"]["type"].is_string()));
    // Numbered cards, some with an unlock condition.
    assert!(equipment.iter().all(|c| c["number"].is_u64()));
    let probe = equipment
        .iter()
        .find(|c| c["id"] == "example-parity-probe")
        .unwrap();
    assert_eq!(probe["unlock"], json!({"cut": {"value": 1, "count": 2}}));
    assert!(equipment
        .iter()
        .any(|c| c["id"] == "example-spyglass" && c["unlock"].is_null()));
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
    assert!(info.get("seed").is_none(), "the seed stays private");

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

/// Plays a whole game of `seats` seats with one human (seat 0) and bots over a
/// real WebSocket and checks every message the human gets. Returns the last
/// `state`, the `game_over` message and every `state` seen.
async fn play_against_bots(seats: usize, seed: u64) -> (Value, Value, Vec<Value>) {
    let (state, addr) = spawn_server(Duration::ZERO).await;
    let bots: Vec<usize> = (1..seats).collect();
    let code = create_room(
        &state,
        json!({"game": "wire-coop", "seats": seats, "bots": bots, "config": {
            "mission": "example-basic", "equipment": ["example-spyglass"], "seed": seed}}),
    )
    .await;
    let mut ws = join(addr, &code, "Tester").await;
    send(&mut ws, json!({"type": "start"})).await;
    let room = state.room(&code).unwrap();

    let mut my_moves = 0;
    let mut acted_at = None;
    let mut last = Value::Null;
    let mut seen = Vec::new();
    let over = loop {
        let m = recv(&mut ws).await;
        match m["type"].as_str().unwrap() {
            "state" => {
                {
                    let room = lock(&room);
                    // With no bot delay every bot moves inside the call that
                    // needs it, so the deal can be compared whenever the log
                    // has not moved on since this message.
                    if room.wire_game().unwrap().log.len() == m["view"]["log_len"] {
                        assert_no_leak(&m, 0, &room);
                    }
                }
                let step = m["step"].as_u64().unwrap();
                if m["waiting"] == json!([0]) && acted_at != Some(step) {
                    acted_at = Some(step);
                    my_moves += 1;
                    send(
                        &mut ws,
                        json!({"type": "act", "move": choose(&m, my_moves)}),
                    )
                    .await;
                }
                seen.push(m.clone());
                last = m;
            }
            "game_over" => break m,
            "room" => {}
            other => panic!("unexpected message {other}: {m}"),
        }
        assert!(my_moves < 400, "the game ends");
    };
    assert!(my_moves >= 2, "the human moved ({my_moves})");
    assert!(over["outcome"]["result"].is_string());
    assert_eq!(over["scores"].as_array().unwrap().len(), seats);
    assert_eq!(
        lock(&room).info().status,
        server::protocol::RoomStatus::Over
    );
    (last, over, seen)
}

/// The setup marks come first, one per seat in seat order; then the game runs.
fn assert_marks_in_seat_order(last: &Value, seats: usize) {
    let log = last["view"]["log"].as_array().unwrap();
    let marks: Vec<u64> = log
        .iter()
        .filter(|e| e["type"] == "mark")
        .map(|e| e["actor"].as_u64().unwrap())
        .collect();
    assert_eq!(marks, (0..seats as u64).collect::<Vec<_>>());
    let first_other = log.iter().position(|e| e["type"] != "mark");
    assert!(
        first_other.is_none_or(|i| i == seats),
        "no action before the last mark"
    );
    assert_eq!(last["view"]["marking"], false);
    assert_eq!(last["view"]["marked"], json!(vec![true; seats]));
}

#[tokio::test]
async fn a_two_player_room_with_a_bot_plays_to_the_end() {
    let (last, _over, seen) = play_against_bots(2, 12).await;
    // Four stands: seat 0 holds 0 and 2, seat 1 holds 1 and 3.
    assert_eq!(last["view"]["owners"], json!([0, 1, 0, 1]));
    assert_eq!(last["view"]["stands"].as_array().unwrap().len(), 4);
    assert_marks_in_seat_order(&last, 2);
    // The helper card offers its double detector to the human at some point.
    assert!(seen.iter().any(|m| m["legal"]
        .as_array()
        .unwrap()
        .iter()
        .any(|l| l["kind"] == "double_detector")));
    // The first state shows the marking phase to the captain.
    let first = &seen[0];
    assert_eq!(first["view"]["marking"], true);
    assert_eq!(first["view"]["active"], 0);
    assert_eq!(first["waiting"], json!([0]));
    assert_eq!(first["view"]["marked"], json!([false, false]));
    assert!(first["legal"]
        .as_array()
        .unwrap()
        .iter()
        .all(|m| m["kind"] == "mark"));
}

#[tokio::test]
async fn a_three_player_room_with_bots_plays_to_the_end() {
    let (last, _over, seen) = play_against_bots(3, 31).await;
    // Four stands: the captain holds stands 0 and 3.
    assert_eq!(last["view"]["owners"], json!([0, 1, 2, 0]));
    assert_eq!(last["view"]["stands"].as_array().unwrap().len(), 4);
    assert_marks_in_seat_order(&last, 3);
    // Both stands of the captain are fully visible to the captain.
    let stands = last["view"]["stands"].as_array().unwrap();
    for st in [0, 3] {
        assert!(stands[st]
            .as_array()
            .unwrap()
            .iter()
            .all(|s| s["wire"].is_string()));
    }
    assert!(seen
        .iter()
        .all(|m| m["view"]["owners"] == json!([0, 1, 2, 0])));
}

#[tokio::test]
async fn setup_marks_respect_the_token_pool() {
    use engine::Game;
    // Find a deal where all three seats hold a wire of one value (the pool
    // has two tokens per value): the third seat cannot mark that value.
    type Spots = std::collections::BTreeMap<u32, (usize, usize)>;
    let config = wire_coop::Config::builtin_mission("example-basic").unwrap();
    let mut found = None;
    for seed in 0..500u64 {
        let game = wire_coop::WireCoop::new_game(&config, 3, seed).unwrap();
        if !game.marking || game.active != 0 {
            continue;
        }
        let mut spots: Vec<Spots> = vec![Spots::new(); 3];
        for (st, row) in game.stands.iter().enumerate() {
            for (i, slot) in row.iter().enumerate() {
                if let Some(v) = game.wires[slot.wire].value {
                    spots[game.owners[st]].entry(v).or_insert((st, i));
                }
            }
        }
        if let Some(v) = spots[0]
            .keys()
            .find(|v| spots[1].contains_key(v) && spots[2].contains_key(v))
        {
            found = Some((seed, *v, spots[0][v], spots[1][v], spots[2][v]));
            break;
        }
    }
    let (seed, value, s0, s1, s2) = found.expect("a suitable deal");
    let key = format!("number:{value}");

    let (state, addr) = spawn_server(Duration::ZERO).await;
    let code = create_room(
        &state,
        json!({"game": "wire-coop", "seats": 3, "config": {
            "mission": "example-basic", "seed": seed}}),
    )
    .await;
    let mut a = join(addr, &code, "Ala").await;
    let mut b = join(addr, &code, "Bartek").await;
    let mut c = join(addr, &code, "Celina").await;
    send(&mut a, json!({"type": "start"})).await;
    let place = |(stand, slot): (usize, usize)| json!({"stand": stand, "slot": slot});
    let mark =
        |s: (usize, usize)| json!({"type": "act", "move": {"kind": "mark", "own": place(s)}});

    let sa = recv_type(&mut a, "state").await;
    assert_eq!(sa["view"]["marking"], true);
    assert_eq!(sa["view"]["tokens_left"][&key], 2);
    assert!(sa["legal"]
        .as_array()
        .unwrap()
        .contains(&json!({"kind": "mark", "own": place(s0)})));
    // Only the active seat may mark.
    send(&mut b, mark(s1)).await;
    assert_eq!(recv_type(&mut b, "error").await["code"], "not_your_turn");
    send(&mut a, mark(s0)).await;

    let sb = recv_type(&mut b, "state").await;
    assert_eq!(sb["view"]["active"], 1);
    assert_eq!(sb["view"]["marked"], json!([true, false, false]));
    assert_eq!(sb["view"]["tokens_left"][&key], 1);
    // The marked wire is public: seat 1 sees the value on seat 0's stand.
    assert_eq!(sb["view"]["stands"][s0.0][s0.1]["state"], "marked");
    assert_eq!(sb["view"]["stands"][s0.0][s0.1]["wire"], key);
    send(&mut b, mark(s1)).await;

    let sc = loop {
        let m = recv_type(&mut c, "state").await;
        if m["step"] == 2 {
            break m;
        }
    };
    assert_eq!(sc["view"]["active"], 2);
    assert_eq!(sc["view"]["marked"], json!([true, true, false]));
    assert_eq!(sc["view"]["tokens_left"][&key], 0);
    // The pool of the value is empty: no legal mark names it, and sending
    // one anyway is refused.
    let legal = sc["legal"].as_array().unwrap();
    assert!(!legal.is_empty());
    assert!(!legal.contains(&json!({"kind": "mark", "own": place(s2)})));
    for m in legal {
        assert_eq!(m["kind"], "mark");
        let at = &m["own"];
        let shown = &sc["view"]["stands"][at["stand"].as_u64().unwrap() as usize]
            [at["slot"].as_u64().unwrap() as usize];
        assert_ne!(shown["wire"], key, "{m}");
        assert_eq!(shown["state"], "hidden");
    }
    send(&mut c, mark(s2)).await;
    assert_eq!(recv_type(&mut c, "error").await["code"], "illegal_move");
    // A mark of another value works and ends the setup.
    send(&mut c, json!({"type": "act", "move": legal[0].clone()})).await;
    let after = loop {
        let m = recv_type(&mut a, "state").await;
        if m["step"] == 3 {
            break m;
        }
    };
    assert_eq!(after["view"]["marking"], false);
    assert_eq!(after["view"]["marked"], json!([true, true, true]));
    assert_eq!(after["view"]["tokens_left"][&key], 0);
    let room = state.room(&code).unwrap();
    let room = lock(&room);
    assert_no_leak(&after, 0, &room);
}

/// A seed of a two-seat game of `mission` where seat 0 marks first, takes the
/// first turn and holds a wire of `value` at `own` while seat 1 holds another
/// one at `target`: a guess there is a sure hit.
fn find_pair(mission: &str, value: u32) -> (u64, (usize, usize), (usize, usize)) {
    use engine::Game;
    let config = wire_coop::Config::builtin_mission(mission).unwrap();
    for seed in 0..2000u64 {
        let game = wire_coop::WireCoop::new_game(&config, 2, seed).unwrap();
        if !game.marking || game.start != 0 {
            continue;
        }
        let spot_of = |seat: usize| {
            game.stands.iter().enumerate().find_map(|(st, row)| {
                if game.owners[st] != seat {
                    return None;
                }
                row.iter()
                    .position(|s| game.wires[s.wire].value == Some(value))
                    .map(|i| (st, i))
            })
        };
        if let (Some(own), Some(target)) = (spot_of(0), spot_of(1)) {
            return (seed, own, target);
        }
    }
    panic!("no suitable deal");
}

/// The next `state` of `ws` with at least this `step`.
async fn state_from(ws: &mut Ws, step: u64) -> Value {
    loop {
        let m = recv_type(ws, "state").await;
        if m["step"].as_u64().unwrap() >= step {
            return m;
        }
    }
}

#[tokio::test]
async fn marks_stay_in_their_slots_after_a_cut_and_the_owner_sees_them() {
    let (seed, own, target) = find_pair("example-basic", 5);
    let (state, addr) = spawn_server(Duration::ZERO).await;
    let code = create_room(
        &state,
        json!({"game": "wire-coop", "seats": 2, "config": {
            "mission": "example-basic", "seed": seed}}),
    )
    .await;
    let mut a = join(addr, &code, "Ala").await;
    let mut b = join(addr, &code, "Bartek").await;
    send(&mut a, json!({"type": "start"})).await;
    let place = |(stand, slot): (usize, usize)| json!({"stand": stand, "slot": slot});
    let key = "number:5";

    // Seat 0 marks the wire that a later guess will cut.
    let first = state_from(&mut a, 0).await;
    assert_eq!(first["view"]["marking"], true);
    send(
        &mut a,
        json!({"type": "act", "move": {"kind": "mark", "own": place(own)}}),
    )
    .await;
    let sb = state_from(&mut b, 1).await;
    let expected = json!({"wire": key, "exact": true});
    // Everybody sees the mark, the owner too.
    assert_eq!(sb["view"]["stands"][own.0][own.1]["mark"], expected);
    let sa = state_from(&mut a, 1).await;
    assert_eq!(sa["view"]["stands"][own.0][own.1]["mark"], expected);
    assert_eq!(sa["view"]["stands"][own.0][own.1]["wire"], key);
    // A wire without a token has no mark.
    assert!(sa["view"]["stands"][target.0][target.1]["mark"].is_null());
    let legal = sb["legal"].as_array().unwrap();
    send(&mut b, json!({"type": "act", "move": legal[0].clone()})).await;

    // Seat 0 cuts the marked wire with a guess at seat 1's 5.
    let turn = state_from(&mut a, 2).await;
    assert_eq!(turn["view"]["marking"], false);
    assert_eq!(turn["waiting"], json!([0]));
    send(
        &mut a,
        json!({"type": "act", "move": {"kind": "guess", "target": place(target),
            "own": place(own)}}),
    )
    .await;
    for ws in [&mut a, &mut b] {
        let s = state_from(ws, 3).await;
        let slot = &s["view"]["stands"][own.0][own.1];
        assert_eq!(slot["state"], "cut");
        assert_eq!(slot["wire"], key);
        assert_eq!(slot["mark"], expected, "the token stays on the cut wire");
        let seat = s["view"]["player"].as_u64().unwrap() as usize;
        let shared = state.room(&code).unwrap();
        let room = lock(&shared);
        assert_no_leak(&s, seat, &room);
    }
}

#[tokio::test]
async fn locked_equipment_is_not_legal_until_its_condition_holds() {
    // example-parity-probe unlocks with two cut wires of value 1.
    let (seed, own, target) = find_pair("example-basic", 1);
    let (state, addr) = spawn_server(Duration::ZERO).await;
    let code = create_room(
        &state,
        json!({"game": "wire-coop", "seats": 2, "config": {
            "mission": "example-basic", "equipment": ["example-parity-probe"], "seed": seed}}),
    )
    .await;
    let mut a = join(addr, &code, "Ala").await;
    let mut b = join(addr, &code, "Bartek").await;
    send(&mut a, json!({"type": "start"})).await;
    let place = |(stand, slot): (usize, usize)| json!({"stand": stand, "slot": slot});
    let is_probe = |m: &Value| m["kind"] == "reveal_parity";

    // Seat 0 marks anything, then seat 1.
    let first = state_from(&mut a, 0).await;
    let card = &first["view"]["equipment"][0];
    assert_eq!(card["id"], "example-parity-probe");
    assert_eq!(card["number"], 1);
    assert_eq!(card["unlock"], json!({"cut": {"value": 1, "count": 2}}));
    assert_eq!(card["unlocked"], false);
    assert_eq!(card["progress"], json!({"have": 0, "need": 2}));
    let mark = first["legal"][0].clone();
    send(&mut a, json!({"type": "act", "move": mark})).await;
    let sb = state_from(&mut b, 1).await;
    send(
        &mut b,
        json!({"type": "act", "move": sb["legal"][0].clone()}),
    )
    .await;

    // The card is locked: it is not among the legal moves, and playing it
    // anyway is refused.
    let turn = state_from(&mut a, 2).await;
    assert_eq!(turn["waiting"], json!([0]));
    assert_eq!(turn["view"]["equipment"][0]["unlocked"], false);
    assert!(!turn["legal"].as_array().unwrap().iter().any(is_probe));
    send(
        &mut a,
        json!({"type": "act", "move": {"kind": "reveal_parity",
            "equipment": "example-parity-probe", "target": place(target)}}),
    )
    .await;
    assert_eq!(recv_type(&mut a, "error").await["code"], "illegal_move");

    // Cutting a pair of 1s unlocks it for the next turn.
    send(
        &mut a,
        json!({"type": "act", "move": {"kind": "guess", "target": place(target),
            "own": place(own)}}),
    )
    .await;
    let next = state_from(&mut b, 3).await;
    let card = &next["view"]["equipment"][0];
    assert_eq!(card["unlocked"], true);
    assert_eq!(card["progress"], json!({"have": 2, "need": 2}));
    assert_eq!(
        next["view"]["track"]["numbers"][0],
        json!({"value": 1, "total": 4, "cut": 2})
    );
    assert_eq!(next["waiting"], json!([1]));
    assert!(next["legal"].as_array().unwrap().iter().any(is_probe));
}

#[tokio::test]
async fn adjacent_marks_show_a_value_one_off_and_hide_the_wire() {
    let (state, addr) = spawn_server(Duration::ZERO).await;
    let code = create_room(
        &state,
        json!({"game": "wire-coop", "seats": 2, "config": {
            "mission": "example-adjacent", "seed": 17}}),
    )
    .await;
    let mut a = join(addr, &code, "Ala").await;
    let mut b = join(addr, &code, "Bartek").await;
    send(&mut a, json!({"type": "start"})).await;
    let first = state_from(&mut a, 0).await;
    assert_eq!(first["view"]["rules"]["mark_value"], "adjacent");
    // The plain mark is always offered; the false ones carry `shows`.
    let legal = first["legal"].as_array().unwrap();
    assert!(legal.iter().any(|m| m.get("shows").is_none()));
    assert!(legal.iter().any(|m| m.get("shows").is_some()));
    let wire_at = |s: &Value, m: &Value| {
        let at = &m["own"];
        s["view"]["stands"][at["stand"].as_u64().unwrap() as usize]
            [at["slot"].as_u64().unwrap() as usize]["wire"]
            .as_str()
            .unwrap()
            .to_string()
    };
    let number = |key: &str| key.strip_prefix("number:").unwrap().parse::<i32>().unwrap();

    // A value two steps away, an unknown key and a value in no-one's reach.
    let m0 = legal[0].clone();
    let own_key = wire_at(&first, &m0);
    let far = if number(&own_key) <= 10 {
        format!("number:{}", number(&own_key) + 2)
    } else {
        format!("number:{}", number(&own_key) - 2)
    };
    for (shows, code) in [(far.as_str(), "illegal_move"), ("number:99", "bad_request")] {
        let mut mv = m0.clone();
        mv["shows"] = json!(shows);
        send(&mut a, json!({"type": "act", "move": mv})).await;
        assert_eq!(recv_type(&mut a, "error").await["code"], code, "{shows}");
    }
    // Showing the wire's own value is the plain mark, but nobody can tell it
    // was a true one: the token is not `exact` under this rule.
    let mut mv = m0.clone();
    mv["shows"] = json!(own_key);
    send(&mut a, json!({"type": "act", "move": mv})).await;
    let at = &m0["own"];
    let (st, sl) = (
        at["stand"].as_u64().unwrap() as usize,
        at["slot"].as_u64().unwrap() as usize,
    );
    let sa = state_from(&mut a, 1).await;
    assert_eq!(
        sa["view"]["stands"][st][sl]["mark"],
        json!({"wire": own_key, "exact": false})
    );

    // Seat 1 shows another value: its wire stays hidden from seat 0.
    let sb = state_from(&mut b, 1).await;
    let m1 = sb["legal"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m.get("shows").is_some())
        .unwrap()
        .clone();
    let real = wire_at(&sb, &m1);
    assert_ne!(m1["shows"], json!(real));
    assert_eq!(
        (number(m1["shows"].as_str().unwrap()) - number(&real)).abs(),
        1
    );
    send(&mut b, json!({"type": "act", "move": m1.clone()})).await;
    let sa = state_from(&mut a, 2).await;
    let sb = state_from(&mut b, 2).await;
    let at = &m1["own"];
    let (st, sl) = (
        at["stand"].as_u64().unwrap() as usize,
        at["slot"].as_u64().unwrap() as usize,
    );
    let expected = json!({"wire": m1["shows"], "exact": false});
    for s in [&sa, &sb] {
        assert_eq!(s["view"]["stands"][st][sl]["state"], "marked");
        assert_eq!(s["view"]["stands"][st][sl]["mark"], expected);
    }
    assert!(
        sa["view"]["stands"][st][sl]["wire"].is_null(),
        "hidden from seat 0"
    );
    assert_eq!(
        sb["view"]["stands"][st][sl]["wire"],
        json!(real),
        "the owner knows"
    );
    let shared = state.room(&code).unwrap();
    let room = lock(&shared);
    assert_no_leak(&sa, 0, &room);
    assert_no_leak(&sb, 1, &room);
}

#[tokio::test]
async fn the_state_carries_the_progress_track_and_the_helper_cards() {
    let (state, addr) = spawn_server(Duration::ZERO).await;
    let code = create_room(
        &state,
        json!({"game": "wire-coop", "seats": 3, "bots": [1, 2], "config": {
            "mission": "example-hazard", "seed": 3}}),
    )
    .await;
    let mut ws = join(addr, &code, "Ala").await;
    send(&mut ws, json!({"type": "start"})).await;
    let first = state_from(&mut ws, 0).await;
    let track = &first["view"]["track"];
    // Every value from 1 to 12: how many wires of it are in play, how many cut.
    let numbers = track["numbers"].as_array().unwrap();
    assert_eq!(numbers.len(), 12);
    for (i, n) in numbers.iter().enumerate() {
        assert_eq!(*n, json!({"value": i + 1, "total": 4, "cut": 0}));
    }
    // The special wires with their sort positions between the numbers.
    assert_eq!(
        track["specials"],
        json!([
            {"wire": "hazard:3.5", "kind": "hazard", "pos": 3.5, "total": 1,
             "cut": 0, "revealed": 0, "ends_game_on_cut": true},
            {"wire": "hazard:8.5", "kind": "hazard", "pos": 8.5, "total": 1,
             "cut": 0, "revealed": 0, "ends_game_on_cut": true},
        ])
    );
    // One helper card per seat, all unused (front side up).
    let helpers = first["view"]["helpers"].as_array().unwrap();
    assert_eq!(helpers.len(), 3);
    for (seat, h) in helpers.iter().enumerate() {
        assert_eq!(h["seat"], seat);
        assert_eq!((&h["used"], &h["side"]), (&json!(false), &json!("front")));
    }
    assert_eq!(first["view"]["rules"]["mark_value"], "exact");
}
