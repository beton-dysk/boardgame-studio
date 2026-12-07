//! The server with a card-forge bundle file: fallbacks, reload only while no
//! game runs, `GET /api/cards`. One test, because the active cards are
//! process-wide. Needs Python 3 (`$PYTHON`, else `python3`).

use axum::body::Body;
use axum::http::Request;
use http_body_util::BodyExt;
use serde_json::{json, Value};
use server::protocol::{CreateRoom, RoomStatus};
use server::room::{Conn, Room};
use server::{lock, router, AppState, Settings};
use std::path::Path;
use std::process::Command;
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc::unbounded_channel;
use tower::ServiceExt;

fn bundle() -> Value {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../civ-draft/tools");
    let python = std::env::var("PYTHON").unwrap_or_else(|_| "python3".into());
    let output = Command::new(python)
        .arg("-I")
        .arg(dir.join("cardforge_bundle.py"))
        .arg("to-bundle")
        .arg(dir.join("fixtures/dictionary.json"))
        .output()
        .expect("Python 3 is needed; set PYTHON");
    assert!(output.status.success(), "to-bundle failed");
    serde_json::from_slice(&output.stdout).expect("bundle JSON")
}

/// The bundle with every copy of the Baths costing `coins`.
fn with_baths_cost(coins: u8) -> String {
    let mut b = bundle();
    for c in b["elements"][0]["cards"].as_array_mut().unwrap() {
        if c["values"]["key"] == "Baths" {
            c["values"]["cost"] = json!({ "coin": coins });
        }
    }
    b.to_string()
}

async fn baths_cost(state: &AppState) -> Value {
    let request = Request::get("/api/cards").body(Body::empty()).unwrap();
    let response = router(state.clone()).oneshot(request).await.unwrap();
    assert_eq!(response.status(), 200);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let body: Value = serde_json::from_slice(&body).unwrap();
    let cards = body["cards"].as_array().unwrap();
    cards.iter().find(|c| c["key"] == "Baths").unwrap()["cost"].clone()
}

/// A started `civ-draft` room: seat 0 is the (connection 1) human.
fn start_game(state: &AppState) -> Arc<Mutex<Room>> {
    let req = CreateRoom {
        game: Some("civ-draft".into()),
        seats: 3,
        bots: vec![1, 2],
        ..CreateRoom::default()
    };
    let code = state.create_room(&req).unwrap().room;
    let room = state.room(&code).unwrap();
    let (tx, _rx) = unbounded_channel();
    let mut r = lock(&room);
    r.join(None, None, Conn { id: 1, tx }).unwrap();
    r.start(0, 1).unwrap();
    drop(r);
    room
}

fn finish(room: &Arc<Mutex<Room>>) {
    let mut r = lock(room);
    while r.status() == RoomStatus::Playing {
        let mv = r.messages_for(0)[0]["legal"][0].clone();
        r.act(0, 1, mv).unwrap();
    }
}

#[tokio::test]
async fn the_bundle_applies_to_the_next_game_started_while_idle() {
    let file = std::env::temp_dir().join(format!("card-bundle-{}.json", std::process::id()));
    let _ = std::fs::remove_file(&file);
    let state = AppState::new(Settings {
        card_bundle: Some(file.clone()),
        ..Settings::default()
    });
    let builtin = json!({ "stone": 1 });

    // Missing, then broken: the built-in cards, and games still start.
    finish(&start_game(&state));
    assert_eq!(baths_cost(&state).await, builtin);
    std::fs::write(&file, "{ not a bundle").unwrap();
    finish(&start_game(&state));
    assert_eq!(baths_cost(&state).await, builtin);

    // A change never reaches a running game, nor games started beside it.
    let running = start_game(&state);
    std::fs::write(&file, with_baths_cost(2)).unwrap();
    let beside = start_game(&state);
    assert_eq!(baths_cost(&state).await, builtin);
    finish(&running);
    let third = start_game(&state);
    assert_eq!(baths_cost(&state).await, builtin);
    finish(&beside);
    finish(&third);
    let scores = lock(&running).messages_for(0)[1].clone();
    assert_eq!(scores["type"], "game_over");

    // All idle: the next game gets the new cost.
    let next = start_game(&state);
    assert_eq!(baths_cost(&state).await, json!({ "coin": 2 }));
    // Finished games keep their result.
    assert_eq!(lock(&running).messages_for(0)[1], scores);
    finish(&next);

    // Broken or removed afterwards: the current cards stay.
    std::fs::write(&file, "[]").unwrap();
    finish(&start_game(&state));
    assert_eq!(baths_cost(&state).await, json!({ "coin": 2 }));
    std::fs::remove_file(&file).unwrap();
    finish(&start_game(&state));
    assert_eq!(baths_cost(&state).await, json!({ "coin": 2 }));

    // An expired room does not block the reload for ever.
    let expiring = AppState::new(Settings {
        room_idle: std::time::Duration::ZERO,
        card_bundle: Some(file.clone()),
        ..Settings::default()
    });
    drop(start_game(&expiring));
    std::fs::write(&file, with_baths_cost(3)).unwrap();
    assert_eq!(expiring.reap(), 1);
    finish(&start_game(&expiring));
    assert_eq!(baths_cost(&expiring).await, json!({ "coin": 3 }));

    // A server starting with the file has its cards before any game.
    std::fs::write(&file, with_baths_cost(4)).unwrap();
    let fresh = AppState::new(Settings {
        card_bundle: Some(file.clone()),
        ..Settings::default()
    });
    assert_eq!(baths_cost(&fresh).await, json!({ "coin": 4 }));
    let _ = std::fs::remove_file(&file);
}
