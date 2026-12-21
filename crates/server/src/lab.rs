//! Simulation lab API: runs batches of bot games ([`::lab`]) in the
//! background and serves the results under `/api/lab`. See `docs/lab-api.md`.
//!
//! - **Jobs:** one worker thread runs one job at a time, spreading the games
//!   of the job over [`LabSettings::threads`] threads; further runs wait in a
//!   queue. Progress is an atomic counter, cancel an atomic flag.
//! - **Persistence:** every finished run is one JSON file
//!   `<data_dir>/<id>.json` with the run info, the summary and the game
//!   *records* (never traces). Only the infos and summaries stay in memory;
//!   records are read from disk on demand. Traces are re-created by replaying
//!   a single game from its seed.
//! - **Password gate:** the lab exists only when a password is configured.
//!   Every route except login/logout needs the password (header) or a session
//!   cookie from the login. Comparisons are constant-time and failed
//!   attempts are rate limited.

use crate::cards::CardSource;
use crate::games::CIV_DRAFT;
use crate::{lock, AppState};
use ::lab::stats::InterestKind;
use ::lab::{GameLab, GameRecord, Scenario, Schema, Summary};
use axum::extract::{Path, Query, Request, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{AppendHeaders, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path as FsPath, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Request header carrying the lab password.
pub const PASSWORD_HEADER: &str = "x-lab-password";
/// Session cookie set by `POST /api/lab/login`.
pub const SESSION_COOKIE: &str = "lab_session";
/// Most runs waiting behind the running one.
const MAX_QUEUE: usize = 10;
/// Session lifetime after login.
const SESSION_TTL: Duration = Duration::from_secs(7 * 24 * 3600);
/// Most sessions kept (oldest dropped first).
const MAX_SESSIONS: usize = 64;
/// Failed authentications allowed per [`FAIL_WINDOW`], over all clients.
const MAX_FAILS: usize = 20;
const FAIL_WINDOW: Duration = Duration::from_secs(60);
/// Game replays (log requests) running at the same time.
const MAX_REPLAYS: usize = 2;
const DEFAULT_PAGE: usize = 50;
const MAX_PAGE: usize = 500;

/// Build id baked into the binary: `BUILD_ID` at compile time (the Docker
/// build passes the commit), else `dev-<crate version>`. `main` lets the
/// `BUILD_ID` environment variable override it.
pub fn default_build_id() -> String {
    option_env!("BUILD_ID")
        .filter(|s| !s.is_empty())
        .unwrap_or(concat!("dev-", env!("CARGO_PKG_VERSION")))
        .to_string()
}

/// Number of simulation threads when `LAB_THREADS` is unset: cores - 1.
pub fn default_threads() -> usize {
    thread::available_parallelism()
        .map_or(1, |n| n.get())
        .saturating_sub(1)
        .max(1)
}

/// Lab configuration. The lab is enabled by giving [`crate::Settings::lab`].
#[derive(Clone, Debug)]
pub struct LabSettings {
    /// Where runs are persisted (created if missing).
    pub data_dir: PathBuf,
    /// The lab password (`LAB_PASSWORD`). Must not be empty.
    pub password: String,
    /// Threads simulating games of the running job.
    pub threads: usize,
    /// Most games in one run.
    pub max_games: u64,
    /// Most finished runs kept; the oldest are deleted.
    pub max_runs: usize,
    /// Identifies the code that plays the games, see [`default_build_id`].
    pub build_id: String,
}

impl LabSettings {
    pub fn new(data_dir: impl Into<PathBuf>, password: impl Into<String>) -> Self {
        LabSettings {
            data_dir: data_dir.into(),
            password: password.into(),
            threads: default_threads(),
            max_games: 20_000,
            max_runs: 30,
            build_id: default_build_id(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunStatus {
    Queued,
    Running,
    Done,
    Cancelled,
    Failed,
}

impl RunStatus {
    fn finished(self) -> bool {
        !matches!(self, RunStatus::Queued | RunStatus::Running)
    }
}

/// Metadata of a run (also the head of its file).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RunInfo {
    pub id: String,
    pub status: RunStatus,
    /// Unix seconds.
    pub created_at: u64,
    pub started_at: Option<u64>,
    pub finished_at: Option<u64>,
    /// Build that played the games.
    pub build_id: String,
    pub scenario: Scenario,
    pub total: u64,
    /// Games played so far (live while the run is queued or running).
    pub done: u64,
    pub error: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct StoredRun {
    info: RunInfo,
    summary: Option<Summary>,
    records: Vec<GameRecord>,
}

/// Live counters shared with the simulation threads.
#[derive(Default)]
struct Control {
    done: AtomicU64,
    cancel: AtomicBool,
}

struct Entry {
    info: RunInfo,
    summary: Option<Summary>,
    control: Arc<Control>,
}

impl Entry {
    fn view(&self) -> RunInfo {
        let mut info = self.info.clone();
        if !info.status.finished() {
            info.done = self.control.done.load(Ordering::Relaxed);
        }
        info
    }
}

#[derive(Default)]
struct Book {
    runs: HashMap<String, Entry>,
    queue: VecDeque<String>,
    shutdown: bool,
}

#[derive(Default)]
struct Gate {
    sessions: Vec<(String, Instant)>,
    fails: VecDeque<Instant>,
}

struct LabInner {
    settings: LabSettings,
    games: Vec<Box<dyn GameLab>>,
    state: Mutex<Book>,
    wake: Condvar,
    gate: Mutex<Gate>,
    replays: tokio::sync::Semaphore,
    cards: CardSource,
}

/// Stops the worker thread when the last clone of [`Lab`] goes away.
struct Guard(Arc<LabInner>);

impl Drop for Guard {
    fn drop(&mut self) {
        let mut st = lock(&self.0.state);
        st.shutdown = true;
        for e in st.runs.values() {
            e.control.cancel.store(true, Ordering::Relaxed);
        }
        self.0.wake.notify_all();
    }
}

/// The lab: registry of games, job queue and stored runs.
#[derive(Clone)]
pub struct Lab {
    inner: Arc<LabInner>,
    _guard: Arc<Guard>,
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn registry() -> Vec<Box<dyn GameLab>> {
    vec![
        Box::new(civ_draft::CivDraftLab),
        Box::new(wire_coop::WireCoopLab),
        Box::new(crew_landing::CrewLandingLab),
    ]
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 40 && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
}

fn run_path(dir: &FsPath, id: &str) -> PathBuf {
    dir.join(format!("{id}.json"))
}

/// Writes `value` as JSON next to its final place, then renames it, so a
/// crash never leaves a half-written run.
fn write_run(dir: &FsPath, stored: &StoredRun) -> Result<(), String> {
    let tmp = dir.join(format!("{}.json.tmp", stored.info.id));
    let file = std::fs::File::create(&tmp).map_err(|e| e.to_string())?;
    serde_json::to_writer(std::io::BufWriter::new(file), stored).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, run_path(dir, &stored.info.id)).map_err(|e| e.to_string())
}

fn read_run(dir: &FsPath, id: &str) -> Result<StoredRun, String> {
    let file = std::fs::File::open(run_path(dir, id)).map_err(|e| e.to_string())?;
    serde_json::from_reader(std::io::BufReader::new(file)).map_err(|e| e.to_string())
}

impl Lab {
    /// Opens the data directory, loads the stored runs and starts the worker.
    /// `civ-draft` games are played with the cards of `cards`.
    pub fn new(settings: LabSettings, cards: CardSource) -> Result<Lab, String> {
        if settings.password.is_empty() {
            return Err("LAB_PASSWORD is empty".into());
        }
        std::fs::create_dir_all(&settings.data_dir)
            .map_err(|e| format!("cannot create {}: {e}", settings.data_dir.display()))?;
        let mut state = Book::default();
        load_runs(&settings.data_dir, &mut state);
        let inner = Arc::new(LabInner {
            settings,
            games: registry(),
            state: Mutex::new(state),
            wake: Condvar::new(),
            gate: Mutex::new(Gate::default()),
            replays: tokio::sync::Semaphore::new(MAX_REPLAYS),
            cards,
        });
        inner.prune();
        let worker = inner.clone();
        thread::Builder::new()
            .name("lab-worker".into())
            .spawn(move || worker.work())
            .map_err(|e| e.to_string())?;
        Ok(Lab {
            _guard: Arc::new(Guard(inner.clone())),
            inner,
        })
    }

    pub fn settings(&self) -> &LabSettings {
        &self.inner.settings
    }

    /// Schemas of all registered games.
    pub fn schemas(&self) -> Vec<Schema> {
        self.inner.games.iter().map(|g| g.describe()).collect()
    }

    /// Validates `scenario` and queues it as a new run.
    pub fn submit(&self, scenario: Scenario) -> Result<RunInfo, LabError> {
        let inner = &self.inner;
        let game = inner
            .game(&scenario.game)
            .ok_or_else(|| LabError::bad(format!("unknown game {}", scenario.game)))?;
        scenario.validate(&game.describe()).map_err(LabError::bad)?;
        if scenario.games > inner.settings.max_games {
            return Err(LabError::bad(format!(
                "games must be at most {}",
                inner.settings.max_games
            )));
        }
        let mut st = lock(&inner.state);
        if st.queue.len() >= MAX_QUEUE {
            return Err(LabError::new(
                StatusCode::TOO_MANY_REQUESTS,
                "queue_full",
                "too many runs waiting, try again later",
            ));
        }
        let id = loop {
            let id = format!("{:x}{:04x}", now_millis(), rand::random::<u16>());
            if !st.runs.contains_key(&id) {
                break id;
            }
        };
        let info = RunInfo {
            id: id.clone(),
            status: RunStatus::Queued,
            created_at: now_secs(),
            started_at: None,
            finished_at: None,
            build_id: inner.settings.build_id.clone(),
            total: scenario.games,
            scenario,
            done: 0,
            error: None,
        };
        st.runs.insert(
            id.clone(),
            Entry {
                info: info.clone(),
                summary: None,
                control: Arc::default(),
            },
        );
        st.queue.push_back(id);
        inner.wake.notify_all();
        Ok(info)
    }

    /// All runs, newest first.
    pub fn list(&self) -> Vec<RunInfo> {
        let st = lock(&self.inner.state);
        let mut runs: Vec<RunInfo> = st.runs.values().map(Entry::view).collect();
        runs.sort_by(|a, b| b.created_at.cmp(&a.created_at).then_with(|| b.id.cmp(&a.id)));
        runs
    }

    /// Info and summary of one run.
    pub fn get(&self, id: &str) -> Option<(RunInfo, Option<Summary>)> {
        let st = lock(&self.inner.state);
        st.runs.get(id).map(|e| (e.view(), e.summary.clone()))
    }

    /// Cancels a queued or running run. Returns its info, or an error if it
    /// is unknown or already finished.
    pub fn cancel(&self, id: &str) -> Result<RunInfo, LabError> {
        let mut st = lock(&self.inner.state);
        let status = st.runs.get(id).ok_or_else(LabError::no_run)?.info.status;
        match status {
            RunStatus::Running => {
                let e = &st.runs[id];
                e.control.cancel.store(true, Ordering::Relaxed);
                Ok(e.view())
            }
            RunStatus::Queued => {
                st.queue.retain(|q| q != id);
                drop(st);
                self.inner.finish(id, RunStatus::Cancelled, None, Vec::new());
                self.get(id).map(|(i, _)| i).ok_or_else(LabError::no_run)
            }
            _ => Err(LabError::conflict("run already finished")),
        }
    }

    /// Deletes a finished run (and its file) or a queued one.
    pub fn delete(&self, id: &str) -> Result<(), LabError> {
        let mut st = lock(&self.inner.state);
        let status = st.runs.get(id).ok_or_else(LabError::no_run)?.info.status;
        if status == RunStatus::Running {
            return Err(LabError::conflict("run is running, cancel it first"));
        }
        st.queue.retain(|q| q != id);
        st.runs.remove(id);
        drop(st);
        let _ = std::fs::remove_file(run_path(&self.inner.settings.data_dir, id));
        Ok(())
    }

    /// Info of a finished run plus its game records (from disk).
    fn records(&self, id: &str) -> Result<(RunInfo, Option<Summary>, Vec<GameRecord>), LabError> {
        let (info, summary) = self.get(id).ok_or_else(LabError::no_run)?;
        if !info.status.finished() {
            return Err(LabError::conflict("run has not finished yet"));
        }
        if info.status == RunStatus::Failed {
            return Err(LabError::conflict("run failed and has no records"));
        }
        let stored = read_run(&self.inner.settings.data_dir, id)
            .map_err(|e| LabError::internal(format!("cannot read run {id}: {e}")))?;
        Ok((info, summary, stored.records))
    }
}

fn now_millis() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis())
}

fn load_runs(dir: &FsPath, state: &mut Book) {
    let Ok(read) = std::fs::read_dir(dir) else {
        return;
    };
    for item in read.flatten() {
        let path = item.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let Some(id) = path.file_stem().and_then(|s| s.to_str()).map(str::to_string) else {
            continue;
        };
        if !valid_id(&id) {
            continue;
        }
        match read_run(dir, &id) {
            Ok(stored) if stored.info.id == id && stored.info.status.finished() => {
                state.runs.insert(
                    id,
                    Entry {
                        info: stored.info,
                        summary: stored.summary,
                        control: Arc::default(),
                    },
                );
            }
            Ok(_) => eprintln!("lab: ignoring {}: unexpected content", path.display()),
            Err(e) => eprintln!("lab: ignoring {}: {e}", path.display()),
        }
    }
}

impl LabInner {
    fn game(&self, id: &str) -> Option<&dyn GameLab> {
        self.games.iter().find(|g| g.id() == id).map(|g| &**g)
    }

    /// Keeps the building cards unchanged while `civ-draft` games are played.
    fn lease_cards(&self, game: &str) -> Option<civ_draft::data::CardsLease> {
        (game == CIV_DRAFT).then(|| self.cards.lease())
    }

    /// Worker thread: runs queued jobs one after another.
    fn work(&self) {
        loop {
            let id = {
                let mut st = lock(&self.state);
                loop {
                    if st.shutdown {
                        return;
                    }
                    if let Some(id) = st.queue.pop_front() {
                        if let Some(e) = st.runs.get_mut(&id) {
                            e.info.status = RunStatus::Running;
                            e.info.started_at = Some(now_secs());
                            break id;
                        }
                        continue;
                    }
                    st = self.wake.wait(st).unwrap_or_else(|e| e.into_inner());
                }
            };
            self.run_job(&id);
        }
    }

    fn run_job(&self, id: &str) {
        let (scenario, control) = {
            let st = lock(&self.state);
            let Some(e) = st.runs.get(id) else { return };
            (e.info.scenario.clone(), e.control.clone())
        };
        let Some(game) = self.game(&scenario.game) else {
            self.finish(id, RunStatus::Failed, Some("unknown game".into()), Vec::new());
            return;
        };
        let lease = self.lease_cards(&scenario.game);
        let records = simulate(game, &scenario, self.settings.threads, &control);
        drop(lease);
        // A cancel that arrives after the last game does not change the run.
        let status = if control.cancel.load(Ordering::Relaxed)
            && (records.len() as u64) < scenario.games
        {
            RunStatus::Cancelled
        } else {
            RunStatus::Done
        };
        self.finish(id, status, None, records);
    }

    /// Stores the outcome of a run: summary, file, in-memory entry, pruning.
    fn finish(&self, id: &str, status: RunStatus, error: Option<String>, records: Vec<GameRecord>) {
        let mut info = {
            let st = lock(&self.state);
            let Some(e) = st.runs.get(id) else { return };
            e.info.clone()
        };
        let summary = match (status, records.is_empty()) {
            (RunStatus::Failed, _) | (_, true) => None,
            _ => self.game(&info.scenario.game).and_then(|g| {
                let schema = g.describe();
                catch_unwind(AssertUnwindSafe(|| ::lab::summarize(&records, &schema))).ok()
            }),
        };
        info.status = status;
        info.finished_at = Some(now_secs());
        info.done = records.len() as u64;
        info.error = error;
        let mut stored = StoredRun {
            info,
            summary,
            records,
        };
        // Without a file a run is only a summary in memory: show it as failed
        // instead of silently losing it.
        let written = write_run(&self.settings.data_dir, &stored);
        if let Err(e) = &written {
            eprintln!("lab: cannot persist run {id}: {e}");
            stored.info.status = RunStatus::Failed;
            stored.info.error = Some(format!("cannot persist run: {e}"));
        }
        let mut st = lock(&self.state);
        if let Some(entry) = st.runs.get_mut(id) {
            entry.info = stored.info;
            entry.summary = stored.summary;
        } else if written.is_ok() {
            // Deleted while finishing: do not leave the file behind.
            let _ = std::fs::remove_file(run_path(&self.settings.data_dir, id));
        }
        drop(st);
        self.prune();
    }

    /// Deletes the oldest finished runs beyond [`LabSettings::max_runs`].
    fn prune(&self) {
        let keep = self.settings.max_runs.max(1);
        let mut st = lock(&self.state);
        let mut finished: Vec<(u64, String)> = st
            .runs
            .values()
            .filter(|e| e.info.status.finished())
            .map(|e| (e.info.created_at, e.info.id.clone()))
            .collect();
        if finished.len() <= keep {
            return;
        }
        finished.sort();
        let excess = finished.len() - keep;
        for (_, id) in finished.into_iter().take(excess) {
            st.runs.remove(&id);
            let _ = std::fs::remove_file(run_path(&self.settings.data_dir, &id));
        }
    }
}

/// Plays the games of `scenario` on up to `threads` threads. Stops early when
/// `control.cancel` is set. Records come back sorted by game index.
fn simulate(
    game: &dyn GameLab,
    scenario: &Scenario,
    threads: usize,
    control: &Control,
) -> Vec<GameRecord> {
    let next = AtomicU64::new(0);
    let out = Mutex::new(Vec::with_capacity(scenario.games.min(1 << 16) as usize));
    let workers = (threads.max(1) as u64).min(scenario.games).max(1);
    thread::scope(|s| {
        for _ in 0..workers {
            s.spawn(|| loop {
                if control.cancel.load(Ordering::Relaxed) {
                    return;
                }
                let index = next.fetch_add(1, Ordering::Relaxed);
                if index >= scenario.games {
                    return;
                }
                let record = play(game, scenario, index, false);
                control.done.fetch_add(1, Ordering::Relaxed);
                lock(&out).push(record);
            });
        }
    });
    let mut records = out.into_inner().unwrap_or_else(|e| e.into_inner());
    records.sort_by_key(|r| r.index);
    records
}

/// One game; a panic inside the game becomes an error record.
fn play(game: &dyn GameLab, scenario: &Scenario, index: u64, trace: bool) -> GameRecord {
    catch_unwind(AssertUnwindSafe(|| {
        ::lab::run_one(game, scenario, index, trace)
    }))
    .unwrap_or_else(|_| {
        let mut r = GameRecord::failed(
            scenario.game_seed(index),
            0,
            "the game panicked".into(),
            false,
        );
        r.index = index;
        r.profiles = scenario.seat_profiles(index);
        r
    })
}

// ---------------------------------------------------------------------------
// Errors

/// An API error: status plus `{"type":"error","code":..,"message":..}`.
#[derive(Debug)]
pub struct LabError {
    status: StatusCode,
    code: &'static str,
    message: String,
}

impl LabError {
    fn new(status: StatusCode, code: &'static str, message: impl Into<String>) -> Self {
        LabError {
            status,
            code,
            message: message.into(),
        }
    }
    fn bad(message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, "bad_request", message)
    }
    fn conflict(message: impl Into<String>) -> Self {
        Self::new(StatusCode::CONFLICT, "conflict", message)
    }
    fn internal(message: impl Into<String>) -> Self {
        Self::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", message)
    }
    fn no_run() -> Self {
        Self::new(StatusCode::NOT_FOUND, "not_found", "no such run")
    }
}

impl IntoResponse for LabError {
    fn into_response(self) -> Response {
        (
            self.status,
            Json(json!({"type": "error", "code": self.code, "message": self.message})),
        )
            .into_response()
    }
}

// ---------------------------------------------------------------------------
// Password gate

/// Constant-time byte comparison (the time depends on the lengths only).
pub(crate) fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    let mut diff = a.len() ^ b.len();
    for i in 0..a.len().max(b.len()) {
        let x = a.get(i).copied().unwrap_or(0);
        let y = b.get(i).copied().unwrap_or(0);
        diff |= usize::from(std::hint::black_box(x ^ y));
    }
    diff == 0
}

impl LabInner {
    /// True while too many authentications failed recently.
    fn throttled(&self) -> bool {
        let mut gate = lock(&self.gate);
        let now = Instant::now();
        while gate
            .fails
            .front()
            .is_some_and(|t| now.duration_since(*t) > FAIL_WINDOW)
        {
            gate.fails.pop_front();
        }
        gate.fails.len() >= MAX_FAILS
    }

    fn record_fail(&self) {
        lock(&self.gate).fails.push_back(Instant::now());
    }

    fn password_ok(&self, given: &[u8]) -> bool {
        ct_eq(given, self.settings.password.as_bytes())
    }

    fn session_ok(&self, token: &str) -> bool {
        let mut gate = lock(&self.gate);
        let now = Instant::now();
        gate.sessions
            .retain(|(_, t)| now.duration_since(*t) < SESSION_TTL);
        let mut found = false;
        for (t, _) in &gate.sessions {
            found |= ct_eq(t.as_bytes(), token.as_bytes());
        }
        found
    }

    fn new_session(&self) -> String {
        let token: String = (0..32)
            .map(|_| format!("{:02x}", rand::random::<u8>()))
            .collect();
        let mut gate = lock(&self.gate);
        gate.sessions.push((token.clone(), Instant::now()));
        let excess = gate.sessions.len().saturating_sub(MAX_SESSIONS);
        gate.sessions.drain(..excess);
        token
    }

    fn drop_session(&self, token: &str) {
        lock(&self.gate)
            .sessions
            .retain(|(t, _)| !ct_eq(t.as_bytes(), token.as_bytes()));
    }
}

/// All values of the cookie `name` (a browser may send several with
/// different paths, most specific first).
fn cookie_values<'a>(headers: &'a HeaderMap, name: &'a str) -> impl Iterator<Item = &'a str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|kv| kv.trim().split_once('='))
        .filter(move |(k, _)| *k == name)
        .map(|(_, v)| v)
}

fn unauthorized() -> Response {
    LabError::new(
        StatusCode::UNAUTHORIZED,
        "unauthorized",
        "lab password required",
    )
    .into_response()
}

/// Checks the lab password (header) or session cookie. `Err` carries the
/// response to send: 404 without a lab, 401, or 429 when throttled.
pub(crate) fn authorize(state: &AppState, headers: &HeaderMap) -> Result<(), Response> {
    let Some(lab) = state.lab() else {
        return Err(not_found_response());
    };
    let inner = &lab.inner;
    let has_cookie = cookie_values(headers, SESSION_COOKIE).next().is_some();
    // A valid session always passes (any of the sent cookies: a stale
    // legacy-path one may come first), so an attacker burning the failure
    // budget cannot lock out a logged-in user.
    if cookie_values(headers, SESSION_COOKIE).fold(false, |ok, t| inner.session_ok(t) | ok) {
        return Ok(());
    }
    if inner.throttled() {
        return Err(LabError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "too_many_attempts",
            "too many failed attempts, wait a minute",
        )
        .into_response());
    }
    match headers.get(PASSWORD_HEADER) {
        Some(p) if inner.password_ok(p.as_bytes()) => Ok(()),
        Some(_) => {
            inner.record_fail();
            Err(unauthorized())
        }
        None => {
            // No credentials at all is not a guess; a bad cookie is.
            if has_cookie {
                inner.record_fail();
            }
            Err(unauthorized())
        }
    }
}

async fn auth(State(state): State<AppState>, req: Request, next: Next) -> Response {
    match authorize(&state, req.headers()) {
        Ok(()) => next.run(req).await,
        Err(r) => r,
    }
}

fn not_found_response() -> Response {
    LabError::new(StatusCode::NOT_FOUND, "not_found", "unknown API path").into_response()
}

async fn not_found() -> Response {
    not_found_response()
}

#[derive(Deserialize)]
struct Login {
    password: String,
}

/// Expires the cookie the lab used to set with `Path=/api/lab`.
fn legacy_cookie_header() -> HeaderValue {
    HeaderValue::from_static("lab_session=; Path=/api/lab; Max-Age=0; HttpOnly; SameSite=Strict")
}

fn cookie_header(headers: &HeaderMap, token: &str, max_age: u64) -> HeaderValue {
    let secure = headers
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.eq_ignore_ascii_case("https"));
    let mut c = format!(
        "{SESSION_COOKIE}={token}; Path=/api; Max-Age={max_age}; HttpOnly; SameSite=Strict"
    );
    if secure {
        c.push_str("; Secure");
    }
    HeaderValue::from_str(&c).expect("cookie is ASCII")
}

async fn login(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Result<Json<Login>, axum::extract::rejection::JsonRejection>,
) -> Response {
    let Some(lab) = state.lab() else {
        return not_found().await;
    };
    let inner = &lab.inner;
    if inner.throttled() {
        return LabError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "too_many_attempts",
            "too many failed attempts, wait a minute",
        )
        .into_response();
    }
    let Ok(Json(body)) = body else {
        return LabError::bad("expected {\"password\": \"...\"}").into_response();
    };
    if !inner.password_ok(body.password.as_bytes()) {
        inner.record_fail();
        return unauthorized();
    }
    let token = inner.new_session();
    (
        AppendHeaders([
            (
                header::SET_COOKIE,
                cookie_header(&headers, &token, SESSION_TTL.as_secs()),
            ),
            (header::SET_COOKIE, legacy_cookie_header()),
        ]),
        Json(json!({"ok": true})),
    )
        .into_response()
}

async fn logout(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let Some(lab) = state.lab() else {
        return not_found().await;
    };
    for t in cookie_values(&headers, SESSION_COOKIE) {
        lab.inner.drop_session(t);
    }
    (
        AppendHeaders([
            (header::SET_COOKIE, cookie_header(&headers, "", 0)),
            (header::SET_COOKIE, legacy_cookie_header()),
        ]),
        Json(json!({"ok": true})),
    )
        .into_response()
}

// ---------------------------------------------------------------------------
// Handlers

fn lab_of(state: &AppState) -> Result<&Lab, LabError> {
    state
        .lab()
        .ok_or_else(|| LabError::new(StatusCode::NOT_FOUND, "not_found", "lab is disabled"))
}

async fn games(State(state): State<AppState>) -> Result<Json<Value>, LabError> {
    let lab = lab_of(&state)?;
    let s = lab.settings();
    Ok(Json(json!({
        "games": lab.schemas(),
        "limits": {
            "max_games": s.max_games,
            "max_runs": s.max_runs,
            "max_queue": MAX_QUEUE,
            "threads": s.threads,
        },
        "build_id": s.build_id,
    })))
}

async fn create_run(
    State(state): State<AppState>,
    body: Result<Json<Scenario>, axum::extract::rejection::JsonRejection>,
) -> Result<Response, LabError> {
    let lab = lab_of(&state)?;
    let Json(scenario) = body.map_err(|e| LabError::bad(e.body_text()))?;
    let info = lab.submit(scenario)?;
    Ok((StatusCode::ACCEPTED, Json(info)).into_response())
}

async fn list_runs(State(state): State<AppState>) -> Result<Json<Value>, LabError> {
    Ok(Json(json!({ "runs": lab_of(&state)?.list() })))
}

async fn get_run(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<Value>, LabError> {
    let (info, summary) = lab_of(&state)?.get(&id).ok_or_else(LabError::no_run)?;
    let mut v = serde_json::to_value(info).expect("run info serializes");
    v["summary"] = serde_json::to_value(summary).expect("summary serializes");
    Ok(Json(v))
}

async fn delete_run(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<StatusCode, LabError> {
    lab_of(&state)?.delete(&id)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn cancel_run(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<RunInfo>, LabError> {
    Ok(Json(lab_of(&state)?.cancel(&id)?))
}

#[derive(Deserialize, Default)]
struct GamesQuery {
    /// `interesting` (default), `index`, `seed`, `steps`, `margin`.
    sort: Option<String>,
    /// `asc` (default) or `desc`.
    order: Option<String>,
    /// Record outcome tag.
    outcome: Option<String>,
    /// `ok` or `error`.
    status: Option<String>,
    /// Profile id playing in any seat.
    profile: Option<String>,
    /// Seat that won.
    winner: Option<usize>,
    offset: Option<usize>,
    limit: Option<usize>,
}

#[derive(Serialize)]
struct Row<'a> {
    #[serde(flatten)]
    record: &'a GameRecord,
    /// Score gap between first and second place.
    margin: i32,
    interesting: Option<RowInterest<'a>>,
}

#[derive(Serialize)]
struct RowInterest<'a> {
    kind: InterestKind,
    note: &'a str,
}

/// Score gap between the best and the second best seat (0 without scores).
fn margin(r: &GameRecord) -> i32 {
    let mut s = r.scores.clone();
    s.sort_unstable_by(|a, b| b.cmp(a));
    match s.as_slice() {
        [a, b, ..] => a - b,
        _ => 0,
    }
}

async fn run_games(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<GamesQuery>,
) -> Result<Json<Value>, LabError> {
    let lab = lab_of(&state)?.clone();
    let sort = q.sort.as_deref().unwrap_or("interesting");
    if !["interesting", "index", "seed", "steps", "margin"].contains(&sort) {
        return Err(LabError::bad("sort must be interesting, index, seed, steps or margin"));
    }
    let desc = match q.order.as_deref() {
        None | Some("asc") => false,
        Some("desc") => true,
        _ => return Err(LabError::bad("order must be asc or desc")),
    };
    if !matches!(q.status.as_deref(), None | Some("ok") | Some("error")) {
        return Err(LabError::bad("status must be ok or error"));
    }
    let (_, summary, records) = {
        let lab = lab.clone();
        let id = id.clone();
        tokio::task::spawn_blocking(move || lab.records(&id))
            .await
            .map_err(|e| LabError::internal(e.to_string()))??
    };
    // Rank of the games the summary flags, in the summary's order.
    let flagged: BTreeMap<u64, (usize, InterestKind, &str)> = summary
        .as_ref()
        .map(|s| {
            let mut m = BTreeMap::new();
            for (rank, i) in s.interesting.iter().enumerate() {
                m.entry(i.seed).or_insert((rank, i.kind, i.note.as_str()));
            }
            m
        })
        .unwrap_or_default();

    let mut rows: Vec<&GameRecord> = records
        .iter()
        .filter(|r| q.outcome.as_ref().is_none_or(|o| &r.outcome == o))
        .filter(|r| match q.status.as_deref() {
            Some("ok") => r.completed(),
            Some("error") => !r.completed(),
            _ => true,
        })
        .filter(|r| q.profile.as_ref().is_none_or(|p| r.profiles.contains(p)))
        .filter(|r| q.winner.is_none_or(|w| r.winners.contains(&w)))
        .collect();
    match sort {
        "interesting" => rows.sort_by_key(|r| {
            (
                flagged.get(&r.seed).map_or(usize::MAX, |f| f.0),
                r.index,
            )
        }),
        "index" => rows.sort_by_key(|r| r.index),
        "seed" => rows.sort_by_key(|r| (r.seed, r.index)),
        "steps" => rows.sort_by_key(|r| (r.steps, r.index)),
        _ => rows.sort_by_key(|r| (margin(r), r.index)),
    }
    if desc && sort != "interesting" {
        rows.reverse();
    }
    let total = rows.len();
    let offset = q.offset.unwrap_or(0);
    let limit = q.limit.unwrap_or(DEFAULT_PAGE).clamp(1, MAX_PAGE);
    let page: Vec<Row> = rows
        .into_iter()
        .skip(offset)
        .take(limit)
        .map(|r| Row {
            record: r,
            margin: margin(r),
            interesting: flagged
                .get(&r.seed)
                .map(|&(_, kind, note)| RowInterest { kind, note }),
        })
        .collect();
    Ok(Json(json!({
        "run_id": id,
        "total": total,
        "offset": offset,
        "limit": limit,
        "games": page,
    })))
}

async fn game_log(
    State(state): State<AppState>,
    Path((id, seed)): Path<(String, u64)>,
) -> Result<Json<Value>, LabError> {
    let lab = lab_of(&state)?.clone();
    let _permit = lab
        .inner
        .replays
        .acquire()
        .await
        .map_err(|e| LabError::internal(e.to_string()))?;
    let work = lab.clone();
    let run_id = id.clone();
    let out = tokio::task::spawn_blocking(move || -> Result<Value, LabError> {
        let (info, _, records) = work.records(&run_id)?;
        let stored = records
            .iter()
            .find(|r| r.seed == seed)
            .ok_or_else(|| LabError::new(StatusCode::NOT_FOUND, "not_found", "no such game"))?;
        let game = work
            .inner
            .game(&info.scenario.game)
            .ok_or_else(|| LabError::internal("game is not registered any more"))?;
        let lease = work.inner.lease_cards(&info.scenario.game);
        let replay = play(game, &info.scenario, stored.index, true);
        drop(lease);
        let mut plain = replay.clone();
        plain.trace = None;
        plain.frames = None;
        let matches_stored = &plain == stored;
        let current = &work.inner.settings.build_id;
        let mut warnings = Vec::new();
        if &info.build_id != current {
            warnings.push(format!(
                "The run was played by build {}, the server now runs build {current}: the replay can differ from the stored record.",
                info.build_id
            ));
        } else if !matches_stored {
            warnings.push("The replay differs from the stored record.".to_string());
        }
        Ok(json!({
            "run_id": run_id,
            "seed": seed,
            "index": stored.index,
            "build_id": current,
            "run_build_id": info.build_id,
            "matches_stored": matches_stored,
            "warning": warnings.first(),
            "record": replay,
        }))
    })
    .await
    .map_err(|e| LabError::internal(e.to_string()))??;
    Ok(Json(out))
}

#[derive(Deserialize)]
struct CompareQuery {
    a: String,
    b: String,
}

async fn compare_runs(
    State(state): State<AppState>,
    Query(q): Query<CompareQuery>,
) -> Result<Json<Value>, LabError> {
    let lab = lab_of(&state)?.clone();
    let out = tokio::task::spawn_blocking(move || -> Result<Value, LabError> {
        let (ia, _, ra) = lab.records(&q.a)?;
        let (ib, _, rb) = lab.records(&q.b)?;
        if ia.scenario.game != ib.scenario.game {
            return Err(LabError::bad("runs are of different games"));
        }
        let game = lab
            .inner
            .game(&ia.scenario.game)
            .ok_or_else(|| LabError::internal("game is not registered any more"))?;
        let comparison = ::lab::compare(&ra, &rb, &game.describe());
        let mut warnings = Vec::new();
        if ia.scenario.seed != ib.scenario.seed {
            warnings.push(
                "The runs use different seeds: games are paired by seed, so few or none can be compared."
                    .to_string(),
            );
        }
        if ia.scenario.players != ib.scenario.players {
            warnings.push("The runs have different numbers of players.".to_string());
        }
        Ok(json!({
            "a": ia,
            "b": ib,
            "comparison": comparison,
            "warnings": warnings,
        }))
    })
    .await
    .map_err(|e| LabError::internal(e.to_string()))??;
    Ok(Json(out))
}

#[derive(Deserialize)]
struct InspectBody {
    link: String,
    track: Option<String>,
}

/// Reads a track generator link for the Lądowanie panel.
async fn inspect_landing_link(
    State(state): State<AppState>,
    body: Result<Json<InspectBody>, axum::extract::rejection::JsonRejection>,
) -> Result<Json<Value>, LabError> {
    lab_of(&state)?;
    let Json(b) = body.map_err(|e| LabError::bad(e.body_text()))?;
    let track = b.track.as_deref().filter(|t| !t.is_empty());
    let out = crew_landing::lab::inspect_link(&b.link, track).map_err(LabError::bad)?;
    Ok(Json(serde_json::to_value(out).map_err(|e| LabError::internal(e.to_string()))?))
}

/// Routes under `/api/lab`. Without a configured lab every path is 404.
pub fn router(state: &AppState) -> Router<AppState> {
    if state.lab().is_none() {
        return Router::new().fallback(not_found);
    }
    let gated = Router::new()
        .route("/games", get(games))
        .route("/runs", post(create_run).get(list_runs))
        .route("/runs/{id}", get(get_run).delete(delete_run))
        .route("/runs/{id}/cancel", post(cancel_run))
        .route("/runs/{id}/games", get(run_games))
        .route("/runs/{id}/games/{seed}/log", get(game_log))
        .route("/compare", get(compare_runs))
        .route("/crew-landing/inspect", post(inspect_landing_link))
        .route_layer(middleware::from_fn_with_state(state.clone(), auth));
    Router::new()
        .route("/login", post(login))
        .route("/logout", post(logout))
        .merge(gated)
        .fallback(not_found)
}
