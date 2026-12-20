//! `/api/lab` over the router (tower `oneshot`, no sockets): password gate,
//! run lifecycle, persistence across a restart, deterministic game logs.

use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use server::lab::LabSettings;
use server::{router, AppState, Settings};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use tower::ServiceExt;

const PASSWORD: &str = "correct horse";

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("bgs-lab-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn lab_settings(dir: &Path) -> LabSettings {
    let mut l = LabSettings::new(dir, PASSWORD);
    l.threads = 2;
    l.build_id = "test-build-1".into();
    l
}

fn app_with(lab: LabSettings) -> (AppState, axum::Router) {
    let state = AppState::new(Settings {
        lab: Some(lab),
        ..Settings::default()
    });
    let app = router(state.clone());
    (state, app)
}

struct Reply {
    status: StatusCode,
    headers: axum::http::HeaderMap,
    body: Value,
}

async fn send(app: &axum::Router, method: &str, uri: &str, auth: Option<&str>, body: Option<Value>) -> Reply {
    let mut req = Request::builder().method(method).uri(uri);
    if let Some(a) = auth {
        req = req.header("x-lab-password", a);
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
    let headers = resp.headers().clone();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    Reply {
        status,
        headers,
        body,
    }
}

async fn get(app: &axum::Router, uri: &str) -> Reply {
    send(app, "GET", uri, Some(PASSWORD), None).await
}

async fn post(app: &axum::Router, uri: &str, body: Value) -> Reply {
    send(app, "POST", uri, Some(PASSWORD), Some(body)).await
}

/// Profile ids of game `game` from `GET /api/lab/games`.
async fn profiles_of(app: &axum::Router, game: &str) -> Vec<String> {
    let r = get(app, "/api/lab/games").await;
    assert_eq!(r.status, StatusCode::OK);
    let schema = r.body["games"]
        .as_array()
        .unwrap()
        .iter()
        .find(|g| g["game"] == game)
        .unwrap_or_else(|| panic!("no schema for {game}"));
    schema["profiles"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["id"].as_str().unwrap().to_string())
        .collect()
}

fn scenario(game: &str, players: usize, profiles: &[String], games: u64, seed: u64) -> Value {
    json!({
        "game": game,
        "players": players,
        "options": {},
        "profiles": (0..players).map(|i| profiles[i % profiles.len()].clone()).collect::<Vec<_>>(),
        "seat_rotation": true,
        "games": games,
        "seed": seed,
    })
}

async fn wait_for(app: &axum::Router, id: &str, status: &str) -> Value {
    let start = Instant::now();
    loop {
        let r = get(app, &format!("/api/lab/runs/{id}")).await;
        assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
        if r.body["status"] == status {
            return r.body;
        }
        assert!(
            start.elapsed() < Duration::from_secs(120),
            "run {id} did not reach {status}: {}",
            r.body
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

async fn run_to_end(app: &axum::Router, sc: Value) -> String {
    let r = post(app, "/api/lab/runs", sc).await;
    assert_eq!(r.status, StatusCode::ACCEPTED, "{:?}", r.body);
    let id = r.body["id"].as_str().unwrap().to_string();
    wait_for(app, &id, "done").await;
    id
}

#[tokio::test]
async fn lab_is_disabled_without_password() {
    let app = router(AppState::new(Settings::default()));
    for (m, uri) in [("GET", "/api/lab/games"), ("POST", "/api/lab/login"), ("GET", "/api/lab/runs")] {
        let r = send(&app, m, uri, Some(PASSWORD), None).await;
        assert_eq!(r.status, StatusCode::NOT_FOUND, "{uri}");
    }
    // Blank password counts as unset.
    let mut l = LabSettings::new(temp_dir("blank"), "");
    l.threads = 1;
    let (state, app) = app_with(l);
    assert!(state.lab().is_none());
    assert_eq!(get(&app, "/api/lab/games").await.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn unauthenticated_requests_are_rejected() {
    let dir = temp_dir("auth");
    let (_state, app) = app_with(lab_settings(&dir));
    let routes = [
        ("GET", "/api/lab/games"),
        ("POST", "/api/lab/runs"),
        ("GET", "/api/lab/runs"),
        ("GET", "/api/lab/runs/abc"),
        ("DELETE", "/api/lab/runs/abc"),
        ("POST", "/api/lab/runs/abc/cancel"),
        ("GET", "/api/lab/runs/abc/games"),
        ("GET", "/api/lab/runs/abc/games/1/log"),
        ("GET", "/api/lab/compare?a=x&b=y"),
    ];
    for (m, uri) in routes {
        let none = send(&app, m, uri, None, None).await;
        assert_eq!(none.status, StatusCode::UNAUTHORIZED, "{m} {uri}");
        assert_eq!(none.body["code"], "unauthorized");
        let wrong = send(&app, m, uri, Some("nope"), None).await;
        assert_eq!(wrong.status, StatusCode::UNAUTHORIZED, "{m} {uri} wrong password");
        // A prefix or a longer string of the password is wrong too.
        let prefix = send(&app, m, uri, Some(&PASSWORD[..5]), None).await;
        assert_eq!(prefix.status, StatusCode::UNAUTHORIZED);
    }
    // A forged cookie does not pass.
    let req = Request::builder()
        .uri("/api/lab/runs")
        .header(header::COOKIE, "lab_session=deadbeef")
        .body(Body::empty())
        .unwrap();
    assert_eq!(app.clone().oneshot(req).await.unwrap().status(), StatusCode::UNAUTHORIZED);
    // The right password passes.
    assert_eq!(get(&app, "/api/lab/runs").await.status, StatusCode::OK);
}

#[tokio::test]
async fn login_sets_a_session_cookie_and_logout_ends_it() {
    let dir = temp_dir("login");
    let (_state, app) = app_with(lab_settings(&dir));
    let bad = send(&app, "POST", "/api/lab/login", None, Some(json!({"password": "x"}))).await;
    assert_eq!(bad.status, StatusCode::UNAUTHORIZED);
    assert!(bad.headers.get(header::SET_COOKIE).is_none());

    let ok = send(&app, "POST", "/api/lab/login", None, Some(json!({"password": PASSWORD}))).await;
    assert_eq!(ok.status, StatusCode::OK);
    let set = ok.headers.get(header::SET_COOKIE).unwrap().to_str().unwrap().to_string();
    assert!(set.contains("HttpOnly") && set.contains("SameSite=Strict"), "{set}");
    assert!(!set.contains(PASSWORD), "the cookie must not hold the password");
    let cookie = set.split(';').next().unwrap().to_string();

    let with_cookie = |method: &'static str, uri: &'static str| {
        Request::builder()
            .method(method)
            .uri(uri)
            .header(header::COOKIE, cookie.clone())
            .body(Body::empty())
            .unwrap()
    };
    let r = app.clone().oneshot(with_cookie("GET", "/api/lab/runs")).await.unwrap();
    assert_eq!(r.status(), StatusCode::OK);
    let r = app.clone().oneshot(with_cookie("POST", "/api/lab/logout")).await.unwrap();
    assert_eq!(r.status(), StatusCode::OK);
    let r = app.clone().oneshot(with_cookie("GET", "/api/lab/runs")).await.unwrap();
    assert_eq!(r.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn any_valid_session_cookie_passes_and_login_clears_legacy_cookie() {
    let dir = temp_dir("stale-cookie");
    let (_state, app) = app_with(lab_settings(&dir));
    let ok = send(&app, "POST", "/api/lab/login", None, Some(json!({"password": PASSWORD}))).await;
    let sets: Vec<String> = ok
        .headers
        .get_all(header::SET_COOKIE)
        .iter()
        .map(|v| v.to_str().unwrap().to_string())
        .collect();
    assert_eq!(sets.len(), 2, "{sets:?}");
    assert!(sets[0].contains("Path=/api;"), "{sets:?}");
    assert!(
        sets.iter().any(|s| s.starts_with("lab_session=; Path=/api/lab; Max-Age=0")),
        "{sets:?}"
    );
    let valid = sets[0].split(';').next().unwrap().to_string();
    for cookie in [
        format!("lab_session=stale; {valid}"),
        format!("{valid}; lab_session=stale"),
    ] {
        let req = Request::builder()
            .uri("/api/lab/games")
            .header(header::COOKIE, cookie.clone())
            .body(Body::empty())
            .unwrap();
        assert_eq!(app.clone().oneshot(req).await.unwrap().status(), StatusCode::OK, "{cookie}");
    }
}

#[tokio::test]
async fn failed_attempts_are_throttled() {
    let dir = temp_dir("throttle");
    let (_state, app) = app_with(lab_settings(&dir));
    let ok = send(&app, "POST", "/api/lab/login", None, Some(json!({"password": PASSWORD}))).await;
    let cookie = ok.headers.get(header::SET_COOKIE).unwrap().to_str().unwrap().split(';').next().unwrap().to_string();
    for _ in 0..20 {
        let r = send(&app, "GET", "/api/lab/runs", Some("guess"), None).await;
        assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    }
    let r = send(&app, "GET", "/api/lab/runs", Some("guess"), None).await;
    assert_eq!(r.status, StatusCode::TOO_MANY_REQUESTS);
    // Even the right password waits while the window is full.
    assert_eq!(get(&app, "/api/lab/runs").await.status, StatusCode::TOO_MANY_REQUESTS);
    // A logged-in session is not locked out by someone else's failures.
    let req = Request::builder()
        .uri("/api/lab/runs")
        .header(header::COOKIE, cookie)
        .body(Body::empty())
        .unwrap();
    assert_eq!(app.clone().oneshot(req).await.unwrap().status(), StatusCode::OK);
}

#[tokio::test]
async fn schemas_list_both_games() {
    let dir = temp_dir("schemas");
    let (_state, app) = app_with(lab_settings(&dir));
    let r = get(&app, "/api/lab/games").await;
    assert_eq!(r.status, StatusCode::OK);
    let ids: Vec<&str> = r.body["games"]
        .as_array()
        .unwrap()
        .iter()
        .map(|g| g["game"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["civ-draft", "wire-coop", "crew-landing"]);
    assert_eq!(r.body["limits"]["max_games"], 20000);
    assert_eq!(r.body["build_id"], "test-build-1");
}

#[tokio::test]
async fn invalid_scenarios_are_rejected() {
    let dir = temp_dir("invalid");
    let mut l = lab_settings(&dir);
    l.max_games = 50;
    let (_state, app) = app_with(l);
    let profiles = profiles_of(&app, "wire-coop").await;
    let ok = scenario("wire-coop", 3, &profiles, 5, 1);

    let mut too_many = ok.clone();
    too_many["games"] = json!(51);
    let mut unknown_game = ok.clone();
    unknown_game["game"] = json!("chess");
    let mut bad_players = ok.clone();
    bad_players["players"] = json!(9);
    let mut bad_profile = ok.clone();
    bad_profile["profiles"] = json!(["x", "y", "z"]);
    let mut zero = ok.clone();
    zero["games"] = json!(0);
    for (name, sc) in [
        ("too many games", too_many),
        ("unknown game", unknown_game),
        ("bad players", bad_players),
        ("bad profile", bad_profile),
        ("zero games", zero),
    ] {
        let r = post(&app, "/api/lab/runs", sc).await;
        assert_eq!(r.status, StatusCode::BAD_REQUEST, "{name}: {:?}", r.body);
        assert_eq!(r.body["code"], "bad_request");
    }
    let garbage = send(&app, "POST", "/api/lab/runs", Some(PASSWORD), Some(json!({"nope": 1}))).await;
    assert_eq!(garbage.status, StatusCode::BAD_REQUEST);
    assert_eq!(get(&app, "/api/lab/runs").await.body["runs"].as_array().unwrap().len(), 0);
    assert_eq!(get(&app, "/api/lab/runs/missing").await.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn run_completes_persists_and_reloads_after_restart() {
    let dir = temp_dir("restart");
    let (state, app) = app_with(lab_settings(&dir));
    let profiles = profiles_of(&app, "wire-coop").await;

    let id = run_to_end(&app, scenario("wire-coop", 3, &profiles, 24, 99)).await;
    let run = get(&app, &format!("/api/lab/runs/{id}")).await.body;
    assert_eq!(run["status"], "done");
    assert_eq!(run["done"], 24);
    assert_eq!(run["total"], 24);
    assert_eq!(run["build_id"], "test-build-1");
    assert_eq!(run["summary"]["games"], 24);
    assert!(run["summary"]["verdicts"].is_array());

    // The file holds records, never traces.
    let file = std::fs::read_to_string(dir.join(format!("{id}.json"))).unwrap();
    let stored: Value = serde_json::from_str(&file).unwrap();
    let records = stored["records"].as_array().unwrap();
    assert_eq!(records.len(), 24);
    assert!(records.iter().all(|r| r.get("trace").is_none_or(Value::is_null)));

    let games_before = get(&app, &format!("/api/lab/runs/{id}/games?sort=index&limit=500")).await.body;
    let seed = games_before["games"][3]["seed"].as_u64().unwrap();
    let log_before = get(&app, &format!("/api/lab/runs/{id}/games/{seed}/log")).await.body;

    // "Restart": drop the whole server state, open the same directory again.
    drop(app);
    drop(state);
    let (_state2, app2) = app_with(lab_settings(&dir));
    let runs = get(&app2, "/api/lab/runs").await.body;
    assert_eq!(runs["runs"].as_array().unwrap().len(), 1);
    assert_eq!(runs["runs"][0]["id"], id);
    assert_eq!(runs["runs"][0]["status"], "done");
    let run_after = get(&app2, &format!("/api/lab/runs/{id}")).await.body;
    assert_eq!(run_after, run);
    let games_after = get(&app2, &format!("/api/lab/runs/{id}/games?sort=index&limit=500")).await.body;
    assert_eq!(games_after, games_before);
    let log_after = get(&app2, &format!("/api/lab/runs/{id}/games/{seed}/log")).await.body;
    assert_eq!(log_after, log_before);
}

#[tokio::test]
async fn game_list_filters_sorts_and_pages() {
    let dir = temp_dir("games");
    let (_state, app) = app_with(lab_settings(&dir));
    let profiles = profiles_of(&app, "civ-draft").await;
    let id = run_to_end(&app, scenario("civ-draft", 3, &profiles, 12, 5)).await;
    let run = get(&app, &format!("/api/lab/runs/{id}")).await.body;
    let flagged: Vec<u64> = run["summary"]["interesting"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["seed"].as_u64().unwrap())
        .collect();
    assert!(!flagged.is_empty(), "a 12-game batch has interesting games");

    // Default order: interesting games first.
    let r = get(&app, &format!("/api/lab/runs/{id}/games")).await.body;
    assert_eq!(r["total"], 12);
    let games = r["games"].as_array().unwrap();
    assert_eq!(games.len(), 12);
    assert_eq!(games[0]["seed"].as_u64().unwrap(), flagged[0]);
    assert!(games[0]["interesting"]["kind"].is_string());
    let first_plain = games.iter().position(|g| g["interesting"].is_null()).unwrap();
    assert!(games[first_plain..].iter().all(|g| g["interesting"].is_null()));
    assert!(games[0].get("trace").is_none());

    // Paging and explicit sorting.
    let by_index = get(&app, &format!("/api/lab/runs/{id}/games?sort=index&order=desc&limit=5&offset=2")).await.body;
    let idx: Vec<u64> = by_index["games"].as_array().unwrap().iter().map(|g| g["index"].as_u64().unwrap()).collect();
    assert_eq!(idx, [9, 8, 7, 6, 5]);
    assert_eq!(by_index["total"], 12);
    let by_margin = get(&app, &format!("/api/lab/runs/{id}/games?sort=margin")).await.body;
    let margins: Vec<i64> = by_margin["games"].as_array().unwrap().iter().map(|g| g["margin"].as_i64().unwrap()).collect();
    assert!(margins.windows(2).all(|w| w[0] <= w[1]));

    // Filters.
    let w0 = get(&app, &format!("/api/lab/runs/{id}/games?winner=0")).await.body;
    assert!(w0["games"].as_array().unwrap().iter().all(|g| g["winners"].as_array().unwrap().contains(&json!(0))));
    let none = get(&app, &format!("/api/lab/runs/{id}/games?profile=nobody")).await.body;
    assert_eq!(none["total"], 0);
    let errs = get(&app, &format!("/api/lab/runs/{id}/games?status=error")).await.body;
    assert_eq!(errs["total"], 0);
    let ok = get(&app, &format!("/api/lab/runs/{id}/games?status=ok")).await.body;
    assert_eq!(ok["total"], 12);
    for bad in ["sort=wat", "order=up", "status=maybe"] {
        let r = get(&app, &format!("/api/lab/runs/{id}/games?{bad}")).await;
        assert_eq!(r.status, StatusCode::BAD_REQUEST, "{bad}");
    }
}

#[tokio::test]
async fn game_log_is_deterministic_and_warns_on_other_build() {
    let dir = temp_dir("log");
    let (state, app) = app_with(lab_settings(&dir));
    let profiles = profiles_of(&app, "civ-draft").await;
    let id = run_to_end(&app, scenario("civ-draft", 3, &profiles, 6, 3)).await;
    let games = get(&app, &format!("/api/lab/runs/{id}/games?sort=index")).await.body;
    let stored = &games["games"][2];
    let seed = stored["seed"].as_u64().unwrap();
    let uri = format!("/api/lab/runs/{id}/games/{seed}/log");

    let a = get(&app, &uri).await;
    let b = get(&app, &uri).await;
    assert_eq!(a.status, StatusCode::OK, "{:?}", a.body);
    assert_eq!(a.body, b.body, "the log must be reproducible");
    assert_eq!(a.body["matches_stored"], true);
    assert!(a.body["warning"].is_null());
    assert_eq!(a.body["build_id"], "test-build-1");
    assert_eq!(a.body["run_build_id"], "test-build-1");
    let steps = a.body["record"]["trace"]["steps"].as_array().unwrap();
    assert!(!steps.is_empty());
    assert_eq!(steps.len() as u64, stored["steps"].as_u64().unwrap());
    assert_eq!(a.body["record"]["scores"], stored["scores"]);

    assert_eq!(get(&app, &format!("/api/lab/runs/{id}/games/1/log")).await.status, StatusCode::NOT_FOUND);
    assert_eq!(get(&app, "/api/lab/runs/missing/games/1/log").await.status, StatusCode::NOT_FOUND);

    // A newer build replays the same game but says so.
    drop(app);
    drop(state);
    let mut other = lab_settings(&dir);
    other.build_id = "test-build-2".into();
    let (_s, app2) = app_with(other);
    let c = get(&app2, &uri).await;
    assert_eq!(c.status, StatusCode::OK);
    assert_eq!(c.body["build_id"], "test-build-2");
    assert_eq!(c.body["run_build_id"], "test-build-1");
    let warning = c.body["warning"].as_str().expect("warning on build mismatch");
    assert!(warning.contains("test-build-1") && warning.contains("test-build-2"));
    assert_eq!(c.body["record"], a.body["record"]);
}

#[tokio::test]
async fn wire_coop_log_has_replay_frames() {
    let dir = temp_dir("frames");
    let (_state, app) = app_with(lab_settings(&dir));
    let profiles = profiles_of(&app, "wire-coop").await;
    let id = run_to_end(&app, scenario("wire-coop", 3, &profiles, 3, 5)).await;
    let games = get(&app, &format!("/api/lab/runs/{id}/games?sort=index")).await.body;
    let stored = &games["games"][1];
    assert!(stored.get("frames").is_none());
    let seed = stored["seed"].as_u64().unwrap();

    let log = get(&app, &format!("/api/lab/runs/{id}/games/{seed}/log")).await.body;
    assert_eq!(log["matches_stored"], true);
    let frames = &log["record"]["frames"];
    let steps = frames["steps"].as_array().unwrap();
    assert_eq!(steps.len() as u64, stored["steps"].as_u64().unwrap());
    assert!(!frames["initial"]["stands"].as_array().unwrap().is_empty());
    let last = steps.last().unwrap();
    assert_eq!(last["turn"].as_f64(), stored["metrics"][0]["turns"].as_f64());
    let result = if stored["outcome"] == "won" { "won" } else { "lost" };
    assert_eq!(last["outcome"]["result"], result);
}

#[tokio::test]
async fn compare_pairs_runs_by_seed() {
    let dir = temp_dir("compare");
    let (_state, app) = app_with(lab_settings(&dir));
    let coop = profiles_of(&app, "wire-coop").await;
    let a = run_to_end(&app, scenario("wire-coop", 3, &coop[..1], 20, 8)).await;
    let b = run_to_end(&app, scenario("wire-coop", 3, &coop[..1], 20, 8)).await;
    let r = get(&app, &format!("/api/lab/compare?a={a}&b={b}")).await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(r.body["comparison"]["paired_games"], 20);
    assert_eq!(r.body["warnings"].as_array().unwrap().len(), 0);
    assert_eq!(r.body["a"]["id"], a);
    assert_eq!(r.body["b"]["id"], b);

    let c = run_to_end(&app, scenario("wire-coop", 3, &coop[..1], 20, 9)).await;
    let r = get(&app, &format!("/api/lab/compare?a={a}&b={c}")).await;
    assert_eq!(r.status, StatusCode::OK);
    assert!(!r.body["warnings"].as_array().unwrap().is_empty());

    let civ = profiles_of(&app, "civ-draft").await;
    let d = run_to_end(&app, scenario("civ-draft", 3, &civ, 3, 8)).await;
    let r = get(&app, &format!("/api/lab/compare?a={a}&b={d}")).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    let r = get(&app, &format!("/api/lab/compare?a={a}&b=missing")).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    let r = get(&app, "/api/lab/compare?a=x").await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn queue_cancel_and_delete() {
    let dir = temp_dir("cancel");
    let mut l = lab_settings(&dir);
    l.threads = 1;
    let (_state, app) = app_with(l);
    let profiles = profiles_of(&app, "civ-draft").await;

    // A long run occupies the single worker; the next one waits.
    let long = post(&app, "/api/lab/runs", scenario("civ-draft", 7, &profiles, 20000, 1)).await;
    assert_eq!(long.status, StatusCode::ACCEPTED);
    let long_id = long.body["id"].as_str().unwrap().to_string();
    let queued = post(&app, "/api/lab/runs", scenario("civ-draft", 3, &profiles, 5, 1)).await;
    let queued_id = queued.body["id"].as_str().unwrap().to_string();
    assert_eq!(queued.body["status"], "queued");
    wait_for(&app, &long_id, "running").await;
    assert_eq!(get(&app, &format!("/api/lab/runs/{queued_id}")).await.body["status"], "queued");

    // Games of an unfinished run are not available; a running one cannot be deleted.
    assert_eq!(get(&app, &format!("/api/lab/runs/{long_id}/games")).await.status, StatusCode::CONFLICT);
    let r = send(&app, "DELETE", &format!("/api/lab/runs/{long_id}"), Some(PASSWORD), None).await;
    assert_eq!(r.status, StatusCode::CONFLICT);

    // Cancel the queued run, then the running one.
    let r = post(&app, &format!("/api/lab/runs/{queued_id}/cancel"), json!({})).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.body["status"], "cancelled");
    let r = post(&app, &format!("/api/lab/runs/{long_id}/cancel"), json!({})).await;
    assert_eq!(r.status, StatusCode::OK);
    let done = wait_for(&app, &long_id, "cancelled").await;
    assert!(done["done"].as_u64().unwrap() < 20000);
    assert_eq!(
        post(&app, &format!("/api/lab/runs/{long_id}/cancel"), json!({})).await.status,
        StatusCode::CONFLICT
    );

    // Delete removes the run and its file.
    assert!(dir.join(format!("{long_id}.json")).is_file());
    let r = send(&app, "DELETE", &format!("/api/lab/runs/{long_id}"), Some(PASSWORD), None).await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
    assert!(!dir.join(format!("{long_id}.json")).exists());
    assert_eq!(get(&app, &format!("/api/lab/runs/{long_id}")).await.status, StatusCode::NOT_FOUND);
    let r = send(&app, "DELETE", &format!("/api/lab/runs/{long_id}"), Some(PASSWORD), None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn only_the_newest_runs_are_kept() {
    let dir = temp_dir("prune");
    let mut l = lab_settings(&dir);
    l.max_runs = 2;
    let (_state, app) = app_with(l);
    let profiles = profiles_of(&app, "wire-coop").await;
    let mut ids = Vec::new();
    for seed in 0..3 {
        ids.push(run_to_end(&app, scenario("wire-coop", 2, &profiles, 2, seed)).await);
        // Run ids and times have a one second / one millisecond resolution.
        tokio::time::sleep(Duration::from_millis(1100)).await;
    }
    let runs = get(&app, "/api/lab/runs").await.body;
    let listed: Vec<&str> = runs["runs"].as_array().unwrap().iter().map(|r| r["id"].as_str().unwrap()).collect();
    assert_eq!(listed, [ids[2].as_str(), ids[1].as_str()]);
    assert!(!dir.join(format!("{}.json", ids[0])).exists());
}

#[tokio::test]
async fn unreadable_files_in_the_data_dir_are_ignored() {
    let dir = temp_dir("junk");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("broken.json"), "{ not json").unwrap();
    std::fs::write(dir.join("notes.txt"), "hi").unwrap();
    let (_state, app) = app_with(lab_settings(&dir));
    let runs = get(&app, "/api/lab/runs").await;
    assert_eq!(runs.status, StatusCode::OK);
    assert_eq!(runs.body["runs"].as_array().unwrap().len(), 0);
}
