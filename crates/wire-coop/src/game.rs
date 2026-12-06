//! Rules of Wire Co-op: a cooperative wire-cutting deduction game for 2-5
//! players (the ranges come from the mission data).
//!
//! Every player holds a row of face-down wires, sorted ascending by the sort
//! position of the wire type, so a wire's place in the row leaks information.
//! On a turn the active player does one of:
//!
//! - **guess**: points at one uncut wire of another player and names a wire
//!   type the actor holds uncut. If right, both wires are cut. If wrong, the
//!   shared failure counter advances and the pointed-at wire gets a public
//!   info token showing its true type (revealing a wire that ends the game
//!   loses at once),
//! - **solo cut**: cuts every remaining uncut copy of a type, when the actor
//!   holds all of them.
//!
//! The team wins when every wire that must be cut is cut and loses when the
//! failure counter reaches the mission limit, a game-ending wire is revealed,
//! or nobody can act any more.

use crate::data::{
    resolve_wires, DataError, Mission, MissionSet, Registry, Toggles, WireType, DEFAULT_MISSION,
};
use crate::knowledge::Knowledge;
use engine::{Game, PlayerId, Rng};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::sync::Arc;

/// Index into the table of wire types of the mission (sorted by position).
pub type WireId = usize;

/// State of one wire in a row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SlotState {
    /// Face down, only the owner knows it.
    Hidden,
    /// Face down but marked with a public info token: everybody knows it.
    Marked,
    /// Cut and revealed.
    Cut,
}

/// One wire of a row (full state).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Slot {
    pub wire: WireId,
    pub state: SlotState,
}

/// One wire of a row as a player sees it. `wire` is absent for the face-down
/// wires of the other players.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlotView {
    pub state: SlotState,
    pub wire: Option<WireId>,
}

/// Why the team lost.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LossCause {
    FailureLimit,
    Hazard,
    Stalemate,
}

impl LossCause {
    pub fn as_str(self) -> &'static str {
        match self {
            LossCause::FailureLimit => "failure_limit",
            LossCause::Hazard => "hazard",
            LossCause::Stalemate => "stalemate",
        }
    }
}

/// Result of a finished game.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum Outcome {
    Won,
    Lost { cause: LossCause },
}

/// One player's move.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Action {
    /// Point at `slot` of `target`'s row and name wire type `wire`, which the
    /// actor holds uncut.
    Guess {
        target: PlayerId,
        slot: usize,
        wire: WireId,
    },
    /// Cut all remaining uncut copies of `wire`, all held by the actor.
    SoloCut { wire: WireId },
}

/// Public history of the game.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    /// A guess. `wire` is the named type: always set on a hit, set on a miss
    /// only when `public_claims` is on.
    Guess {
        actor: PlayerId,
        target: PlayerId,
        slot: usize,
        wire: Option<WireId>,
        hit: bool,
    },
    SoloCut {
        actor: PlayerId,
        wire: WireId,
        count: u32,
    },
}

/// Game setup choice: the wire registry and the mission to play.
#[derive(Clone, Debug)]
pub struct Config {
    pub registry: Registry,
    pub mission: Mission,
}

impl Config {
    /// Config for `mission` with the built-in registry.
    pub fn new(mission: Mission) -> Config {
        Config {
            registry: Registry::builtin(),
            mission,
        }
    }

    /// Looks up a built-in mission by id.
    pub fn builtin_mission(id: &str) -> Option<Config> {
        MissionSet::builtin().get(id).cloned().map(Config::new)
    }
}

impl Default for Config {
    fn default() -> Self {
        Config::builtin_mission(DEFAULT_MISSION).expect("default mission exists")
    }
}

/// Setup or illegal-action error.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WireError {
    Data(DataError),
    BadPlayerCount {
        players: usize,
        min: usize,
        max: usize,
    },
    TooFewWires {
        wires: usize,
        players: usize,
    },
    BadDeal(String),
    GameOver,
    NotYourTurn,
    Illegal(String),
}

impl fmt::Display for WireError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WireError::Data(e) => write!(f, "{e}"),
            WireError::BadPlayerCount { players, min, max } => {
                write!(f, "{players} players, the mission needs {min}-{max}")
            }
            WireError::TooFewWires { wires, players } => {
                write!(f, "{wires} wires cannot be dealt to {players} players")
            }
            WireError::BadDeal(m) => write!(f, "bad deal: {m}"),
            WireError::GameOver => write!(f, "the game is over"),
            WireError::NotYourTurn => write!(f, "that player does not act now"),
            WireError::Illegal(m) => write!(f, "illegal action: {m}"),
        }
    }
}

impl std::error::Error for WireError {}

impl From<DataError> for WireError {
    fn from(e: DataError) -> Self {
        WireError::Data(e)
    }
}

/// Complete game state.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WireCoop {
    pub mission: String,
    /// Table of wire types in play, sorted by position; a wire id indexes it.
    pub wires: Arc<Vec<WireType>>,
    pub failure_limit: u32,
    pub toggles: Toggles,
    /// One sorted row per seat.
    pub rows: Vec<Vec<Slot>>,
    pub failures: u32,
    pub active: PlayerId,
    /// Actions taken so far.
    pub turn: u32,
    pub outcome: Option<Outcome>,
    pub log: Vec<Event>,
}

/// What one player may know: own row, public reveals and tokens, the failure
/// counter and the public log.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct View {
    pub player: PlayerId,
    pub mission: String,
    pub wires: Arc<Vec<WireType>>,
    pub failure_limit: u32,
    pub failures: u32,
    pub toggles: Toggles,
    /// The player to act; absent when the game is over.
    pub active: Option<PlayerId>,
    pub turn: u32,
    pub outcome: Option<Outcome>,
    pub rows: Vec<Vec<SlotView>>,
    pub log: Vec<Event>,
}

struct Setup {
    wires: Arc<Vec<WireType>>,
    failure_limit: u32,
}

impl WireCoop {
    fn setup(config: &Config, num_players: usize) -> Result<Setup, WireError> {
        let range = config.mission.players;
        if num_players < range.min || num_players > range.max {
            return Err(WireError::BadPlayerCount {
                players: num_players,
                min: range.min,
                max: range.max,
            });
        }
        let table = resolve_wires(&config.registry, &config.mission)?;
        let wires: usize = table.iter().map(|t| t.copies as usize).sum();
        if wires < num_players {
            return Err(WireError::TooFewWires {
                wires,
                players: num_players,
            });
        }
        Ok(Setup {
            wires: Arc::new(table),
            failure_limit: config.mission.failure_limit_for(num_players),
        })
    }

    fn from_rows(config: &Config, setup: Setup, rows: Vec<Vec<WireId>>, active: PlayerId) -> Self {
        let rows = rows
            .into_iter()
            .map(|mut row| {
                row.sort_unstable();
                row.into_iter()
                    .map(|wire| Slot {
                        wire,
                        state: SlotState::Hidden,
                    })
                    .collect()
            })
            .collect();
        let mut game = WireCoop {
            mission: config.mission.id.clone(),
            wires: setup.wires,
            failure_limit: setup.failure_limit,
            toggles: config.mission.toggles,
            rows,
            failures: 0,
            active,
            turn: 0,
            outcome: None,
            log: Vec::new(),
        };
        game.settle_active(active);
        game
    }

    /// Starts a game with a chosen deal instead of a random one: `deal[p]`
    /// lists the wire keys (`number:3`, `hazard:3.5`) of seat `p`; seat 0
    /// acts first. Used for tests and puzzles.
    pub fn new_with_deal(config: &Config, deal: &[Vec<&str>]) -> Result<Self, WireError> {
        let setup = Self::setup(config, deal.len())?;
        let mut left: Vec<u32> = setup.wires.iter().map(|t| t.copies).collect();
        let mut rows = Vec::new();
        for keys in deal {
            let mut row = Vec::new();
            for key in keys {
                let Some(id) = setup.wires.iter().position(|t| t.key == *key) else {
                    return Err(WireError::BadDeal(format!("unknown wire `{key}`")));
                };
                if left[id] == 0 {
                    return Err(WireError::BadDeal(format!("too many `{key}`")));
                }
                left[id] -= 1;
                row.push(id);
            }
            rows.push(row);
        }
        if let Some(id) = left.iter().position(|&n| n > 0) {
            return Err(WireError::BadDeal(format!(
                "`{}` is missing from the deal",
                setup.wires[id].key
            )));
        }
        Ok(Self::from_rows(config, setup, rows, 0))
    }

    /// Uncut wires (hidden or marked) of `player` that have type `wire`.
    pub fn held(&self, player: PlayerId, wire: WireId) -> u32 {
        self.rows[player]
            .iter()
            .filter(|s| s.wire == wire && s.state != SlotState::Cut)
            .count() as u32
    }

    /// Uncut copies of `wire` over all rows.
    pub fn remaining(&self, wire: WireId) -> u32 {
        (0..self.rows.len()).map(|p| self.held(p, wire)).sum()
    }

    /// Wire types `player` can solo-cut now.
    fn solo_cuts(&self, player: PlayerId) -> Vec<WireId> {
        if !self.toggles.solo_cut {
            return Vec::new();
        }
        (0..self.wires.len())
            .filter(|&w| {
                let held = self.held(player, w);
                self.wires[w].nameable && held > 0 && held == self.remaining(w)
            })
            .collect()
    }

    /// Wire types `player` holds uncut and may name.
    fn nameable_held(&self, player: PlayerId) -> Vec<WireId> {
        let mut types: Vec<WireId> = self.rows[player]
            .iter()
            .filter(|s| s.state != SlotState::Cut && self.wires[s.wire].nameable)
            .map(|s| s.wire)
            .collect();
        types.dedup(); // rows are sorted
        types
    }

    fn can_act(&self, player: PlayerId) -> bool {
        let held = self.nameable_held(player);
        if held.is_empty() {
            return false;
        }
        let someone_else = (0..self.rows.len())
            .any(|q| q != player && self.rows[q].iter().any(|s| s.state != SlotState::Cut));
        someone_else || !self.solo_cuts(player).is_empty()
    }

    fn all_required_cut(&self) -> bool {
        self.rows
            .iter()
            .flatten()
            .all(|s| s.state == SlotState::Cut || !self.wires[s.wire].must_cut())
    }

    /// Picks the first seat from `from` on that can act, or ends the game.
    fn settle_active(&mut self, from: PlayerId) {
        if self.outcome.is_some() {
            return;
        }
        if self.all_required_cut() {
            self.outcome = Some(Outcome::Won);
            return;
        }
        let n = self.rows.len();
        for step in 0..n {
            let p = (from + step) % n;
            if self.can_act(p) {
                self.active = p;
                return;
            }
        }
        self.outcome = Some(Outcome::Lost {
            cause: LossCause::Stalemate,
        });
    }

    fn check(&self, player: PlayerId, action: &Action) -> Result<(), WireError> {
        let bad = |m: &str| Err(WireError::Illegal(m.to_string()));
        match *action {
            Action::Guess { target, slot, wire } => {
                if target >= self.rows.len() || target == player {
                    return bad("target must be another seat");
                }
                if slot >= self.rows[target].len()
                    || self.rows[target][slot].state == SlotState::Cut
                {
                    return bad("target wire is not an uncut wire");
                }
                if wire >= self.wires.len() || !self.wires[wire].nameable {
                    return bad("that wire cannot be named");
                }
                if self.held(player, wire) == 0 {
                    return bad("the actor does not hold that wire");
                }
            }
            Action::SoloCut { wire } => {
                if !self.toggles.solo_cut {
                    return bad("solo cuts are off in this mission");
                }
                if wire >= self.wires.len() || !self.wires[wire].nameable {
                    return bad("that wire cannot be named");
                }
                let held = self.held(player, wire);
                if held == 0 || held != self.remaining(wire) {
                    return bad("the actor does not hold all remaining copies");
                }
            }
        }
        Ok(())
    }

    /// Index of the copy of `wire` the actor cuts: a face-down one if any
    /// (it reveals new information), else a marked one.
    fn own_copy(&self, player: PlayerId, wire: WireId) -> usize {
        let row = &self.rows[player];
        row.iter()
            .position(|s| s.wire == wire && s.state == SlotState::Hidden)
            .or_else(|| {
                row.iter()
                    .position(|s| s.wire == wire && s.state == SlotState::Marked)
            })
            .expect("checked: the actor holds the wire")
    }
}

impl Game for WireCoop {
    type Config = Config;
    type Action = Action;
    type View = View;
    type Error = WireError;

    fn new_game(config: &Config, num_players: usize, seed: u64) -> Result<Self, WireError> {
        let setup = Self::setup(config, num_players)?;
        let mut deck: Vec<WireId> = Vec::new();
        for (id, t) in setup.wires.iter().enumerate() {
            deck.extend(std::iter::repeat_n(id, t.copies as usize));
        }
        let mut rng = Rng::seed_from_u64(seed);
        rng.shuffle(&mut deck);
        let mut rows = vec![Vec::new(); num_players];
        for (i, wire) in deck.into_iter().enumerate() {
            rows[i % num_players].push(wire);
        }
        let first = rng.below(num_players);
        Ok(Self::from_rows(config, setup, rows, first))
    }

    fn num_players(&self) -> usize {
        self.rows.len()
    }

    fn to_act(&self) -> Vec<PlayerId> {
        if self.outcome.is_some() {
            Vec::new()
        } else {
            vec![self.active]
        }
    }

    fn legal_actions(&self, player: PlayerId) -> Vec<Action> {
        if self.outcome.is_some() || player != self.active {
            return Vec::new();
        }
        let mut actions: Vec<Action> = self
            .solo_cuts(player)
            .into_iter()
            .map(|wire| Action::SoloCut { wire })
            .collect();
        let held = self.nameable_held(player);
        for target in (0..self.rows.len()).filter(|&q| q != player) {
            for (slot, s) in self.rows[target].iter().enumerate() {
                if s.state == SlotState::Cut {
                    continue;
                }
                for &wire in &held {
                    actions.push(Action::Guess { target, slot, wire });
                }
            }
        }
        actions
    }

    fn apply(&mut self, joint: &[(PlayerId, Action)]) -> Result<(), WireError> {
        if self.outcome.is_some() {
            return Err(WireError::GameOver);
        }
        let [(player, action)] = joint else {
            return Err(WireError::NotYourTurn);
        };
        let player = *player;
        if player != self.active {
            return Err(WireError::NotYourTurn);
        }
        self.check(player, action)?;
        match *action {
            Action::Guess { target, slot, wire } => {
                let actual = self.rows[target][slot].wire;
                if actual == wire {
                    let own = self.own_copy(player, wire);
                    self.rows[target][slot].state = SlotState::Cut;
                    self.rows[player][own].state = SlotState::Cut;
                    self.log.push(Event::Guess {
                        actor: player,
                        target,
                        slot,
                        wire: Some(wire),
                        hit: true,
                    });
                } else {
                    self.failures += 1;
                    let s = &mut self.rows[target][slot];
                    if s.state == SlotState::Hidden {
                        s.state = SlotState::Marked;
                    }
                    self.log.push(Event::Guess {
                        actor: player,
                        target,
                        slot,
                        wire: self.toggles.public_claims.then_some(wire),
                        hit: false,
                    });
                    if self.wires[actual].ends_game_on_cut {
                        self.outcome = Some(Outcome::Lost {
                            cause: LossCause::Hazard,
                        });
                    } else if self.failures >= self.failure_limit {
                        self.outcome = Some(Outcome::Lost {
                            cause: LossCause::FailureLimit,
                        });
                    }
                }
            }
            Action::SoloCut { wire } => {
                let mut count = 0;
                for s in self.rows[player].iter_mut() {
                    if s.wire == wire && s.state != SlotState::Cut {
                        s.state = SlotState::Cut;
                        count += 1;
                    }
                }
                self.log.push(Event::SoloCut {
                    actor: player,
                    wire,
                    count,
                });
            }
        }
        self.turn += 1;
        let n = self.rows.len();
        self.settle_active((player + 1) % n);
        Ok(())
    }

    fn view(&self, player: PlayerId) -> View {
        let rows = self
            .rows
            .iter()
            .enumerate()
            .map(|(p, row)| {
                row.iter()
                    .map(|s| SlotView {
                        state: s.state,
                        wire: (p == player || s.state != SlotState::Hidden).then_some(s.wire),
                    })
                    .collect()
            })
            .collect();
        View {
            player,
            mission: self.mission.clone(),
            wires: Arc::clone(&self.wires),
            failure_limit: self.failure_limit,
            failures: self.failures,
            toggles: self.toggles,
            active: self.outcome.is_none().then_some(self.active),
            turn: self.turn,
            outcome: self.outcome,
            rows,
            log: self.log.clone(),
        }
    }

    fn scores(&self) -> Vec<i32> {
        let score = i32::from(self.outcome == Some(Outcome::Won));
        vec![score; self.rows.len()]
    }

    fn determinize(view: &View, rng: &mut Rng) -> Self {
        let knowledge = Knowledge::new(view);
        let fill = knowledge.sample_or_best_effort(rng);
        let mut next = fill.into_iter();
        let rows = view
            .rows
            .iter()
            .enumerate()
            .map(|(p, row)| {
                row.iter()
                    .map(|s| Slot {
                        wire: match s.wire {
                            Some(w) => w,
                            None => {
                                debug_assert_ne!(p, view.player);
                                next.next().expect("one fill per face-down wire")
                            }
                        },
                        state: s.state,
                    })
                    .collect()
            })
            .collect();
        WireCoop {
            mission: view.mission.clone(),
            wires: Arc::clone(&view.wires),
            failure_limit: view.failure_limit,
            toggles: view.toggles,
            rows,
            failures: view.failures,
            active: view.active.unwrap_or(view.player),
            turn: view.turn,
            outcome: view.outcome,
            log: view.log.clone(),
        }
    }
}
