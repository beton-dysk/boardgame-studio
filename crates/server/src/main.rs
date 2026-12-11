//! `boardgame-server`: serves the game API and the static web client.
//!
//! Environment:
//! - `PORT` (default 8080),
//! - `STATIC_DIR` (default `web/dist`): built web client, served when it has
//!   an `index.html`,
//! - `ROOM_IDLE_HOURS` (default 6): idle rooms are removed after this time,
//! - `MAX_ROOMS` (default 500),
//! - `BOT_DELAY_MS` (default 2500): pause before each bot move in games with
//!   step-by-step bots (`wire-coop`); 0 plays them at once. `civ-draft` bots
//!   answer at once and ignore it,
//! - `DEVICE_TOKEN`: enables the ESP32 device API (`/api/devices`, see
//!   `docs/devices-api.md`); unset or empty = 404,
//! - `LAB_PASSWORD`: enables the simulation lab (`/api/lab`, see
//!   `docs/lab-api.md`); unset or empty = lab disabled (404),
//! - `LAB_DATA_DIR` (default `/data/lab`): where lab runs are persisted,
//! - `LAB_THREADS` (default cores - 1): threads simulating games,
//! - `LAB_MAX_GAMES` (default 20000): most games in one run,
//! - `LAB_MAX_RUNS` (default 30): most finished runs kept,
//! - `BUILD_ID`: identifies the build in lab runs (default: baked in at
//!   compile time),
//! - `CARD_BUNDLE_FILE`: card-forge bundle with the `civ-draft` building
//!   cards; unset or empty = the built-in cards,
//! - `MISSION_MEDIA_DIR`: directory served at `/media/mission/*`,
//! - `OPENAI_API_KEY`: enables `POST /api/mission/realtime/token`.

use server::lab::{default_build_id, default_threads, LabSettings};
use server::{router, AppState, Settings};
use std::path::PathBuf;
use std::time::Duration;

fn env_or<T: std::str::FromStr>(name: &str, default: T) -> T {
    match std::env::var(name) {
        Ok(v) => v.trim().parse().unwrap_or_else(|_| {
            eprintln!("ignoring invalid {name}={v:?}");
            default
        }),
        Err(_) => default,
    }
}

fn lab_settings() -> Option<LabSettings> {
    let password = std::env::var("LAB_PASSWORD").ok().filter(|p| !p.is_empty())?;
    let mut lab = LabSettings::new(env_or("LAB_DATA_DIR", "/data/lab".to_string()), password);
    lab.threads = env_or("LAB_THREADS", default_threads()).max(1);
    lab.max_games = env_or("LAB_MAX_GAMES", lab.max_games).max(1);
    lab.max_runs = env_or("LAB_MAX_RUNS", lab.max_runs).max(1);
    lab.build_id = std::env::var("BUILD_ID")
        .ok()
        .filter(|b| !b.is_empty())
        .unwrap_or_else(default_build_id);
    Some(lab)
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut s) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            s.recv().await;
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
}

#[tokio::main]
async fn main() -> std::io::Result<()> {
    let port: u16 = env_or("PORT", 8080);
    let idle_hours: f64 = env_or("ROOM_IDLE_HOURS", 6.0);
    let settings = Settings {
        room_idle: Duration::from_secs_f64(idle_hours.max(0.01) * 3600.0),
        max_rooms: env_or("MAX_ROOMS", 500),
        static_dir: Some(PathBuf::from(env_or("STATIC_DIR", "web/dist".to_string()))),
        bot_delay: Duration::from_millis(env_or("BOT_DELAY_MS", 2500)),
        lab: lab_settings(),
        card_bundle: std::env::var_os("CARD_BUNDLE_FILE")
            .filter(|f| !f.is_empty())
            .map(PathBuf::from),
        wire_mission_bundle: std::env::var_os("WIRE_MISSION_BUNDLE_FILE")
            .filter(|f| !f.is_empty())
            .map(PathBuf::from),
        mission_media_dir: std::env::var_os("MISSION_MEDIA_DIR")
            .filter(|f| !f.is_empty())
            .map(PathBuf::from),
        openai_api_key: std::env::var("OPENAI_API_KEY")
            .ok()
            .filter(|k| !k.is_empty()),
        device_token: std::env::var("DEVICE_TOKEN").ok().filter(|k| !k.is_empty()),
        device_poll_timeout: Duration::from_millis(env_or("DEVICE_POLL_TIMEOUT_MS", 25_000)),
        ..Settings::default()
    };
    let state = AppState::new(settings.clone());
    tokio::spawn(state.clone().reap_forever(Duration::from_secs(300)));
    let listener = tokio::net::TcpListener::bind(("0.0.0.0", port)).await?;
    match &settings.lab {
        Some(l) => eprintln!(
            "lab enabled: data {:?}, {} thread(s), build {}",
            l.data_dir, l.threads, l.build_id
        ),
        None => eprintln!("lab disabled (LAB_PASSWORD not set)"),
    }
    eprintln!(
        "boardgame-server listening on :{port} (static dir {:?}, rooms expire after {idle_hours} h idle)",
        settings.static_dir
    );
    axum::serve(listener, router(state))
        .with_graceful_shutdown(shutdown_signal())
        .await
}
