//! Game server: in-memory rooms of several games, JSON over one WebSocket
//! (`/api/ws`), small REST endpoints under `/api`, bots, and the static web
//! client.
//!
//! The server is authoritative: clients send moves, the server checks them
//! against the rules, resolves simultaneous steps once every acting seat has
//! chosen, and sends each seat only its own view. Games plug in through the
//! adapters of [`games`]. See `docs/protocol.md`.

pub mod cards;
pub mod games;
pub mod devices;
pub mod lab;
pub mod mission;
pub mod protocol;
pub mod room;
mod ws;

use axum::extract::{Path, State, WebSocketUpgrade};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use cards::CardSource;
use protocol::{CreateRoom, ErrorCode, RoomInfo};
use rand::Rng as _;
use room::{Room, RoomEnv, RoomError};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tower_http::services::{ServeDir, ServeFile};

/// Room code alphabet: no 0/O, 1/I/L lookalikes.
const CODE_ALPHABET: &[u8] = b"ABCDEFGHJKMNPQRSTUVWXYZ23456789";
const CODE_LEN: usize = 5;
/// Largest accepted WebSocket message.
const MAX_WS_MESSAGE: usize = 16 * 1024;

/// Locks a mutex, ignoring poisoning (a panic elsewhere must not take every
/// room down).
pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Clone, Debug)]
pub struct Settings {
    /// Rooms without any activity for this long are removed.
    pub room_idle: Duration,
    /// Most rooms kept at the same time.
    pub max_rooms: usize,
    /// Directory of the built web client; served when it has `index.html`.
    pub static_dir: Option<PathBuf>,
    /// Pause before each bot move in games with step-by-step bots
    /// (`wire-coop`), so humans can follow. Zero plays them at once.
    pub bot_delay: Duration,
    /// Simulation lab (`/api/lab`). `None` disables it: every lab path is 404.
    pub lab: Option<lab::LabSettings>,
    /// card-forge bundle with the `civ-draft` building cards (see [`cards`]).
    /// `None` keeps the built-in cards.
    pub card_bundle: Option<PathBuf>,
    /// Card Forge bundle supplying extra wire-coop missions.
    pub wire_mission_bundle: Option<PathBuf>,
    /// Directory served at `/media/mission/*` (mp4/mp3 reaction clips).
    pub mission_media_dir: Option<PathBuf>,
    /// `OPENAI_API_KEY`: enables the realtime token endpoint.
    pub openai_api_key: Option<String>,
    /// Base URL of the OpenAI API (overridable for tests).
    pub openai_base_url: String,
    /// `DEVICE_TOKEN`: bearer token of ESP32 devices. `None` = `/api/devices*` is 404.
    pub device_token: Option<String>,
    /// How long a device long-poll waits for a change before answering 204.
    pub device_poll_timeout: Duration,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            room_idle: Duration::from_secs(6 * 3600),
            max_rooms: 500,
            static_dir: None,
            bot_delay: Duration::from_millis(2500),
            lab: None,
            card_bundle: None,
            wire_mission_bundle: None,
            mission_media_dir: None,
            openai_api_key: None,
            openai_base_url: "https://api.openai.com".into(),
            device_token: None,
            device_poll_timeout: Duration::from_secs(25),
        }
    }
}

struct Inner {
    settings: Settings,
    rooms: Mutex<HashMap<String, Arc<Mutex<Room>>>>,
    next_conn: AtomicU64,
    lab: Option<lab::Lab>,
    cards: CardSource,
    missions: mission::session::Sessions,
    devices: devices::Devices,
}

/// Shared server state.
#[derive(Clone)]
pub struct AppState(Arc<Inner>);

impl AppState {
    pub fn new(settings: Settings) -> Self {
        let cards = CardSource::new(settings.card_bundle.clone());
        // Load the bundle now, so `/api/cards` shows it before the first game.
        drop(cards.lease());
        let lab = settings
            .lab
            .clone()
            .and_then(|l| match lab::Lab::new(l, cards.clone()) {
                Ok(lab) => Some(lab),
                Err(e) => {
                    eprintln!("lab disabled: {e}");
                    None
                }
            });
        AppState(Arc::new(Inner {
            lab,
            cards,
            settings,
            missions: mission::session::Sessions::default(),
            devices: devices::Devices::default(),
            rooms: Mutex::new(HashMap::new()),
            next_conn: AtomicU64::new(1),
        }))
    }

    pub fn settings(&self) -> &Settings {
        &self.0.settings
    }

    /// ESP32 device registry (`/api/devices`).
    pub fn devices(&self) -> &devices::Devices {
        &self.0.devices
    }

    /// The simulation lab, if enabled.
    pub fn lab(&self) -> Option<&lab::Lab> {
        self.0.lab.as_ref()
    }

    /// Interactive mission sessions.
    pub fn missions(&self) -> &mission::session::Sessions {
        &self.0.missions
    }

    fn next_conn_id(&self) -> u64 {
        self.0.next_conn.fetch_add(1, Ordering::Relaxed)
    }

    /// Creates a room in the lobby with a fresh code and a random seed.
    pub fn create_room(&self, req: &CreateRoom) -> Result<RoomInfo, RoomError> {
        let bundle = self.0.settings.wire_mission_bundle.as_deref().filter(|_| {
            req.game.as_deref().or(req.ruleset.as_deref()) == Some(games::WIRE_COOP)
        });
        let config = if let Some(path) = bundle {
            let missions = games::wire_bundle::load(Some(path));
            games::GameConfig::parse_with_missions(req, &missions.missions)?
        } else {
            room::validate(req)?
        };
        let mut rooms = lock(&self.0.rooms);
        if rooms.len() >= self.0.settings.max_rooms {
            return Err(RoomError::new(
                ErrorCode::TooManyRooms,
                "too many open rooms, try again later",
            ));
        }
        let mut rng = rand::rng();
        let code = loop {
            let code: String = (0..CODE_LEN)
                .map(|_| CODE_ALPHABET[rng.random_range(0..CODE_ALPHABET.len())] as char)
                .collect();
            if !rooms.contains_key(&code) {
                break code;
            }
        };
        let seed = rng.random();
        let bot_delay = self.0.settings.bot_delay;
        let cards = self.0.cards.clone();
        let room = Arc::new_cyclic(|me| {
            let env = RoomEnv {
                bot_delay,
                me: me.clone(),
                cards,
            };
            Mutex::new(Room::new(code.clone(), req, config, seed, env))
        });
        let info = lock(&room).info();
        rooms.insert(code, room);
        Ok(info)
    }

    /// Room by code (case-insensitive).
    pub fn room(&self, code: &str) -> Option<Arc<Mutex<Room>>> {
        lock(&self.0.rooms)
            .get(&code.trim().to_ascii_uppercase())
            .cloned()
    }

    pub fn room_count(&self) -> usize {
        lock(&self.0.rooms).len()
    }

    /// Removes rooms idle for longer than [`Settings::room_idle`]; returns
    /// how many were removed.
    pub fn reap(&self) -> usize {
        let idle = self.0.settings.room_idle;
        let mut rooms = lock(&self.0.rooms);
        let before = rooms.len();
        rooms.retain(|_, r| lock(r).last_active().elapsed() < idle);
        before - rooms.len() + self.0.missions.reap(idle)
    }

    /// Removes idle rooms periodically, forever.
    pub async fn reap_forever(self, every: Duration) {
        let mut tick = tokio::time::interval(every);
        loop {
            tick.tick().await;
            let removed = self.reap();
            if removed > 0 {
                eprintln!("removed {removed} idle room(s)");
            }
        }
    }
}

fn status_of(code: ErrorCode) -> StatusCode {
    match code {
        ErrorCode::RoomNotFound | ErrorCode::NotFound => StatusCode::NOT_FOUND,
        ErrorCode::TooManyRooms => StatusCode::SERVICE_UNAVAILABLE,
        _ => StatusCode::BAD_REQUEST,
    }
}

impl IntoResponse for RoomError {
    fn into_response(self) -> Response {
        (status_of(self.code), Json(self.to_msg())).into_response()
    }
}

async fn health() -> Json<serde_json::Value> {
    Json(serde_json::json!({ "status": "ok" }))
}

/// The active `civ-draft` building cards, in the `cards.json` shape.
async fn cards_list() -> Json<serde_json::Value> {
    Json(serde_json::json!({ "cards": civ_draft::data::cards_value() }))
}

async fn games(State(state): State<AppState>) -> Json<serde_json::Value> {
    let missions = games::wire_bundle::load(state.settings().wire_mission_bundle.as_deref());
    Json(games::list_with_missions(&missions))
}

async fn create_room(
    State(state): State<AppState>,
    body: Result<Json<CreateRoom>, axum::extract::rejection::JsonRejection>,
) -> Response {
    let Json(req) = match body {
        Ok(b) => b,
        Err(e) => return RoomError::new(ErrorCode::BadRequest, e.body_text()).into_response(),
    };
    match state.create_room(&req) {
        Ok(info) => (StatusCode::CREATED, Json(info)).into_response(),
        Err(e) => e.into_response(),
    }
}

async fn room_info(State(state): State<AppState>, Path(code): Path<String>) -> Response {
    match state.room(&code) {
        Some(room) => Json(lock(&room).info()).into_response(),
        None => RoomError::new(ErrorCode::RoomNotFound, "no such room").into_response(),
    }
}

async fn ws_upgrade(ws: WebSocketUpgrade, State(state): State<AppState>) -> Response {
    ws.max_message_size(MAX_WS_MESSAGE)
        .on_upgrade(move |socket| ws::session(socket, state))
}

async fn api_not_found() -> Response {
    RoomError::new(ErrorCode::NotFound, "unknown API path").into_response()
}

/// The HTTP application: `/api/*` plus the static web client, if built.
pub fn router(state: AppState) -> Router {
    let api = Router::new()
        .route("/health", get(health))
        .route("/games", get(games))
        .route("/cards", get(cards_list))
        .route("/rooms", post(create_room))
        .route("/rooms/{code}", get(room_info))
        .route("/ws", get(ws_upgrade))
        .fallback(api_not_found);
    let api = api.nest("/lab", lab::router(&state));
    let api = api.nest("/devices", devices::router());
    let api = api.nest("/mission", mission::routes::router());
    let mut app = Router::new().nest("/api", api);
    // Mission media: always answered here (404 for missing files), so the
    // SPA fallback never serves index.html for a media URL.
    app = match &state.settings().mission_media_dir {
        Some(dir) => app.nest_service("/media/mission", ServeDir::new(dir)),
        None => app.route(
            "/media/mission/{*path}",
            get(|| async { StatusCode::NOT_FOUND }),
        ),
    };
    if let Some(dir) = &state.settings().static_dir {
        let index = dir.join("index.html");
        if index.is_file() {
            // Unknown paths fall back to index.html (client-side routes such
            // as the room link /r/<code>).
            app = app.fallback_service(ServeDir::new(dir).fallback(ServeFile::new(index)));
        }
    }
    app.with_state(state)
}
