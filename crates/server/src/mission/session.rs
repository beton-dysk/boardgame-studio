//! In-memory mission sessions: one [`MissionEngine`] plus a broadcast channel
//! to every connected TV and controller. Sessions expire like rooms.

use super::engine::{MissionEngine, ToolOutput};
use crate::lock;
use rand::Rng as _;
use serde_json::json;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::broadcast;

/// Most sessions kept at the same time.
pub const MAX_SESSIONS: usize = 200;
const CODE_ALPHABET: &[u8] = b"ABCDEFGHJKMNPQRSTUVWXYZ23456789";
const CODE_LEN: usize = 5;

/// One mission session.
pub struct Session {
    engine: Mutex<MissionEngine>,
    tx: broadcast::Sender<Arc<str>>,
    seq: AtomicU64,
    active: Mutex<Instant>,
}

impl Session {
    fn new(code: &str) -> Self {
        let (tx, _) = broadcast::channel(256);
        Session {
            engine: Mutex::new(MissionEngine::new(code)),
            tx,
            seq: AtomicU64::new(1),
            active: Mutex::new(Instant::now()),
        }
    }

    pub fn subscribe(&self) -> broadcast::Receiver<Arc<str>> {
        self.touch();
        self.tx.subscribe()
    }

    pub fn touch(&self) {
        *lock(&self.active) = Instant::now();
    }

    fn idle(&self) -> Duration {
        lock(&self.active).elapsed()
    }

    /// The `state` message for the current state.
    pub fn state_msg(&self) -> String {
        let e = lock(&self.engine);
        Self::state_json(&e)
    }

    fn state_json(e: &MissionEngine) -> String {
        json!({"type": "state", "state": e.state(), "summary": e.summary()}).to_string()
    }

    /// Current `{state, summary}`, for REST.
    pub fn snapshot(&self) -> serde_json::Value {
        let e = lock(&self.engine);
        json!({"state": e.state(), "summary": e.summary()})
    }

    /// Runs an engine action. On success broadcasts the new state and one
    /// `play` message per emitted event. Returns the output and the summary.
    pub fn apply(&self, f: impl FnOnce(&mut MissionEngine) -> ToolOutput) -> (ToolOutput, String) {
        self.touch();
        let mut e = lock(&self.engine);
        let out = f(&mut e);
        if out.ok {
            // Sending while holding the lock keeps broadcast order = apply order.
            let _ = self.tx.send(Self::state_json(&e).into());
            for ev in &out.events {
                let seq = self.seq.fetch_add(1, Ordering::Relaxed);
                let _ = self
                    .tx
                    .send(json!({"type": "play", "event": ev, "seq": seq}).to_string().into());
            }
        }
        (out, e.summary())
    }
}

/// All sessions.
#[derive(Default)]
pub struct Sessions {
    map: Mutex<HashMap<String, Arc<Session>>>,
}

impl Sessions {
    /// Creates a session; `None` when too many are open.
    pub fn create(&self) -> Option<String> {
        let mut map = lock(&self.map);
        if map.len() >= MAX_SESSIONS {
            return None;
        }
        let mut rng = rand::rng();
        let code = loop {
            let code: String = (0..CODE_LEN)
                .map(|_| CODE_ALPHABET[rng.random_range(0..CODE_ALPHABET.len())] as char)
                .collect();
            if !map.contains_key(&code) {
                break code;
            }
        };
        map.insert(code.clone(), Arc::new(Session::new(&code)));
        Some(code)
    }

    /// Session by code (case-insensitive).
    pub fn get(&self, code: &str) -> Option<Arc<Session>> {
        lock(&self.map)
            .get(&code.trim().to_ascii_uppercase())
            .cloned()
    }

    /// Removes sessions idle for longer than `idle`; returns how many.
    pub fn reap(&self, idle: Duration) -> usize {
        let mut map = lock(&self.map);
        let before = map.len();
        map.retain(|_, s| s.idle() < idle);
        before - map.len()
    }
}
