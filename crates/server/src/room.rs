//! One room: seats, the authoritative game and the bots.
//!
//! The room is game-agnostic: it owns the lobby, the seats and the
//! connections, and drives a [`Match`] (see [`crate::games`]). It never sends
//! shared state that contains hidden information: every connected seat gets
//! the messages the match builds from the engine view of that seat only.
//!
//! Bots whose game answers at once (`civ-draft`) resolve inside the call that
//! needs them. Other bots (`wire-coop`) move one action at a time from a
//! background task after [`RoomEnv::bot_delay`], so humans can follow.

use crate::cards::CardSource;
use crate::games::{CivMatch, GameConfig, Match, WireMatch};
use crate::lock;
use crate::protocol::{CreateRoom, ErrorCode, RoomInfo, RoomStatus, SeatInfo, SeatKind, ServerMsg};
use civ_draft::CivDraft;
use engine::PlayerId;
use rand::Rng as _;
use serde_json::Value;
use std::sync::{Mutex, Weak};
use std::time::{Duration, Instant};
use tokio::sync::mpsc::UnboundedSender;
use wire_coop::WireCoop;

/// Longest accepted player name, in characters.
pub const MAX_NAME_CHARS: usize = 24;

/// A connected client of a seat.
#[derive(Debug)]
pub struct Conn {
    pub id: u64,
    pub tx: UnboundedSender<String>,
}

impl Conn {
    fn send(&self, msg: &ServerMsg) {
        self.send_text(msg.to_json());
    }

    fn send_text(&self, text: String) {
        // A closed channel means the socket is going away; the session
        // cleans up the seat.
        let _ = self.tx.send(text);
    }
}

#[derive(Debug)]
struct Seat {
    kind: SeatKind,
    /// Secret of the human who claimed the seat (reconnect key).
    token: Option<String>,
    name: Option<String>,
    conn: Option<Conn>,
}

/// Error of a room operation, sent to the client as an `error` message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoomError {
    pub code: ErrorCode,
    pub message: String,
}

impl RoomError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        RoomError {
            code,
            message: message.into(),
        }
    }

    pub fn to_msg(&self) -> ServerMsg {
        ServerMsg::error(self.code, self.message.clone())
    }
}

/// What a room needs from its surroundings.
#[derive(Clone, Debug)]
pub struct RoomEnv {
    /// Pause before each bot move of games with step-by-step bots. Zero
    /// plays every bot move at once.
    pub bot_delay: Duration,
    /// The room itself, for the bot task. Empty (`Weak::new()`) in tests that
    /// run without a runtime: bots then also move at once.
    pub me: Weak<Mutex<Room>>,
    /// The building cards a new `civ-draft` game is played with.
    pub cards: CardSource,
}

impl RoomEnv {
    /// Bots move at once and no task is spawned.
    pub fn immediate() -> Self {
        RoomEnv {
            bot_delay: Duration::ZERO,
            me: Weak::new(),
            cards: CardSource::default(),
        }
    }
}

#[derive(Debug)]
pub struct Room {
    pub code: String,
    config: GameConfig,
    seats: Vec<Seat>,
    host: Option<PlayerId>,
    status: RoomStatus,
    game: Option<Box<dyn Match>>,
    seed: u64,
    last_active: Instant,
    env: RoomEnv,
    /// A background task is playing the bot moves.
    bot_task: bool,
}

/// Validates a create-room request and returns the game settings.
pub fn validate(req: &CreateRoom) -> Result<GameConfig, RoomError> {
    GameConfig::parse(req)
}

/// Random secret for a seat.
pub fn new_token() -> String {
    let mut rng = rand::rng();
    (0..32)
        .map(|_| char::from_digit(rng.random_range(0..16), 16).unwrap())
        .collect()
}

/// Trims a player name, drops control characters and limits its length.
fn clean_name(name: Option<String>) -> Option<String> {
    let name: String = name?
        .chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .trim()
        .chars()
        .take(MAX_NAME_CHARS)
        .collect();
    (!name.is_empty()).then_some(name)
}

/// Plays the bot moves of `room`, one per `delay`, until a human is up.
async fn drive_bots(room: Weak<Mutex<Room>>, delay: Duration) {
    loop {
        tokio::time::sleep(delay).await;
        let Some(room) = room.upgrade() else {
            return;
        };
        let more = lock(&room).bot_tick();
        if !more {
            return;
        }
    }
}

impl Room {
    /// New room in the lobby; `config` comes from the [`validate`]d `req`.
    pub fn new(
        code: String,
        req: &CreateRoom,
        config: GameConfig,
        seed: u64,
        env: RoomEnv,
    ) -> Self {
        let seats = (0..req.seats)
            .map(|s| Seat {
                kind: if req.bots.contains(&s) {
                    SeatKind::Bot
                } else {
                    SeatKind::Human
                },
                token: None,
                name: None,
                conn: None,
            })
            .collect();
        Room {
            code,
            config,
            seats,
            host: None,
            status: RoomStatus::Lobby,
            game: None,
            seed,
            last_active: Instant::now(),
            env,
            bot_task: false,
        }
    }

    pub fn last_active(&self) -> Instant {
        self.last_active
    }

    pub fn status(&self) -> RoomStatus {
        self.status
    }

    /// The authoritative `civ-draft` state (tests and tools).
    pub fn game(&self) -> Option<&CivDraft> {
        let m = self.game.as_ref()?.as_any().downcast_ref::<CivMatch>()?;
        Some(m.game())
    }

    /// The authoritative `wire-coop` state (tests and tools).
    pub fn wire_game(&self) -> Option<&WireCoop> {
        let m = self.game.as_ref()?.as_any().downcast_ref::<WireMatch>()?;
        Some(m.game())
    }

    fn touch(&mut self) {
        self.last_active = Instant::now();
    }

    pub fn info(&self) -> RoomInfo {
        RoomInfo {
            room: self.code.clone(),
            game: self.config.id().to_string(),
            ruleset: self.config.id().to_string(),
            sides: self.config.sides(),
            config: self.config.public_config(),
            status: self.status,
            host: self.host,
            seats: self
                .seats
                .iter()
                .enumerate()
                .map(|(i, s)| SeatInfo {
                    seat: i,
                    kind: s.kind,
                    taken: s.kind == SeatKind::Bot || s.token.is_some(),
                    connected: s.conn.is_some(),
                    name: s.name.clone(),
                })
                .collect(),
        }
    }

    /// Claims a free human seat, or reconnects to the seat owning `token`.
    /// On success the client gets `joined`, `room` and, once the game runs,
    /// its `state`.
    pub fn join(
        &mut self,
        token: Option<&str>,
        name: Option<String>,
        conn: Conn,
    ) -> Result<PlayerId, RoomError> {
        self.touch();
        let name = clean_name(name);
        let known = token.and_then(|t| {
            self.seats
                .iter()
                .position(|s| s.token.as_deref() == Some(t))
        });
        let seat = match known {
            Some(seat) => {
                if let Some(old) = self.seats[seat].conn.take() {
                    if old.id != conn.id {
                        old.send(&ServerMsg::error(
                            ErrorCode::Replaced,
                            "this seat was opened in another window",
                        ));
                    }
                }
                seat
            }
            None => {
                if self.status != RoomStatus::Lobby {
                    return Err(RoomError::new(
                        ErrorCode::GameStarted,
                        "the game has already started",
                    ));
                }
                let seat = self
                    .seats
                    .iter()
                    .position(|s| s.kind == SeatKind::Human && s.token.is_none())
                    .ok_or_else(|| RoomError::new(ErrorCode::RoomFull, "no free seat"))?;
                self.seats[seat].token = Some(new_token());
                self.host.get_or_insert(seat);
                seat
            }
        };
        let s = &mut self.seats[seat];
        if name.is_some() {
            s.name = name;
        }
        s.conn = Some(conn);
        let joined = ServerMsg::Joined {
            room: self.code.clone(),
            seat,
            token: s.token.clone().expect("claimed seat"),
        };
        s.conn.as_ref().expect("just set").send(&joined);
        self.broadcast_room();
        if self.game.is_some() {
            self.send_state(seat);
        }
        Ok(seat)
    }

    /// The connection `conn_id` of `seat` closed.
    pub fn disconnect(&mut self, seat: PlayerId, conn_id: u64) {
        if self.seats[seat].conn.as_ref().map(|c| c.id) == Some(conn_id) {
            self.seats[seat].conn = None;
            self.broadcast_room();
        }
    }

    fn check_conn(&self, seat: PlayerId, conn_id: u64) -> Result<(), RoomError> {
        match &self.seats[seat].conn {
            Some(c) if c.id == conn_id => Ok(()),
            _ => Err(RoomError::new(
                ErrorCode::Replaced,
                "this seat was opened in another window",
            )),
        }
    }

    /// Starts the game. Allowed for the host, or for any seated human while
    /// the host is disconnected. Unclaimed human seats are played by bots.
    pub fn start(&mut self, seat: PlayerId, conn_id: u64) -> Result<(), RoomError> {
        self.check_conn(seat, conn_id)?;
        self.touch();
        if self.status != RoomStatus::Lobby {
            return Err(RoomError::new(
                ErrorCode::GameStarted,
                "the game has already started",
            ));
        }
        let host_away = self.host.is_none_or(|h| self.seats[h].conn.is_none());
        if self.host != Some(seat) && !host_away {
            return Err(RoomError::new(
                ErrorCode::NotHost,
                "only the host can start the game",
            ));
        }
        let bots: Vec<bool> = self
            .seats
            .iter()
            .map(|s| s.kind == SeatKind::Bot || s.token.is_none())
            .collect();
        let game = self.config.start(&bots, self.seed, &self.env.cards)?;
        for (s, &bot) in self.seats.iter_mut().zip(&bots) {
            if bot {
                s.kind = SeatKind::Bot;
            }
        }
        self.game = Some(game);
        self.status = RoomStatus::Playing;
        self.sync_status();
        self.advance_bots();
        self.broadcast_room();
        self.broadcast_state();
        Ok(())
    }

    /// Hands the move of `seat` to the game. What a move looks like depends
    /// on the game (`docs/protocol.md`).
    pub fn act(&mut self, seat: PlayerId, conn_id: u64, mv: Value) -> Result<(), RoomError> {
        self.check_conn(seat, conn_id)?;
        self.touch();
        let Some(game) = self
            .game
            .as_mut()
            .filter(|_| self.status == RoomStatus::Playing)
        else {
            return Err(RoomError::new(
                ErrorCode::NotRunning,
                "the game is not running",
            ));
        };
        if !game.to_act().contains(&seat) {
            return Err(RoomError::new(
                ErrorCode::NotYourTurn,
                "you do not act in this step",
            ));
        }
        game.act(seat, &mv)?;
        self.sync_status();
        self.advance_bots();
        self.broadcast_state();
        Ok(())
    }

    /// Marks the room over once the game has ended.
    fn sync_status(&mut self) {
        if self.status == RoomStatus::Playing
            && self.game.as_ref().is_some_and(|g| g.to_act().is_empty())
        {
            self.status = RoomStatus::Over;
        }
    }

    fn bot_work(&self) -> bool {
        self.status == RoomStatus::Playing && self.game.as_ref().is_some_and(|g| g.has_bot_work())
    }

    /// Gets pending bot moves done: by the background task after the bot
    /// delay, or at once when there is no delay or no runtime.
    fn advance_bots(&mut self) {
        if !self.bot_work() || self.bot_task {
            return;
        }
        if !self.env.bot_delay.is_zero() && self.env.me.strong_count() > 0 {
            if let Ok(runtime) = tokio::runtime::Handle::try_current() {
                self.bot_task = true;
                runtime.spawn(drive_bots(self.env.me.clone(), self.env.bot_delay));
                return;
            }
        }
        while self.bot_work() {
            self.game
                .as_mut()
                .expect("bot work needs a game")
                .bot_move();
        }
        self.sync_status();
    }

    /// One step of the bot task: plays one bot move and tells everybody.
    /// Returns whether more bot moves follow.
    fn bot_tick(&mut self) -> bool {
        if !self.bot_work() {
            self.bot_task = false;
            return false;
        }
        self.game
            .as_mut()
            .expect("bot work needs a game")
            .bot_move();
        self.sync_status();
        self.broadcast_state();
        let more = self.bot_work();
        self.bot_task = more;
        more
    }

    /// The messages for one seat (`state`, plus `game_over` at the end),
    /// built from that seat's view only.
    pub fn messages_for(&self, seat: PlayerId) -> Vec<Value> {
        self.game
            .as_ref()
            .map(|g| g.messages(seat))
            .unwrap_or_default()
    }

    fn send_state(&self, seat: PlayerId) {
        let Some(conn) = &self.seats[seat].conn else {
            return;
        };
        for msg in self.messages_for(seat) {
            conn.send_text(msg.to_string());
        }
    }

    fn broadcast_state(&self) {
        for seat in 0..self.seats.len() {
            self.send_state(seat);
        }
    }

    fn broadcast_room(&self) {
        let msg = ServerMsg::Room(self.info());
        for s in &self.seats {
            if let Some(c) = &s.conn {
                c.send(&msg);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::Sides;
    use serde_json::json;
    use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver};

    fn request(game: &str, seats: usize, bots: Vec<usize>) -> CreateRoom {
        CreateRoom {
            game: Some(game.into()),
            seats,
            bots,
            ..CreateRoom::default()
        }
    }

    fn room_of(req: CreateRoom) -> Room {
        let config = validate(&req).unwrap();
        Room::new("TEST1".into(), &req, config, 7, RoomEnv::immediate())
    }

    fn room(seats: usize, bots: Vec<usize>) -> Room {
        let mut req = request("civ-draft", seats, bots);
        req.sides = Some(Sides::Random);
        room_of(req)
    }

    fn conn(id: u64) -> (Conn, UnboundedReceiver<String>) {
        let (tx, rx) = unbounded_channel();
        (Conn { id, tx }, rx)
    }

    fn drain(rx: &mut UnboundedReceiver<String>) -> Vec<serde_json::Value> {
        let mut out = Vec::new();
        while let Ok(m) = rx.try_recv() {
            out.push(serde_json::from_str(&m).unwrap());
        }
        out
    }

    #[test]
    fn create_requests_are_validated() {
        let req = |game: &str, seats, bots: Vec<usize>| request(game, seats, bots);
        assert!(validate(&req("civ-draft", 3, vec![1, 2])).is_ok());
        assert!(validate(&req("civ-draft", 2, vec![])).is_err());
        assert!(validate(&req("civ-draft", 8, vec![])).is_err());
        assert!(validate(&req("civ-draft", 3, vec![0, 1, 2])).is_err());
        assert!(validate(&req("civ-draft", 3, vec![1, 1])).is_err());
        assert!(validate(&req("civ-draft", 3, vec![3])).is_err());
        assert!(validate(&req("chess", 3, vec![])).is_err());
        assert!(validate(&req("wire-coop", 2, vec![1])).is_ok());
        assert!(validate(&req("wire-coop", 1, vec![])).is_err());
        assert!(validate(&req("wire-coop", 6, vec![])).is_err());
        // No game: civ-draft. The old `ruleset` field still works.
        let mut old = request("civ-draft", 4, vec![]);
        old.game = None;
        assert!(validate(&old).is_ok());
        old.ruleset = Some("wire-coop".into());
        assert_eq!(validate(&old).unwrap().id(), "wire-coop");
        old.game = Some("civ-draft".into());
        assert!(validate(&old).is_err());
        // Settings of the other game are refused.
        let mut civ = request("civ-draft", 4, vec![]);
        civ.config = Some(json!({"mission": "example-basic"}));
        assert!(validate(&civ).is_err());
        let mut wire = request("wire-coop", 3, vec![]);
        wire.sides = Some(Sides::A);
        assert!(validate(&wire).is_err());
    }

    #[test]
    fn wire_coop_config_is_validated() {
        let with = |config: serde_json::Value| {
            let mut r = request("wire-coop", 3, vec![1]);
            r.config = Some(config);
            validate(&r)
        };
        assert!(with(json!({})).is_ok());
        assert!(with(json!({"mission": "example-hazard", "seed": 5})).is_ok());
        assert!(with(json!({"equipment": ["example-spyglass", "example-twin-guess"]})).is_ok());
        assert!(with(json!({"mission": "nope"})).is_err());
        assert!(with(json!({"equipment": ["nope"]})).is_err());
        assert!(with(json!({"equipment": ["example-spyglass", "example-spyglass"]})).is_err());
        assert!(with(json!({"colour": "red"})).is_err());
        // The mission sets the seat range: example-hazard needs 3-5.
        let mut two = request("wire-coop", 2, vec![]);
        two.config = Some(json!({"mission": "example-hazard"}));
        assert!(validate(&two).is_err());
    }

    #[test]
    fn names_are_cleaned() {
        assert_eq!(clean_name(Some("  Ola\u{7}  ".into())), Some("Ola".into()));
        assert_eq!(clean_name(Some("   ".into())), None);
        assert_eq!(
            clean_name(Some("x".repeat(100))).unwrap().chars().count(),
            MAX_NAME_CHARS
        );
    }

    #[test]
    fn seats_tokens_host_and_reconnect() {
        let mut r = room(3, vec![2]);
        let (c0, mut rx0) = conn(1);
        let (c1, _rx1) = conn(2);
        let (c2, _rx2) = conn(3);
        assert_eq!(r.join(None, Some("A".into()), c0), Ok(0));
        assert_eq!(r.join(None, None, c1), Ok(1));
        assert_eq!(
            r.join(None, None, c2).unwrap_err().code,
            ErrorCode::RoomFull
        );
        let msgs = drain(&mut rx0);
        assert_eq!(msgs[0]["type"], "joined");
        let token = msgs[0]["token"].as_str().unwrap().to_string();
        assert_eq!(token.len(), 32);
        assert_eq!(r.info().host, Some(0));

        // Only the host starts while it is connected.
        assert_eq!(r.start(1, 2).unwrap_err().code, ErrorCode::NotHost);
        r.start(0, 1).unwrap();
        assert_eq!(r.status(), RoomStatus::Playing);

        // Reconnect with the token from a new connection.
        let (c0b, mut rx0b) = conn(4);
        assert_eq!(r.join(Some(&token), None, c0b), Ok(0));
        assert!(drain(&mut rx0)
            .iter()
            .any(|m| m["type"] == "error" && m["code"] == "replaced"));
        let msgs = drain(&mut rx0b);
        assert!(msgs.iter().any(|m| m["type"] == "state"));
        // The replaced connection can no longer act.
        let legal = r.messages_for(0)[0]["legal"][0].clone();
        assert_eq!(
            r.act(0, 1, legal.clone()).unwrap_err().code,
            ErrorCode::Replaced
        );
        r.act(0, 4, legal).unwrap();
        // New humans cannot join a running game.
        let (c5, _rx5) = conn(5);
        assert_eq!(
            r.join(None, None, c5).unwrap_err().code,
            ErrorCode::GameStarted
        );
    }

    #[test]
    fn unclaimed_seats_become_bots_and_illegal_moves_are_rejected() {
        let mut r = room(4, vec![]);
        let (c0, _rx0) = conn(1);
        r.join(None, None, c0).unwrap();
        r.start(0, 1).unwrap();
        let info = r.info();
        assert!(info.seats[1..].iter().all(|s| s.kind == SeatKind::Bot));
        let state = &r.messages_for(0)[0];
        // Bots have already chosen: only the human is waited for.
        assert_eq!(state["waiting"], json!([0]));
        let bogus = json!({"kind": "discard", "card": 9999});
        assert_eq!(r.act(0, 1, bogus).unwrap_err().code, ErrorCode::IllegalMove);
        let garbage = json!({"kind": "dance"});
        assert_eq!(
            r.act(0, 1, garbage).unwrap_err().code,
            ErrorCode::BadRequest
        );
    }

    /// Picks the first setup mark, else the first solo cut, else the first
    /// guess, of a wire-coop state.
    fn pick(state: &serde_json::Value) -> serde_json::Value {
        let legal = state["legal"].as_array().unwrap();
        legal
            .iter()
            .find(|m| m["kind"] == "mark")
            .or_else(|| legal.iter().find(|m| m["kind"] == "solo_cut"))
            .or_else(|| legal.iter().find(|m| m["kind"] == "guess"))
            .expect("a main action is always legal")
            .clone()
    }

    #[test]
    fn wire_coop_room_plays_to_the_end_with_immediate_bots() {
        let mut req = request("wire-coop", 4, vec![1, 2]);
        req.config = Some(json!({"seed": 11}));
        let mut r = room_of(req);
        let (c0, mut rx0) = conn(1);
        let (c3, _rx3) = conn(2);
        r.join(None, None, c0).unwrap();
        r.join(None, None, c3).unwrap();
        // The seed is never published.
        assert!(!r.info().config.unwrap().to_string().contains("seed"));
        r.start(0, 1).unwrap();
        assert_eq!(r.info().game, "wire-coop");
        let mut moves = 0;
        while r.status() == RoomStatus::Playing {
            let state = r.messages_for(0).remove(0);
            if state["waiting"] == json!([0]) {
                r.act(0, 1, pick(&state)).unwrap();
                moves += 1;
            } else {
                // Seat 3 is a second human: it plays the same way.
                let state = r.messages_for(3).remove(0);
                assert_eq!(state["waiting"], json!([3]));
                r.act(3, 2, pick(&state)).unwrap();
            }
            assert!(moves < 500, "the game ends");
        }
        let over = drain(&mut rx0)
            .into_iter()
            .rfind(|m| m["type"] == "game_over")
            .expect("game_over reached seat 0");
        assert!(over["outcome"]["result"].is_string());
        assert!(r.wire_game().unwrap().outcome.is_some());
        // Acting after the end is refused.
        let state = r.messages_for(0).remove(0);
        assert!(state["legal"].as_array().unwrap().is_empty());
        assert_eq!(
            r.act(0, 1, json!({"kind": "solo_cut", "wire": "number:1"}))
                .unwrap_err()
                .code,
            ErrorCode::NotRunning
        );
    }

    #[test]
    fn wire_coop_only_the_active_seat_acts_and_moves_are_checked() {
        let mut req = request("wire-coop", 3, vec![]);
        req.config = Some(json!({"seed": 3}));
        let mut r = room_of(req);
        let mut rxs = Vec::new();
        for id in 1..=3 {
            let (c, rx) = conn(id);
            r.join(None, None, c).unwrap();
            rxs.push(rx);
        }
        r.start(0, 1).unwrap();
        let active = r.wire_game().unwrap().active;
        let other = (active + 1) % 3;
        let mv = pick(&r.messages_for(active).remove(0));
        assert_eq!(
            r.act(other, other as u64 + 1, mv.clone()).unwrap_err().code,
            ErrorCode::NotYourTurn
        );
        // An unknown wire, and a guess while the setup marks are going on.
        let unknown = json!({"kind": "solo_cut", "wire": "number:99"});
        assert_eq!(
            r.act(active, active as u64 + 1, unknown).unwrap_err().code,
            ErrorCode::BadRequest
        );
        let early = json!({"kind": "guess", "target": {"stand": 0, "slot": 0},
            "own": {"stand": 0, "slot": 0}});
        assert_eq!(
            r.act(active, active as u64 + 1, early).unwrap_err().code,
            ErrorCode::IllegalMove
        );
        r.act(active, active as u64 + 1, mv).unwrap();
        assert_ne!(r.wire_game().unwrap().active, active);
    }
}
