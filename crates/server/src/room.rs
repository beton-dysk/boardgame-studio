//! One room: seats, the authoritative game state and the bots.
//!
//! The room never sends shared state that contains hidden information: every
//! connected seat gets its own [`StateMsg`] built from the engine view of
//! that seat only ([`Game::view`]).

use crate::protocol::{
    CreateRoom, ErrorCode, LegalMove, Move, RoomInfo, RoomStatus, SeatInfo, SeatKind, ServerMsg,
    Sides, StateMsg, RULESET_CIV_DRAFT,
};
use civ_draft::game::{MAX_PLAYERS, MIN_PLAYERS};
use civ_draft::{Action, CivDraft, Config, HeuristicAgent};
use engine::{Agent, Game, PlayerId};
use rand::Rng as _;
use std::time::Instant;
use tokio::sync::mpsc::UnboundedSender;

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
        // A closed channel means the socket is going away; the session
        // cleans up the seat.
        let _ = self.tx.send(msg.to_json());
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

#[derive(Debug)]
pub struct Room {
    pub code: String,
    sides: Sides,
    seats: Vec<Seat>,
    host: Option<PlayerId>,
    status: RoomStatus,
    game: Option<CivDraft>,
    /// Choices of the current step, by seat.
    pending: Vec<Option<Action>>,
    bots: Vec<Option<HeuristicAgent>>,
    seed: u64,
    step: u64,
    last_active: Instant,
}

/// Validates a create-room request.
pub fn validate(req: &CreateRoom) -> Result<(), RoomError> {
    let bad = |m: String| Err(RoomError::new(ErrorCode::BadRequest, m));
    if req.ruleset != RULESET_CIV_DRAFT {
        return bad(format!("unknown ruleset {:?}", req.ruleset));
    }
    if !(MIN_PLAYERS..=MAX_PLAYERS).contains(&req.seats) {
        return bad(format!("seats must be {MIN_PLAYERS} to {MAX_PLAYERS}"));
    }
    let mut bots = req.bots.clone();
    bots.sort_unstable();
    bots.dedup();
    if bots.len() != req.bots.len() || bots.iter().any(|&b| b >= req.seats) {
        return bad("bots must be distinct seat indices".into());
    }
    if bots.len() == req.seats {
        return bad("at least one seat must be human".into());
    }
    Ok(())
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

impl Room {
    /// New room in the lobby; `req` must be [`validate`]d.
    pub fn new(code: String, req: &CreateRoom, seed: u64) -> Self {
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
            sides: req.sides,
            seats,
            host: None,
            status: RoomStatus::Lobby,
            game: None,
            pending: vec![None; req.seats],
            bots: Vec::new(),
            seed,
            step: 0,
            last_active: Instant::now(),
        }
    }

    pub fn last_active(&self) -> Instant {
        self.last_active
    }

    pub fn status(&self) -> RoomStatus {
        self.status
    }

    /// The authoritative game state (tests and tools).
    pub fn game(&self) -> Option<&CivDraft> {
        self.game.as_ref()
    }

    fn touch(&mut self) {
        self.last_active = Instant::now();
    }

    pub fn info(&self) -> RoomInfo {
        RoomInfo {
            room: self.code.clone(),
            ruleset: RULESET_CIV_DRAFT.to_string(),
            sides: self.sides,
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
        for s in &mut self.seats {
            if s.kind == SeatKind::Human && s.token.is_none() {
                s.kind = SeatKind::Bot;
            }
        }
        let config = Config {
            sides: self.sides.into(),
        };
        let game = CivDraft::new_game(&config, self.seats.len(), self.seed)
            .map_err(|e| RoomError::new(ErrorCode::BadRequest, e.to_string()))?;
        self.bots = self
            .seats
            .iter()
            .enumerate()
            .map(|(i, s)| {
                (s.kind == SeatKind::Bot)
                    .then(|| HeuristicAgent::new(self.seed.wrapping_add(1 + i as u64)))
            })
            .collect();
        self.game = Some(game);
        self.status = RoomStatus::Playing;
        self.run_bots();
        self.broadcast_room();
        self.broadcast_state();
        Ok(())
    }

    /// Records the move of `seat` for the current step (it may be changed
    /// until the step resolves), then resolves the step once every acting
    /// seat has chosen.
    pub fn act(&mut self, seat: PlayerId, conn_id: u64, mv: Move) -> Result<(), RoomError> {
        self.check_conn(seat, conn_id)?;
        self.touch();
        let Some(game) = self
            .game
            .as_ref()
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
        let action = Action::from(mv);
        if !game.legal_actions(seat).contains(&action) {
            return Err(RoomError::new(ErrorCode::IllegalMove, "illegal move"));
        }
        self.pending[seat] = Some(action);
        self.run_bots();
        self.broadcast_state();
        Ok(())
    }

    /// Lets the bots choose and resolves every step in which all acting
    /// seats have chosen.
    fn run_bots(&mut self) {
        let Some(game) = self.game.as_mut() else {
            return;
        };
        loop {
            let acting = game.to_act();
            if acting.is_empty() {
                self.status = RoomStatus::Over;
                return;
            }
            for &p in &acting {
                if self.pending[p].is_none() {
                    if let Some(bot) = self.bots[p].as_mut() {
                        let legal = game.legal_actions(p);
                        self.pending[p] = Some(bot.choose(&game.view(p), &legal));
                    }
                }
            }
            if acting.iter().any(|&p| self.pending[p].is_none()) {
                return;
            }
            let joint: Vec<(PlayerId, Action)> = acting
                .iter()
                .map(|&p| (p, self.pending[p].take().expect("chosen")))
                .collect();
            game.apply(&joint)
                .expect("every pending action was checked as legal");
            self.step += 1;
        }
    }

    /// The state message for one seat, built from that seat's view only.
    pub fn state_for(&self, seat: PlayerId) -> Option<StateMsg> {
        let game = self.game.as_ref()?;
        let acting = game.to_act();
        Some(StateMsg {
            step: self.step,
            view: game.view(seat),
            legal: game
                .legal_actions(seat)
                .into_iter()
                .map(|a| LegalMove::new(game, seat, a))
                .collect(),
            waiting: acting
                .into_iter()
                .filter(|&p| self.pending[p].is_none())
                .collect(),
            chosen: self.pending[seat].map(Move::from),
        })
    }

    fn game_over_msg(&self) -> Option<ServerMsg> {
        let game = self.game.as_ref().filter(|g| g.is_over())?;
        let scores = game.score_breakdown();
        let best = scores.iter().map(|s| s.total).max().unwrap_or(0);
        let winners = (0..scores.len())
            .filter(|&p| scores[p].total == best)
            .collect();
        Some(ServerMsg::GameOver { scores, winners })
    }

    fn send_state(&self, seat: PlayerId) {
        let Some(conn) = &self.seats[seat].conn else {
            return;
        };
        if let Some(state) = self.state_for(seat) {
            conn.send(&ServerMsg::State(state));
        }
        if let Some(over) = self.game_over_msg() {
            conn.send(&over);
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
    use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver};

    fn room(seats: usize, bots: Vec<usize>) -> Room {
        let req = CreateRoom {
            ruleset: RULESET_CIV_DRAFT.into(),
            seats,
            bots,
            sides: Sides::Random,
        };
        validate(&req).unwrap();
        Room::new("TEST1".into(), &req, 7)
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
        let req = |seats, bots: Vec<usize>, ruleset: &str| CreateRoom {
            ruleset: ruleset.into(),
            seats,
            bots,
            sides: Sides::A,
        };
        assert!(validate(&req(3, vec![1, 2], "civ-draft")).is_ok());
        assert!(validate(&req(2, vec![], "civ-draft")).is_err());
        assert!(validate(&req(8, vec![], "civ-draft")).is_err());
        assert!(validate(&req(3, vec![0, 1, 2], "civ-draft")).is_err());
        assert!(validate(&req(3, vec![1, 1], "civ-draft")).is_err());
        assert!(validate(&req(3, vec![3], "civ-draft")).is_err());
        assert!(validate(&req(3, vec![], "chess")).is_err());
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
        let legal = r.state_for(0).unwrap().legal;
        assert_eq!(
            r.act(0, 1, legal[0].mv).unwrap_err().code,
            ErrorCode::Replaced
        );
        r.act(0, 4, legal[0].mv).unwrap();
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
        let state = r.state_for(0).unwrap();
        // Bots have already chosen: only the human is waited for.
        assert_eq!(state.waiting, vec![0]);
        let bogus = Move::Discard { card: 9999 };
        assert_eq!(r.act(0, 1, bogus).unwrap_err().code, ErrorCode::IllegalMove);
    }
}
