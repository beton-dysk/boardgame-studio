//! Rules of Wire Co-op: a cooperative wire-cutting deduction game for 2-5
//! players (the ranges come from the mission data).
//!
//! Every player holds a row of face-down wires, sorted ascending by the sort
//! position of the wire type, so a wire's place in the row leaks information.
//! On a turn the active player does one **main action**:
//!
//! - **guess**: points at one uncut wire of another player and names a wire
//!   type the actor holds uncut. If right, both wires are cut. If wrong, the
//!   shared failure counter advances and the pointed-at wire gets a public
//!   info token showing its true type (revealing a wire that ends the game
//!   loses at once),
//! - **solo cut**: cuts every remaining uncut copy of a type, when the actor
//!   holds all of them,
//! - **double guess** (equipment): a guess that names two types.
//!
//! Before the main action the active player may take any number of **free
//! actions**, which do not end the turn: announce one of their own wires
//! (mission rule `communication`) and use equipment (`peek`, `reveal_parity`,
//! `compare`, `swap_wires`; `absorb_failure` works by itself).
//!
//! The team wins when every wire that must be cut is cut and loses when the
//! failure counter reaches the mission limit, a game-ending wire is revealed,
//! the mission's turn limit runs out, or nobody can act any more.

use crate::data::{
    resolve_sequence, resolve_wires, DataError, Effect, Equipment, Mission, MissionSet, Registry,
    Toggles, WireType, DEFAULT_MISSION,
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
/// wires of the other players (except the ones the player peeked at).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlotView {
    pub state: SlotState,
    pub wire: Option<WireId>,
}

/// A place in the rows: a seat and the index into its sorted row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlotRef {
    pub player: PlayerId,
    pub slot: usize,
}

/// A secret look at a face-down wire (`peek`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Peek {
    pub viewer: PlayerId,
    pub target: SlotRef,
}

/// Mission rules after resolution: wire keys became wire ids.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rules {
    /// A wrong guess leaves the wire face down.
    pub hidden_tokens: bool,
    /// Ordered groups of wire ids; a type can only be named once every wire
    /// of the groups before it is cut.
    pub sequence: Vec<Vec<WireId>>,
    /// Actions after which an unwon game is lost.
    pub turn_limit: Option<u32>,
    /// Players may announce one wire each.
    pub communication: bool,
}

/// Why the team lost.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LossCause {
    FailureLimit,
    Hazard,
    TurnLimit,
    Stalemate,
}

impl LossCause {
    pub fn as_str(self) -> &'static str {
        match self {
            LossCause::FailureLimit => "failure_limit",
            LossCause::Hazard => "hazard",
            LossCause::TurnLimit => "turn_limit",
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

/// One player's move. The first three are main actions (they end the turn),
/// the others are free actions. `card` indexes the equipment of the game.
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
    /// Equipment `double_guess`: like a guess, but a hit if the wire is `wire`
    /// or `other` (both held by the actor).
    DoubleGuess {
        card: usize,
        target: PlayerId,
        slot: usize,
        wire: WireId,
        other: WireId,
    },
    /// Mission rule `communication`: publicly announce the type of the
    /// actor's own face-down wire at `slot`.
    Announce { slot: usize },
    /// Equipment `reveal_parity`.
    RevealParity {
        card: usize,
        target: PlayerId,
        slot: usize,
    },
    /// Equipment `compare`: is wire `a` below wire `b`?
    Compare { card: usize, a: SlotRef, b: SlotRef },
    /// Equipment `swap_wires`: the two seats swap the two face-down wires.
    SwapWires { card: usize, a: SlotRef, b: SlotRef },
    /// Equipment `peek`: the actor secretly sees a face-down wire.
    Peek {
        card: usize,
        target: PlayerId,
        slot: usize,
    },
}

impl Action {
    /// Free actions do not end the turn.
    pub fn is_free(&self) -> bool {
        matches!(
            self,
            Action::Announce { .. }
                | Action::RevealParity { .. }
                | Action::Compare { .. }
                | Action::SwapWires { .. }
                | Action::Peek { .. }
        )
    }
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
    /// A double guess. `wires` are the two named types (set on a hit and when
    /// `public_claims` is on); `cut` is the type that was cut on a hit.
    DoubleGuess {
        actor: PlayerId,
        target: PlayerId,
        slot: usize,
        wires: Option<[WireId; 2]>,
        hit: bool,
        cut: Option<WireId>,
    },
    /// The actor announced the type of their own wire at `slot`.
    Announce {
        actor: PlayerId,
        slot: usize,
        wire: WireId,
    },
    /// `reveal_parity`: the number of the wire modulo `modulus` (`None` for a
    /// wire without a number).
    Parity {
        actor: PlayerId,
        card: usize,
        target: PlayerId,
        slot: usize,
        modulus: u32,
        residue: Option<u32>,
    },
    /// `compare`: whether wire `a` sorts below (or, with `or_equal`, below or
    /// equal to) wire `b`.
    Compare {
        actor: PlayerId,
        card: usize,
        a: SlotRef,
        b: SlotRef,
        or_equal: bool,
        holds: bool,
    },
    /// `peek`: the value stays secret, only the look is public.
    Peek {
        actor: PlayerId,
        card: usize,
        target: PlayerId,
        slot: usize,
    },
    /// `swap_wires`: slots as they were before the rows were sorted again.
    Swap {
        actor: PlayerId,
        card: usize,
        a: SlotRef,
        b: SlotRef,
    },
    /// `absorb_failure` cancelled a failure.
    Absorb { card: usize },
}

/// Game setup choice: the wire registry, the mission to play and the
/// equipment cards of the team.
#[derive(Clone, Debug)]
pub struct Config {
    pub registry: Registry,
    pub mission: Mission,
    pub equipment: Vec<Equipment>,
}

impl Config {
    /// Config for `mission` with the built-in registry and no equipment.
    pub fn new(mission: Mission) -> Config {
        Config {
            registry: Registry::builtin(),
            mission,
            equipment: Vec::new(),
        }
    }

    /// The same config with these equipment cards.
    pub fn with_equipment(mut self, equipment: Vec<Equipment>) -> Config {
        self.equipment = equipment;
        self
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
    /// Switches of the mission (`solo_cut` already includes `no_solo_cut`).
    pub toggles: Toggles,
    pub rules: Rules,
    /// Equipment cards of the team; a card id indexes it.
    pub equipment: Arc<Vec<Equipment>>,
    /// Uses left per card.
    pub uses_left: Vec<u32>,
    /// Which seats announced a wire already.
    pub announced: Vec<bool>,
    /// Secret looks (`peek`), each known to its viewer only.
    pub peeks: Vec<Peek>,
    /// One sorted row per seat.
    pub rows: Vec<Vec<Slot>>,
    pub failures: u32,
    pub active: PlayerId,
    /// Main actions taken so far.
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
    pub rules: Rules,
    pub equipment: Arc<Vec<Equipment>>,
    pub uses_left: Vec<u32>,
    pub announced: Vec<bool>,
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
    toggles: Toggles,
    rules: Rules,
    equipment: Arc<Vec<Equipment>>,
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
        let def = &config.mission.rules;
        let rules = Rules {
            hidden_tokens: def.hidden_tokens,
            sequence: resolve_sequence(&table, &config.mission)?,
            turn_limit: def.turn_limit,
            communication: def.communication,
        };
        let mut toggles = config.mission.toggles;
        toggles.solo_cut &= !def.no_solo_cut;
        Ok(Setup {
            wires: Arc::new(table),
            failure_limit: config.mission.failure_limit_for(num_players),
            toggles,
            rules,
            equipment: Arc::new(config.equipment.clone()),
        })
    }

    fn from_rows(config: &Config, setup: Setup, rows: Vec<Vec<WireId>>, active: PlayerId) -> Self {
        let players = rows.len();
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
            toggles: setup.toggles,
            rules: setup.rules,
            uses_left: setup.equipment.iter().map(|c| c.uses).collect(),
            equipment: setup.equipment,
            announced: vec![false; players],
            peeks: Vec::new(),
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
    /// acts first. Nothing starts face up. Used for tests and puzzles.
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

    /// Whether `viewer` has peeked at that wire.
    pub fn peeked(&self, viewer: PlayerId, player: PlayerId, slot: usize) -> bool {
        self.peeks
            .iter()
            .any(|k| k.viewer == viewer && k.target.player == player && k.target.slot == slot)
    }

    /// Bit set of the wire types that may be named now: nameable ones whose
    /// place in the mission's `sequence` has come.
    fn nameable_mask(&self) -> u128 {
        let mut mask: u128 = 0;
        for (w, t) in self.wires.iter().enumerate() {
            if t.nameable {
                mask |= 1 << w;
            }
        }
        let mut open = true;
        for group in &self.rules.sequence {
            if !open {
                for &w in group {
                    mask &= !(1u128 << w);
                }
            } else if group.iter().any(|&w| self.remaining(w) > 0) {
                open = false;
            }
        }
        mask
    }

    /// Wire types `player` can solo-cut now.
    fn solo_cuts(&self, player: PlayerId, mask: u128) -> Vec<WireId> {
        if !self.toggles.solo_cut {
            return Vec::new();
        }
        (0..self.wires.len())
            .filter(|&w| {
                let held = self.held(player, w);
                mask & (1 << w) != 0 && held > 0 && held == self.remaining(w)
            })
            .collect()
    }

    /// Wire types `player` holds uncut and may name now.
    fn nameable_held(&self, player: PlayerId, mask: u128) -> Vec<WireId> {
        let mut types: Vec<WireId> = self.rows[player]
            .iter()
            .filter(|s| s.state != SlotState::Cut && mask & (1 << s.wire) != 0)
            .map(|s| s.wire)
            .collect();
        types.dedup(); // rows are sorted
        types
    }

    fn can_act(&self, player: PlayerId) -> bool {
        let mask = self.nameable_mask();
        if self.nameable_held(player, mask).is_empty() {
            return false;
        }
        let someone_else = (0..self.rows.len())
            .any(|q| q != player && self.rows[q].iter().any(|s| s.state != SlotState::Cut));
        someone_else || !self.solo_cuts(player, mask).is_empty()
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

    /// Whether `r` is a face-down wire that nobody has marked.
    fn is_hidden(&self, r: SlotRef) -> bool {
        self.rows
            .get(r.player)
            .and_then(|row| row.get(r.slot))
            .is_some_and(|s| s.state == SlotState::Hidden)
    }

    /// Every face-down (hidden) wire.
    fn hidden_refs(&self) -> Vec<SlotRef> {
        let mut refs = Vec::new();
        for (player, row) in self.rows.iter().enumerate() {
            for (slot, s) in row.iter().enumerate() {
                if s.state == SlotState::Hidden {
                    refs.push(SlotRef { player, slot });
                }
            }
        }
        refs
    }

    /// The effect of `card` if it can be used now.
    fn card_effect(&self, card: usize) -> Result<Effect, WireError> {
        let Some(eq) = self.equipment.get(card) else {
            return Err(WireError::Illegal(format!("no equipment card {card}")));
        };
        if self.uses_left[card] == 0 {
            return Err(WireError::Illegal(format!("`{}` has no uses left", eq.id)));
        }
        Ok(eq.effect)
    }

    /// Checks the target of a guess: another seat's uncut wire.
    fn check_target(
        &self,
        player: PlayerId,
        target: PlayerId,
        slot: usize,
    ) -> Result<(), WireError> {
        if target >= self.rows.len() || target == player {
            return Err(WireError::Illegal("target must be another seat".into()));
        }
        if slot >= self.rows[target].len() || self.rows[target][slot].state == SlotState::Cut {
            return Err(WireError::Illegal(
                "target wire is not an uncut wire".into(),
            ));
        }
        Ok(())
    }

    /// Checks the target of an information card: another seat's face-down
    /// wire that the actor does not know yet.
    fn check_unknown(
        &self,
        player: PlayerId,
        target: PlayerId,
        slot: usize,
    ) -> Result<(), WireError> {
        let r = SlotRef {
            player: target,
            slot,
        };
        if target == player || !self.is_hidden(r) || self.peeked(player, target, slot) {
            return Err(WireError::Illegal(
                "target must be an unknown face-down wire of another seat".into(),
            ));
        }
        Ok(())
    }

    fn check(&self, player: PlayerId, action: &Action) -> Result<(), WireError> {
        let bad = |m: &str| Err(WireError::Illegal(m.to_string()));
        let mask = self.nameable_mask();
        let named = |w: WireId| w < self.wires.len() && mask & (1 << w) != 0;
        match *action {
            Action::Guess { target, slot, wire } => {
                self.check_target(player, target, slot)?;
                if !named(wire) {
                    return bad("that wire cannot be named now");
                }
                if self.held(player, wire) == 0 {
                    return bad("the actor does not hold that wire");
                }
            }
            Action::SoloCut { wire } => {
                if !self.toggles.solo_cut {
                    return bad("solo cuts are off in this mission");
                }
                if !named(wire) {
                    return bad("that wire cannot be named now");
                }
                let held = self.held(player, wire);
                if held == 0 || held != self.remaining(wire) {
                    return bad("the actor does not hold all remaining copies");
                }
            }
            Action::DoubleGuess {
                card,
                target,
                slot,
                wire,
                other,
            } => {
                if !matches!(self.card_effect(card)?, Effect::DoubleGuess {}) {
                    return bad("that card is not a double guess");
                }
                self.check_target(player, target, slot)?;
                if wire == other {
                    return bad("a double guess names two different wires");
                }
                if !named(wire) || !named(other) {
                    return bad("that wire cannot be named now");
                }
                if self.held(player, wire) == 0 || self.held(player, other) == 0 {
                    return bad("the actor does not hold that wire");
                }
            }
            Action::Announce { slot } => {
                if !self.rules.communication {
                    return bad("announcements are off in this mission");
                }
                if self.announced[player] {
                    return bad("the actor announced a wire already");
                }
                if !self.is_hidden(SlotRef { player, slot }) {
                    return bad("only a face-down wire can be announced");
                }
            }
            Action::RevealParity { card, target, slot } => {
                if !matches!(self.card_effect(card)?, Effect::RevealParity { .. }) {
                    return bad("that card does not reveal parity");
                }
                self.check_unknown(player, target, slot)?;
            }
            Action::Peek { card, target, slot } => {
                if !matches!(self.card_effect(card)?, Effect::Peek {}) {
                    return bad("that card is not a peek");
                }
                self.check_unknown(player, target, slot)?;
            }
            Action::Compare { card, a, b } => {
                if !matches!(self.card_effect(card)?, Effect::Compare { .. }) {
                    return bad("that card does not compare");
                }
                if a == b || !self.is_hidden(a) || !self.is_hidden(b) {
                    return bad("compare needs two different face-down wires");
                }
                if a.player == player && b.player == player {
                    return bad("compare needs a wire of another seat");
                }
            }
            Action::SwapWires { card, a, b } => {
                if !matches!(self.card_effect(card)?, Effect::SwapWires {}) {
                    return bad("that card does not swap wires");
                }
                if a.player == b.player || !self.is_hidden(a) || !self.is_hidden(b) {
                    return bad("swap needs face-down wires of two different seats");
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

    /// Uses an `absorb_failure` card if one has a use left.
    fn absorb(&mut self) -> bool {
        let card = (0..self.equipment.len()).find(|&c| {
            self.uses_left[c] > 0 && matches!(self.equipment[c].effect, Effect::AbsorbFailure {})
        });
        let Some(card) = card else { return false };
        self.uses_left[card] -= 1;
        self.log.push(Event::Absorb { card });
        true
    }

    /// A wrong guess at `slot` of `target`, whose wire is really `actual`.
    fn miss(&mut self, target: PlayerId, slot: usize, actual: WireId) {
        let hazard = self.wires[actual].ends_game_on_cut;
        if hazard || !self.absorb() {
            self.failures += 1;
        }
        let s = &mut self.rows[target][slot];
        if !self.rules.hidden_tokens && s.state == SlotState::Hidden {
            s.state = SlotState::Marked;
        }
        if hazard {
            self.outcome = Some(Outcome::Lost {
                cause: LossCause::Hazard,
            });
        } else if self.failures >= self.failure_limit {
            self.outcome = Some(Outcome::Lost {
                cause: LossCause::FailureLimit,
            });
        }
    }

    /// Cuts the wire of `target`'s `slot` and the actor's copy of `wire`.
    fn cut_pair(&mut self, player: PlayerId, target: PlayerId, slot: usize, wire: WireId) {
        let own = self.own_copy(player, wire);
        self.rows[target][slot].state = SlotState::Cut;
        self.rows[player][own].state = SlotState::Cut;
    }

    /// Applies a free action (already checked).
    fn apply_free(&mut self, player: PlayerId, action: Action) {
        match action {
            Action::Announce { slot } => {
                let wire = self.rows[player][slot].wire;
                self.rows[player][slot].state = SlotState::Marked;
                self.announced[player] = true;
                self.log.push(Event::Announce {
                    actor: player,
                    slot,
                    wire,
                });
            }
            Action::RevealParity { card, target, slot } => {
                self.uses_left[card] -= 1;
                let Effect::RevealParity { modulus } = self.equipment[card].effect else {
                    unreachable!("checked: a parity card")
                };
                let residue = self.wires[self.rows[target][slot].wire]
                    .value
                    .map(|v| v % modulus);
                self.log.push(Event::Parity {
                    actor: player,
                    card,
                    target,
                    slot,
                    modulus,
                    residue,
                });
            }
            Action::Compare { card, a, b } => {
                self.uses_left[card] -= 1;
                let Effect::Compare { or_equal } = self.equipment[card].effect else {
                    unreachable!("checked: a compare card")
                };
                let (wa, wb) = (
                    self.rows[a.player][a.slot].wire,
                    self.rows[b.player][b.slot].wire,
                );
                self.log.push(Event::Compare {
                    actor: player,
                    card,
                    a,
                    b,
                    or_equal,
                    holds: if or_equal { wa <= wb } else { wa < wb },
                });
            }
            Action::Peek { card, target, slot } => {
                self.uses_left[card] -= 1;
                self.peeks.push(Peek {
                    viewer: player,
                    target: SlotRef {
                        player: target,
                        slot,
                    },
                });
                self.log.push(Event::Peek {
                    actor: player,
                    card,
                    target,
                    slot,
                });
            }
            Action::SwapWires { card, a, b } => {
                self.uses_left[card] -= 1;
                let (wa, wb) = (
                    self.rows[a.player][a.slot].wire,
                    self.rows[b.player][b.slot].wire,
                );
                self.rows[a.player][a.slot].wire = wb;
                self.rows[b.player][b.slot].wire = wa;
                // Stable: equal wires keep their order.
                self.rows[a.player].sort_by_key(|s| s.wire);
                self.rows[b.player].sort_by_key(|s| s.wire);
                self.peeks
                    .retain(|k| k.target.player != a.player && k.target.player != b.player);
                self.log.push(Event::Swap {
                    actor: player,
                    card,
                    a,
                    b,
                });
            }
            Action::Guess { .. } | Action::SoloCut { .. } | Action::DoubleGuess { .. } => {
                unreachable!("not a free action")
            }
        }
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
        let mut game = Self::from_rows(config, setup, rows, first);
        let face_up = config.mission.setup.face_up_start as usize;
        if face_up > 0 {
            for row in game.rows.iter_mut() {
                let mut order: Vec<usize> = (0..row.len()).collect();
                rng.shuffle(&mut order);
                for &i in order.iter().take(face_up) {
                    row[i].state = SlotState::Marked;
                }
            }
        }
        Ok(game)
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
        let mask = self.nameable_mask();
        let mut actions: Vec<Action> = self
            .solo_cuts(player, mask)
            .into_iter()
            .map(|wire| Action::SoloCut { wire })
            .collect();
        let held = self.nameable_held(player, mask);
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
        // Double guesses.
        for (card, eq) in self.equipment.iter().enumerate() {
            if self.uses_left[card] == 0 || !matches!(eq.effect, Effect::DoubleGuess {}) {
                continue;
            }
            for target in (0..self.rows.len()).filter(|&q| q != player) {
                for (slot, s) in self.rows[target].iter().enumerate() {
                    if s.state == SlotState::Cut {
                        continue;
                    }
                    for (i, &wire) in held.iter().enumerate() {
                        for &other in &held[i + 1..] {
                            actions.push(Action::DoubleGuess {
                                card,
                                target,
                                slot,
                                wire,
                                other,
                            });
                        }
                    }
                }
            }
        }
        // Free actions.
        if self.rules.communication && !self.announced[player] {
            for (slot, s) in self.rows[player].iter().enumerate() {
                if s.state == SlotState::Hidden {
                    actions.push(Action::Announce { slot });
                }
            }
        }
        let hidden = self.hidden_refs();
        let unknown: Vec<SlotRef> = hidden
            .iter()
            .copied()
            .filter(|r| r.player != player && !self.peeked(player, r.player, r.slot))
            .collect();
        for (card, eq) in self.equipment.iter().enumerate() {
            if self.uses_left[card] == 0 {
                continue;
            }
            match eq.effect {
                Effect::RevealParity { .. } => {
                    for r in &unknown {
                        actions.push(Action::RevealParity {
                            card,
                            target: r.player,
                            slot: r.slot,
                        });
                    }
                }
                Effect::Peek {} => {
                    for r in &unknown {
                        actions.push(Action::Peek {
                            card,
                            target: r.player,
                            slot: r.slot,
                        });
                    }
                }
                Effect::Compare { .. } => {
                    for (i, &a) in hidden.iter().enumerate() {
                        for &b in &hidden[i + 1..] {
                            if a.player != player || b.player != player {
                                actions.push(Action::Compare { card, a, b });
                            }
                        }
                    }
                }
                Effect::SwapWires {} => {
                    for (i, &a) in hidden.iter().enumerate() {
                        for &b in &hidden[i + 1..] {
                            if a.player != b.player {
                                actions.push(Action::SwapWires { card, a, b });
                            }
                        }
                    }
                }
                Effect::DoubleGuess {} | Effect::AbsorbFailure {} => {}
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
        let action = *action;
        if action.is_free() {
            self.apply_free(player, action);
            // The turn goes on, unless the action left the actor stuck.
            self.settle_active(player);
            return Ok(());
        }
        match action {
            Action::Guess { target, slot, wire } => {
                let actual = self.rows[target][slot].wire;
                if actual == wire {
                    self.cut_pair(player, target, slot, wire);
                    self.log.push(Event::Guess {
                        actor: player,
                        target,
                        slot,
                        wire: Some(wire),
                        hit: true,
                    });
                } else {
                    self.log.push(Event::Guess {
                        actor: player,
                        target,
                        slot,
                        wire: self.toggles.public_claims.then_some(wire),
                        hit: false,
                    });
                    self.miss(target, slot, actual);
                }
            }
            Action::DoubleGuess {
                card,
                target,
                slot,
                wire,
                other,
            } => {
                self.uses_left[card] -= 1;
                let actual = self.rows[target][slot].wire;
                if actual == wire || actual == other {
                    self.cut_pair(player, target, slot, actual);
                    self.log.push(Event::DoubleGuess {
                        actor: player,
                        target,
                        slot,
                        wires: Some([wire, other]),
                        hit: true,
                        cut: Some(actual),
                    });
                } else {
                    self.log.push(Event::DoubleGuess {
                        actor: player,
                        target,
                        slot,
                        wires: self.toggles.public_claims.then_some([wire, other]),
                        hit: false,
                        cut: None,
                    });
                    self.miss(target, slot, actual);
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
            _ => unreachable!("free actions are handled above"),
        }
        self.turn += 1;
        let n = self.rows.len();
        self.settle_active((player + 1) % n);
        if self.outcome.is_none()
            && self
                .rules
                .turn_limit
                .is_some_and(|limit| self.turn >= limit)
        {
            self.outcome = Some(Outcome::Lost {
                cause: LossCause::TurnLimit,
            });
        }
        Ok(())
    }

    fn view(&self, player: PlayerId) -> View {
        let rows = self
            .rows
            .iter()
            .enumerate()
            .map(|(p, row)| {
                row.iter()
                    .enumerate()
                    .map(|(i, s)| SlotView {
                        state: s.state,
                        wire: (p == player
                            || s.state != SlotState::Hidden
                            || self.peeked(player, p, i))
                        .then_some(s.wire),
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
            rules: self.rules.clone(),
            equipment: Arc::clone(&self.equipment),
            uses_left: self.uses_left.clone(),
            announced: self.announced.clone(),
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
        let mut peeks = Vec::new();
        let mut rows: Vec<Vec<Slot>> = Vec::new();
        for (p, row) in view.rows.iter().enumerate() {
            let mut out = Vec::new();
            for (i, s) in row.iter().enumerate() {
                let wire = match s.wire {
                    Some(w) => {
                        // A face-down wire of another seat that is known: a peek.
                        if p != view.player && s.state == SlotState::Hidden {
                            peeks.push(Peek {
                                viewer: view.player,
                                target: SlotRef { player: p, slot: i },
                            });
                        }
                        w
                    }
                    None => {
                        debug_assert_ne!(p, view.player);
                        next.next().expect("one fill per face-down wire")
                    }
                };
                out.push(Slot {
                    wire,
                    state: s.state,
                });
            }
            rows.push(out);
        }
        WireCoop {
            mission: view.mission.clone(),
            wires: Arc::clone(&view.wires),
            failure_limit: view.failure_limit,
            toggles: view.toggles,
            rules: view.rules.clone(),
            equipment: Arc::clone(&view.equipment),
            uses_left: view.uses_left.clone(),
            announced: view.announced.clone(),
            peeks,
            rows,
            failures: view.failures,
            active: view.active.unwrap_or(view.player),
            turn: view.turn,
            outcome: view.outcome,
            log: view.log.clone(),
        }
    }
}
