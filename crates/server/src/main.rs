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
//!   answer at once and ignore it.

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
    };
    let state = AppState::new(settings.clone());
    tokio::spawn(state.clone().reap_forever(Duration::from_secs(300)));
    let listener = tokio::net::TcpListener::bind(("0.0.0.0", port)).await?;
    eprintln!(
        "boardgame-server listening on :{port} (static dir {:?}, rooms expire after {idle_hours} h idle)",
        settings.static_dir
    );
    axum::serve(listener, router(state))
        .with_graceful_shutdown(shutdown_signal())
        .await
}
