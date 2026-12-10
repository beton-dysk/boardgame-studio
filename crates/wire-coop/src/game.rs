//! Rules of Wire Co-op: a cooperative wire-cutting deduction game for 2-5
//! players (the ranges come from the mission data).
//!
//! # Stands
//!
//! The wires sit on **stands**: face-down rows, each sorted ascending by the
//! sort position of the wire type, so a wire's place in a stand leaks
//! information. There are always four stands (five with five players), dealt
//! round the table in seat order starting with the captain (seat 0):
//!
//! | players | stands per seat                                  |
//! |---------|--------------------------------------------------|
//! | 2       | seat 0: stands 0 and 2, seat 1: stands 1 and 3   |
//! | 3       | seat 0: stands 0 and 3, seats 1 and 2: one each  |
//! | 4       | one stand each                                   |
//! | 5       | one stand each (five stands)                     |
//!
//! Every pointing targets a single stand (`SlotRef::stand`, not a seat), and
//! nobody may point at their own stands. A player takes ONE main action per
//! turn and may use any wire on any of their stands.
//!
//! # Setup marks and the token pool
//!
//! Before the first turn each player in seat order, starting with the
//! captain, marks one of their own wires with a public info token that shows
//! its value (one mark per player, whatever the number of stands). Special
//! wires (no value) cannot be marked. A mission may switch the marks off
//! (`rules.setup_marks`).
//!
//! There are two tokens per value for the **whole game**, and every token
//! placement draws from that one pool: setup marks, the token a failed guess
//! puts on the pointed-at wire, announcements and the wires that start face
//! up. A token on a cut wire stays on the table, it is not returned. When
//! the pool of a value is empty no token is placed: a setup mark of that
//! value is illegal, and a failed guess at a wire of that value leaves it
//! face down. That absence is public (the pool is in every view), so the
//! table learns that the wire's value is one whose pool is empty. Wires
//! without a value take no token from the pool.
//!
//! # Mark slots
//!
//! Every wire position of a stand has a **mark slot** in front of it. A token
//! ([`Mark`]) put on a wire sits in that slot for the rest of the game: it
//! stays after the wire is cut, and the owner sees it too. The shown value is
//! stored apart from the wire (`Mark::value`); it equals the wire's type unless
//! the mission rule `mark_value` is `adjacent`, which lets a *setup* mark show
//! the value one below or above ([`Action::MarkAs`]). Such a token is not
//! `exact`, so the others learn only that the wire is within one of the shown
//! value, and their view hides the wire. The mark travels with its wire when
//! `swap_wires` sorts a stand again. A wire with a token is not a target of
//! the information cards (it is not face down any more).
//!
//! # Equipment unlocks and the progress track
//!
//! A shared equipment card may have an `unlock` condition (for example two cut
//! wires of value 1). A locked card is neither legal to use nor does it work
//! passively. The view lists lock state and progress per card
//! ([`EquipmentStatus`]), the cut count of every value and the special wires
//! with their sort positions ([`Track`]), and which helper cards are used
//! ([`HelperCard`]).
//!
//! # Turns
//!
//! On a turn the active player does one **main action**:
//!
//! - **guess**: points at one uncut wire on a stand of another player and at
//!   one of their *own* uncut wires (stand and index), which names its type.
//!   If the pointed-at wire has that type, both wires are cut. If not, the
//!   shared failure counter advances and the pointed-at wire gets a public
//!   info token showing its true type (revealing a wire that ends the game
//!   loses at once). Naming the own wire up front means a hit cuts exactly
//!   that wire and nobody can read anything into the timing of the choice,
//! - **solo cut**: cuts every remaining uncut copy of a type, when the actor
//!   holds all of them,
//! - **double guess** (equipment): a guess that names two own wires of
//!   different types; the own wire whose type matched is cut,
//! - **double detector** (helper card, once per player): points at two uncut
//!   wires on one stand of another player and at one own wire; a hit if
//!   either target has the own wire's type.
//!
//! Before the main action the active player may take any number of **free
//! actions**, which do not end the turn: announce one of their own wires
//! (mission rule `communication`) and use equipment (`peek`, `reveal_parity`,
//! `compare`, `swap_wires`; `absorb_failure` works by itself).
//!
//! The team wins when every wire that must be cut is cut and loses when the
//! failure counter reaches the mission limit, a game-ending wire is revealed,
//! the mission's turn limit runs out, or nobody can act any more.
//!
//! # Goals
//!
//! A mission may set a [`Goal`] (`rules.goal`) that replaces the win
//! condition: hunting the game-ending wires (with the extra main action
//! [`Action::Declare`]), a streak of consecutive values, emptying the stands
//! of one seat (`vip`, `core`), avoiding mined values, or collecting pairs.
//! Everything about the goal is public.
//!
//! # Turn rules and events
//!
//! A mission may also change how turns work (`rules.value_die`, `bet`, `fuse`,
//! `bomb_in_hand`) and draw random abilities (`rules.events`). All are off by
//! default; see [`modules`] and the README.

use crate::data::{
    add_hazards, resolve_sequence, resolve_wires, Ability, DataError, Effect, Equipment, EventsDef,
    GoalDef, Helper, HelperEffect, HelperSet, MarkValue, Mission, MissionSet, Registry, Toggles,
    Unlock, WireType, DEFAULT_MISSION,
};
use crate::knowledge::{Knowledge, SlotKnowledge};
use engine::{Game, PlayerId, Rng};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::sync::Arc;

pub mod modules;
pub use modules::{DieRoll, ModuleState, Trigger};

/// Index into the table of wire types of the mission (sorted by position).
pub type WireId = usize;

/// Index of a stand.
pub type StandId = usize;

/// Info tokens per value for the whole game (one pool for every placement).
pub const TOKENS_PER_VALUE: u32 = 2;

/// Number of stands for `players` seats: always four, five with five players.
pub fn stand_count(players: usize) -> usize {
    players.max(4)
}

/// The seat that holds each stand: the stands are dealt round the table
/// starting with the captain (seat 0).
pub fn stand_owners(players: usize) -> Vec<PlayerId> {
    (0..stand_count(players)).map(|s| s % players).collect()
}

/// State of one wire on a stand.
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

/// The info token in the mark slot of a wire. It stays after the wire is cut.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mark {
    /// The type the token shows. Stored apart from the wire: it differs from
    /// the wire's type only for a setup mark under `mark_value: adjacent`.
    pub value: WireId,
    /// The token is known to show the wire's true type. False for every setup
    /// mark under `mark_value: adjacent`, even when it happens to be true.
    pub exact: bool,
}

/// One wire of a stand (full state).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Slot {
    pub wire: WireId,
    pub state: SlotState,
    /// The token in the mark slot in front of this wire, if any.
    #[serde(default)]
    pub mark: Option<Mark>,
    /// `value_die`: public `not X` marks, bit `X` per value the wire is known
    /// not to have. It moves with the wire.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub not_values: u64,
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

/// One wire of a stand as a player sees it. `wire` is absent for the
/// face-down wires of the other players (except the ones the player peeked
/// at) and for wires whose token may not show the true type. `mark` is
/// public: every seat sees every token, on cut wires and on its own wires too,
/// and so are the `not X` marks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlotView {
    pub state: SlotState,
    pub wire: Option<WireId>,
    pub mark: Option<Mark>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub not_values: u64,
}

/// A place on the stands: a stand and the index into its sorted row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct SlotRef {
    pub stand: StandId,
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
    /// Every player marks one own wire before the first turn.
    pub setup_marks: bool,
    /// Every player holds a helper card.
    pub helpers: bool,
    /// What a setup mark may show.
    pub mark_value: MarkValue,
    /// The goal of the game, if the mission has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goal: Option<Goal>,
    /// A 2d6 roll picks the value of every turn.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub value_die: bool,
    /// Guesses may be doubled.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub bet: bool,
    /// A round without a cut costs a life.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fuse: bool,
    /// The holder of the bomb token may not guess.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub bomb_in_hand: bool,
    /// The abilities that closed values and misses draw.
    #[serde(default, skip_serializing_if = "EventsDef::is_empty")]
    pub events: EventsDef,
}

impl Rules {
    /// Whether any turn rule or event list is on.
    pub fn has_modules(&self) -> bool {
        self.value_die || self.bet || self.fuse || self.bomb_in_hand || !self.events.is_empty()
    }

    /// Whether the game draws random numbers after the deal.
    pub fn uses_chance(&self) -> bool {
        self.value_die || !self.events.is_empty()
    }
}

/// The goal of a game after setup: [`GoalDef`] with the random choices made.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Goal {
    /// Cut `target` game-ending wires by declaring them.
    RedHunt { target: u32, forgiving: bool },
    /// Cut `length` consecutive values in ascending order.
    Streak { length: u32, forgiving: bool },
    /// Empty the stands of `seat`.
    Vip { seat: PlayerId },
    /// Empty the stands of `seat`, its last wire not before all other stands.
    Core { seat: PlayerId },
    /// Wires of these values are mined; cut all other wires.
    Minefields { values: Vec<u32> },
    /// Cut at least two wires of `values` different values.
    Collector { values: u32 },
}

/// The running streak of the `streak` goal.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StreakState {
    /// The value the streak ends on; the next one is `value + 1`.
    pub value: u32,
    /// Values in the streak so far.
    pub length: u32,
}

/// Why the team lost.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LossCause {
    FailureLimit,
    Hazard,
    TurnLimit,
    Stalemate,
    /// A wrong declaration (goal `red_hunt`).
    WrongDeclaration,
    /// The goal cannot be reached any more.
    GoalImpossible,
}

impl LossCause {
    pub fn as_str(self) -> &'static str {
        match self {
            LossCause::FailureLimit => "failure_limit",
            LossCause::Hazard => "hazard",
            LossCause::TurnLimit => "turn_limit",
            LossCause::Stalemate => "stalemate",
            LossCause::WrongDeclaration => "wrong_declaration",
            LossCause::GoalImpossible => "goal_impossible",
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

/// One player's move. `Mark` belongs to the setup, `Guess` to `DoubleDetector`,
/// `Declare`, `BetGuess` and `Pass` are main actions (they end the turn), the
/// others are free actions. `card` indexes
/// the equipment of the game. `own` always names one of the actor's own uncut
/// wires.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Action {
    /// Setup: put a public info token on the actor's own wire `own`; it shows
    /// the wire's type.
    Mark { own: SlotRef },
    /// Setup under `mark_value: adjacent`: put a token on `own` that shows
    /// another type `shown` (a value one below or above the wire's).
    MarkAs { own: SlotRef, shown: WireId },
    /// Point at `target` and name the type of the own wire `own`.
    Guess { target: SlotRef, own: SlotRef },
    /// Cut all remaining uncut copies of `wire`, all held by the actor.
    SoloCut { wire: WireId },
    /// Equipment `double_guess`: like a guess, but a hit if the wire has the
    /// type of `own` or of `other` (two own wires of different types).
    DoubleGuess {
        card: usize,
        target: SlotRef,
        own: SlotRef,
        other: SlotRef,
    },
    /// Helper `double_detector`: point at `a` and `b` (two uncut wires on one
    /// stand of another player) and name the type of the own wire `own`.
    /// `a` is the first pointed wire.
    DoubleDetector {
        a: SlotRef,
        b: SlotRef,
        own: SlotRef,
    },
    /// Mission rule `communication`: publicly announce the type of the
    /// actor's own face-down wire `own`.
    Announce { own: SlotRef },
    /// Equipment `reveal_parity`.
    RevealParity { card: usize, target: SlotRef },
    /// Equipment `compare`: is wire `a` below wire `b`?
    Compare { card: usize, a: SlotRef, b: SlotRef },
    /// Equipment `swap_wires`: the two seats swap the two face-down wires.
    SwapWires { card: usize, a: SlotRef, b: SlotRef },
    /// Equipment `peek`: the actor secretly sees a face-down wire.
    Peek { card: usize, target: SlotRef },
    /// Goal `red_hunt`, main action: declare that the wire `target` of
    /// another seat ends the game.
    Declare { target: SlotRef },
    /// Rule `bet`, main action: a guess with doubled stakes.
    BetGuess { target: SlotRef, own: SlotRef },
    /// Main action: refuse the die (`value_die`), or skip the turn as the
    /// holder of the bomb (`bomb_in_hand`).
    Pass,
    /// Ability `free_guess`: a guess whose miss costs nothing.
    FreeGuess { target: SlotRef, own: SlotRef },
    /// Ability `free_token`: put an info token on the own wire `own`.
    FreeToken { own: SlotRef },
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
                | Action::FreeGuess { .. }
                | Action::FreeToken { .. }
        )
    }
}

/// Public history of the game.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    /// A setup mark: the token shows `wire` (the shown value; under
    /// `mark_value: adjacent` it may differ from the type of the marked wire).
    Mark {
        actor: PlayerId,
        own: SlotRef,
        wire: WireId,
    },
    /// A guess. `own` is the pointed-at own wire. `wire` is the named type:
    /// always set on a hit, set on a miss only when `public_claims` is on.
    /// `no_token`: a miss that left the wire face down because the token pool
    /// of its value is empty (the table learns that).
    ///
    /// `own` is `None` in the view of any other seat after a miss: where the
    /// actor holds the named wire is hidden information (on a hit the wire is
    /// cut and public). The authoritative log always has it.
    Guess {
        actor: PlayerId,
        target: SlotRef,
        own: Option<SlotRef>,
        wire: Option<WireId>,
        hit: bool,
        no_token: bool,
    },
    SoloCut {
        actor: PlayerId,
        wire: WireId,
        count: u32,
    },
    /// A double guess. `wires` are the two named types (set on a hit and when
    /// `public_claims` is on); `cut` is the type that was cut on a hit.
    /// Other seats only see the `own` wire that was cut (none on a miss).
    DoubleGuess {
        actor: PlayerId,
        target: SlotRef,
        own: [Option<SlotRef>; 2],
        wires: Option<[WireId; 2]>,
        hit: bool,
        cut: Option<WireId>,
        no_token: bool,
    },
    /// The double detector of a helper. `wire` is the named type (always set
    /// on a hit, on a miss only when `public_claims` is on); `cut` is the
    /// target wire that was cut on a hit. `own` is `None` in the view of
    /// other seats after a miss, like [`Event::Guess`].
    DoubleDetector {
        actor: PlayerId,
        a: SlotRef,
        b: SlotRef,
        own: Option<SlotRef>,
        wire: Option<WireId>,
        hit: bool,
        cut: Option<SlotRef>,
        no_token: bool,
    },
    /// The actor announced the type of their own wire `own` (it gets a token
    /// when the pool of the value allows).
    Announce {
        actor: PlayerId,
        own: SlotRef,
        wire: WireId,
    },
    /// `reveal_parity`: the number of the wire modulo `modulus` (`None` for a
    /// wire without a number).
    Parity {
        actor: PlayerId,
        card: usize,
        target: SlotRef,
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
        target: SlotRef,
    },
    /// `swap_wires`: slots as they were before the stands were sorted again.
    Swap {
        actor: PlayerId,
        card: usize,
        a: SlotRef,
        b: SlotRef,
    },
    /// `absorb_failure` cancelled a failure.
    Absorb { card: usize },
    /// A declaration (goal `red_hunt`). `hit`: the wire ends the game and is
    /// cut. `no_token`: a forgiven wrong one left no token (empty pool).
    Declare {
        actor: PlayerId,
        target: SlotRef,
        hit: bool,
        no_token: bool,
    },
    /// Goal `minefields`: the pointed-at wire was mined. It is removed (cut),
    /// shows `wire`, and costs 2 failures.
    Mine {
        actor: PlayerId,
        target: SlotRef,
        wire: WireId,
    },
    /// `value_die`: the dice and the value they pick.
    Roll { dice: [u32; 2], value: u32 },
    /// The actor passed.
    Pass { actor: PlayerId },
    /// `value_die`: nobody took the value; a life is lost.
    NoTaker { value: u32 },
    /// The guess that follows is doubled.
    Bet { actor: PlayerId },
    /// The guess that follows is free.
    FreeGuess { actor: PlayerId },
    /// A token from the ability `free_token`.
    FreeToken {
        actor: PlayerId,
        own: SlotRef,
        wire: WireId,
    },
    /// `fuse`: a round without a cut cost a life.
    Fuse,
    /// An event drew `ability`. `target` is the wire a `peek` looked at.
    Ability {
        actor: PlayerId,
        trigger: Trigger,
        ability: Ability,
        target: Option<SlotRef>,
    },
    /// `swap_adjacent`: the two neighbouring wires changed places. The sorted
    /// order of the stand stays known to everybody.
    Crossed { a: SlotRef, b: SlotRef },
    /// `swap_stands`: the owners of the two stands swapped them.
    StandSwap { a: StandId, b: StandId },
}

impl Event {
    /// The event as `viewer` may see it. Where the actor holds an own wire
    /// that was named in a guess stays hidden unless the wire was cut: other
    /// seats (and their bots) never learn it from a miss.
    pub fn redacted_for(&self, viewer: PlayerId) -> Event {
        let mut e = *self;
        match &mut e {
            Event::Guess {
                actor, own, hit, ..
            } if *actor != viewer && !*hit => *own = None,
            Event::DoubleDetector {
                actor, own, hit, ..
            } if *actor != viewer && !*hit => *own = None,
            Event::DoubleGuess {
                actor,
                own,
                wires,
                hit,
                cut,
                ..
            } if *actor != viewer => {
                // On a hit only the wire of the cut type is public.
                let cut_at = match (*hit, *cut, *wires) {
                    (true, Some(c), Some(w)) => w.iter().position(|&x| x == c),
                    _ => None,
                };
                for (i, o) in own.iter_mut().enumerate() {
                    if Some(i) != cut_at {
                        *o = None;
                    }
                }
            }
            _ => {}
        }
        e
    }
}

/// Game setup choice: the wire registry, the mission to play, the equipment
/// cards of the team and the pool of helper cards.
#[derive(Clone, Debug)]
pub struct Config {
    pub registry: Registry,
    pub mission: Mission,
    pub equipment: Vec<Equipment>,
    /// Helper cards; player `p` gets one of them (a shuffled order). Unused
    /// when the mission switches helpers off.
    pub helpers: Vec<Helper>,
}

impl Config {
    /// Config for `mission` with the built-in registry and helpers and no
    /// equipment.
    pub fn new(mission: Mission) -> Config {
        Config {
            registry: Registry::builtin(),
            mission,
            equipment: Vec::new(),
            helpers: HelperSet::builtin().helpers,
        }
    }

    /// The same config with these equipment cards.
    pub fn with_equipment(mut self, equipment: Vec<Equipment>) -> Config {
        self.equipment = equipment;
        self
    }

    /// Looks up a built-in mission by id.
    pub fn builtin_mission(id: &str) -> Option<Config> {
        MissionSet::available().get(id).cloned().map(Config::new)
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
        stands: usize,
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
            WireError::TooFewWires { wires, stands } => {
                write!(f, "{wires} wires cannot be dealt to {stands} stands")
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
    /// Helper cards in play (empty when the mission has no helpers).
    pub helpers: Arc<Vec<Helper>>,
    /// The helper card of each seat (an index into `helpers`).
    pub helper_of: Vec<usize>,
    /// Which seats used their helper already.
    pub helper_used: Vec<bool>,
    /// Number of seats.
    pub players: usize,
    /// The seat that holds each stand.
    pub owners: Vec<PlayerId>,
    /// Which seats announced a wire already.
    pub announced: Vec<bool>,
    /// Secret looks (`peek`), each known to its viewer only.
    pub peeks: Vec<Peek>,
    /// One sorted row per stand.
    pub stands: Vec<Vec<Slot>>,
    /// Info tokens left in the pool per wire type (0 for wires without a
    /// value, which take no token from the pool).
    pub tokens_left: Vec<u32>,
    /// The setup marks are going on: `active` is the seat to mark.
    pub marking: bool,
    /// The seat that takes the first turn after the setup marks.
    pub start: PlayerId,
    pub failures: u32,
    pub active: PlayerId,
    /// Main actions taken so far.
    pub turn: u32,
    pub outcome: Option<Outcome>,
    pub log: Vec<Event>,
    /// The running streak (goal `streak` only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub streak: Option<StreakState>,
    /// Public state of the turn rules and events.
    #[serde(default, skip_serializing_if = "ModuleState::is_default")]
    pub modules: ModuleState,
    /// Randomness of the die and the events; never part of a view.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chance: Option<Rng>,
}

/// Lock state of one equipment card, from the cut wires on the table.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EquipmentStatus {
    /// The card may be used (it has no unlock condition, or the condition
    /// holds). Uses left are tracked apart.
    pub unlocked: bool,
    /// Progress towards the unlock condition (absent for a card without one).
    pub progress: Option<UnlockProgress>,
}

/// Progress of an unlock condition: `have` of `need` (`have` may exceed it).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnlockProgress {
    pub have: u32,
    pub need: u32,
}

/// Cut wires of one value on the progress track.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrackNumber {
    pub value: u32,
    /// Wires of this value in play (0 when the mission has none).
    pub total: u32,
    pub cut: u32,
}

/// A special wire type (no number) on the progress track, between the numbers.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TrackSpecial {
    /// Index into the wire table of the view.
    pub wire: WireId,
    pub key: String,
    pub kind: String,
    /// Sort position, e.g. 3.5 between the numbers 3 and 4.
    pub pos: f64,
    /// Copies in play.
    pub total: u32,
    pub cut: u32,
    /// Uncut copies that are face up with a public token.
    pub revealed: u32,
    pub ends_game_on_cut: bool,
}

/// The public progress track: the cut count of every value and the special
/// wires with their sort positions.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Track {
    /// Values `1..=max(TRACK_VALUES, highest value in play)`.
    pub numbers: Vec<TrackNumber>,
    /// Special wires in play, sorted by position.
    pub specials: Vec<TrackSpecial>,
}

/// Values on the progress track at least (1 to this).
pub const TRACK_VALUES: u32 = 12;

/// Which side of a two-sided helper card faces up.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CardSide {
    /// Unused: the ability is still there.
    Front,
    /// Used: the card is turned over.
    Back,
}

/// A helper card in play and whether it was used.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HelperCard {
    pub seat: PlayerId,
    /// Index into the helpers of the view.
    pub card: usize,
    pub used: bool,
    pub side: CardSide,
}

/// What one player may know: own stands, public reveals and tokens, the
/// failure counter and the public log.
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
    /// Lock state and unlock progress per equipment card.
    pub equipment_status: Vec<EquipmentStatus>,
    pub helpers: Arc<Vec<Helper>>,
    pub helper_of: Vec<usize>,
    pub helper_used: Vec<bool>,
    /// The helper cards in play, used or not (one per seat).
    pub helper_cards: Vec<HelperCard>,
    /// The public progress track.
    pub track: Track,
    pub players: usize,
    /// The seat that holds each stand.
    pub owners: Vec<PlayerId>,
    pub announced: Vec<bool>,
    /// Info tokens left in the pool per wire type.
    pub tokens_left: Vec<u32>,
    /// The setup marks are going on (`active` is the seat to mark).
    pub marking: bool,
    pub start: PlayerId,
    /// The player to act; absent when the game is over.
    pub active: Option<PlayerId>,
    pub turn: u32,
    pub outcome: Option<Outcome>,
    pub stands: Vec<Vec<SlotView>>,
    pub log: Vec<Event>,
    /// The running streak (goal `streak` only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub streak: Option<StreakState>,
    /// State of the turn rules and events.
    #[serde(default, skip_serializing_if = "ModuleState::is_default")]
    pub modules: ModuleState,
}

impl View {
    /// Whether `stand` belongs to the viewer.
    pub fn is_own(&self, stand: StandId) -> bool {
        self.owners[stand] == self.player
    }
}

struct Setup {
    players: usize,
    owners: Vec<PlayerId>,
    wires: Arc<Vec<WireType>>,
    failure_limit: u32,
    toggles: Toggles,
    rules: Rules,
    equipment: Arc<Vec<Equipment>>,
    helpers: Arc<Vec<Helper>>,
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
        let mut table = resolve_wires(&config.registry, &config.mission)?;
        let def = &config.mission.rules;
        if let Some(goal) = &def.goal {
            prepare_goal(config, goal, num_players, &mut table)?;
        }
        if def.value_die {
            let bad = |m: &str| {
                Err(WireError::Data(DataError(format!(
                    "mission `{}`: `value_die` {m}",
                    config.mission.id
                ))))
            };
            if def.fuse {
                return bad("cannot be combined with `fuse`");
            }
            if matches!(def.goal, Some(GoalDef::RedHunt { .. })) {
                return bad("cannot be combined with the goal `red_hunt`");
            }
            if table.iter().any(|t| t.value.is_some_and(|v| v >= 64)) {
                return bad("needs values below 64");
            }
        }
        let helpers = if def.helpers {
            config.helpers.clone()
        } else {
            Vec::new()
        };
        let rules = Rules {
            hidden_tokens: def.hidden_tokens,
            sequence: resolve_sequence(&table, &config.mission)?,
            turn_limit: def.turn_limit,
            communication: def.communication,
            setup_marks: def.setup_marks,
            helpers: !helpers.is_empty(),
            mark_value: def.mark_value,
            goal: None,
            value_die: def.value_die,
            bet: def.bet,
            fuse: def.fuse,
            bomb_in_hand: def.bomb_in_hand,
            events: def.events.clone(),
        };
        let mut toggles = config.mission.toggles;
        toggles.solo_cut &= !def.no_solo_cut;
        Ok(Setup {
            players: num_players,
            owners: stand_owners(num_players),
            wires: Arc::new(table),
            failure_limit: config.mission.failure_limit_for(num_players),
            toggles,
            rules,
            equipment: Arc::new(config.equipment.clone()),
            helpers: Arc::new(helpers),
        })
    }

    /// Builds the state from dealt stands (`stands[s]` lists the wires of
    /// stand `s`); `helper_of` gives the helper card of each seat. The game
    /// is not started yet: call [`WireCoop::begin`].
    fn from_stands(
        config: &Config,
        setup: Setup,
        stands: Vec<Vec<WireId>>,
        start: PlayerId,
        helper_of: Vec<usize>,
    ) -> Self {
        let players = setup.players;
        let stands = stands
            .into_iter()
            .map(|mut stand| {
                stand.sort_unstable();
                stand
                    .into_iter()
                    .map(|wire| Slot {
                        wire,
                        state: SlotState::Hidden,
                        mark: None,
                        not_values: 0,
                    })
                    .collect()
            })
            .collect();
        let tokens_left = setup
            .wires
            .iter()
            .map(|t| {
                if t.value.is_some() {
                    TOKENS_PER_VALUE
                } else {
                    0
                }
            })
            .collect();
        let helper_of = if setup.rules.helpers {
            helper_of
        } else {
            Vec::new()
        };
        let modules = ModuleState::new(&setup.rules);
        let chance = setup.rules.uses_chance().then(|| Rng::seed_from_u64(0));
        WireCoop {
            modules,
            chance,
            mission: config.mission.id.clone(),
            wires: setup.wires,
            failure_limit: setup.failure_limit,
            toggles: setup.toggles,
            rules: setup.rules,
            uses_left: setup.equipment.iter().map(|c| c.uses).collect(),
            equipment: setup.equipment,
            helpers: setup.helpers,
            helper_used: vec![false; helper_of.len()],
            helper_of,
            players,
            owners: setup.owners,
            announced: vec![false; players],
            peeks: Vec::new(),
            stands,
            tokens_left,
            marking: false,
            start,
            failures: 0,
            active: start,
            turn: 0,
            outcome: None,
            log: Vec::new(),
            streak: None,
        }
    }

    /// Makes the random choices of the mission's goal (without `rng`, as in a
    /// chosen deal, the first candidates are taken).
    fn init_goal(&mut self, def: Option<&GoalDef>, mut rng: Option<&mut Rng>) {
        let Some(def) = def else { return };
        let goal = match def {
            GoalDef::RedHunt { forgiving } => Goal::RedHunt {
                target: self.players as u32 + 1,
                forgiving: *forgiving,
            },
            GoalDef::Streak { length, forgiving } => Goal::Streak {
                length: *length,
                forgiving: *forgiving,
            },
            GoalDef::Vip { seat } => Goal::Vip {
                seat: seat.unwrap_or_else(|| self.pick_vip(false, rng.as_deref_mut())),
            },
            GoalDef::Core { seat } => Goal::Core {
                seat: seat.unwrap_or_else(|| self.pick_vip(true, rng.as_deref_mut())),
            },
            GoalDef::Minefields { count, values } => {
                let mut mined = values.clone();
                if mined.is_empty() {
                    mined = numbered_values(&self.wires);
                    if let Some(rng) = rng {
                        rng.shuffle(&mut mined);
                    }
                    mined.truncate(*count as usize);
                }
                mined.sort_unstable();
                mined.dedup();
                Goal::Minefields { values: mined }
            }
            GoalDef::Collector { values } => Goal::Collector { values: *values },
        };
        self.rules.goal = Some(goal);
    }

    /// A seat for `vip` and `core`: one with a wire to cut and, for `core`,
    /// with two equal wires (if any seat has them).
    fn pick_vip(&self, pair: bool, rng: Option<&mut Rng>) -> PlayerId {
        let mut seats: Vec<PlayerId> = (0..self.players).collect();
        if let Some(rng) = rng {
            rng.shuffle(&mut seats);
        }
        let has_wire = |p: PlayerId| {
            (0..self.wires.len()).any(|w| self.wires[w].must_cut() && self.held(p, w) > 0)
        };
        let has_pair = |p: PlayerId| (0..self.wires.len()).any(|w| self.held(p, w) >= 2);
        seats
            .iter()
            .copied()
            .find(|&p| has_wire(p) && (!pair || has_pair(p)))
            .or_else(|| seats.iter().copied().find(|&p| has_wire(p)))
            .unwrap_or(0)
    }

    /// Whether wires of type `wire` are mined (goal `minefields`).
    pub fn is_mined(&self, wire: WireId) -> bool {
        is_mined(&self.rules, &self.wires, wire)
    }

    /// Uncut wires (of any type) on the stands of the seats `keep` selects.
    fn uncut_where(&self, keep: impl Fn(PlayerId) -> bool) -> usize {
        self.stands
            .iter()
            .enumerate()
            .filter(|(s, _)| keep(self.owners[*s]))
            .flat_map(|(_, row)| row)
            .filter(|s| s.state != SlotState::Cut)
            .count()
    }

    /// Goal `core`: whether a cut of `of_vip` wires of the protected seat and
    /// `of_others` wires of the others is allowed: it must not empty the
    /// protected seat while another seat still holds a wire. Counts of uncut
    /// wires are public.
    fn core_allows(&self, of_vip: usize, of_others: usize) -> bool {
        let Some(Goal::Core { seat }) = self.rules.goal else {
            return true;
        };
        self.uncut_where(|p| p == seat) > of_vip || self.uncut_where(|p| p != seat) <= of_others
    }

    /// Whether `actor` may point at `stand` to cut a pair (goal `core`).
    fn pair_cut_allowed(&self, actor: PlayerId, stand: StandId) -> bool {
        match self.rules.goal {
            Some(Goal::Core { seat }) if actor == seat || self.owners[stand] == seat => {
                self.core_allows(1, 1)
            }
            _ => true,
        }
    }

    /// Whether `actor` may solo-cut `count` wires (goal `core`).
    fn solo_allowed(&self, actor: PlayerId, count: u32) -> bool {
        match self.rules.goal {
            Some(Goal::Core { seat }) if actor == seat => self.core_allows(count as usize, 0),
            _ => true,
        }
    }

    /// Whether some uncut wire has each of the values `from..from + count`.
    fn values_left(&self, from: u32, count: u32) -> bool {
        (from..from.saturating_add(count)).all(|v| {
            (0..self.wires.len()).any(|w| self.wires[w].value == Some(v) && self.remaining(w) > 0)
        })
    }

    /// Drops a streak that cannot be completed any more.
    fn refresh_streak(&mut self) {
        let (Some(Goal::Streak { length, .. }), Some(s)) = (&self.rules.goal, self.streak) else {
            return;
        };
        if s.length < *length && !self.values_left(s.value + 1, length - s.length) {
            self.streak = None;
        }
    }

    /// Streak bookkeeping of a cut of type `wire`.
    fn note_cut(&mut self, wire: WireId) {
        let Some(Goal::Streak { forgiving, .. }) = self.rules.goal else {
            return;
        };
        self.streak = match (self.streak, self.wires[wire].value) {
            (Some(s), Some(v)) if v == s.value + 1 => Some(StreakState {
                value: v,
                length: s.length + 1,
            }),
            (Some(s), _) if forgiving => Some(s),
            (_, Some(v)) => Some(StreakState {
                value: v,
                length: 1,
            }),
            (_, None) => None,
        };
    }

    /// Streak bookkeeping of a miss.
    fn note_miss(&mut self) {
        let Some(Goal::Streak { forgiving, .. }) = self.rules.goal else {
            return;
        };
        self.streak = match self.streak {
            Some(s) if forgiving && s.length > 1 => Some(StreakState {
                value: s.value - 1,
                length: s.length - 1,
            }),
            _ => None,
        };
    }

    /// Whether the team has won.
    fn goal_met(&self) -> bool {
        match &self.rules.goal {
            None => self.all_required_cut(),
            Some(Goal::RedHunt { target, .. }) => {
                let cut = self
                    .stands
                    .iter()
                    .flatten()
                    .filter(|s| s.state == SlotState::Cut && self.wires[s.wire].ends_game_on_cut)
                    .count();
                cut >= *target as usize
            }
            Some(Goal::Streak { length, .. }) => self.streak.is_some_and(|s| s.length >= *length),
            Some(Goal::Vip { seat } | Goal::Core { seat }) => self
                .stands_of(*seat)
                .into_iter()
                .flat_map(|s| &self.stands[s])
                .all(|s| s.state == SlotState::Cut || !self.wires[s.wire].must_cut()),
            Some(Goal::Minefields { .. }) => self.stands.iter().flatten().all(|s| {
                s.state == SlotState::Cut || !self.wires[s.wire].must_cut() || self.is_mined(s.wire)
            }),
            Some(Goal::Collector { values }) => {
                let paired = numbered_values(&self.wires)
                    .into_iter()
                    .filter(|&v| self.cut_count(v) >= 2)
                    .count();
                paired >= *values as usize
            }
        }
    }

    /// Whether the goal is out of reach (only a streak can be).
    fn goal_impossible(&self) -> bool {
        let Some(Goal::Streak { length, .. }) = self.rules.goal else {
            return false;
        };
        self.streak.is_none()
            && !numbered_values(&self.wires)
                .into_iter()
                .any(|v| self.values_left(v, length))
    }

    /// Starts the game: the setup marks first (when the mission has them and
    /// somebody can mark), else the first turn.
    fn begin(&mut self) {
        if self.rules.setup_marks {
            if let Some(p) = self.next_marker(0) {
                self.marking = true;
                self.active = p;
                return;
            }
        }
        self.marking = false;
        self.first_turn();
    }

    /// Starts a game with a chosen deal instead of a random one: `deal[s]`
    /// lists the wire keys (`number:3`, `hazard:3.5`) of stand `s` (there must
    /// be [`stand_count`] stands); seat 0 acts first, and seat `p` holds
    /// helper card `p` of the config. Nothing starts face up; a die and events
    /// draw from `chance` seeded with 0. Used for tests and puzzles.
    pub fn new_with_deal(
        config: &Config,
        players: usize,
        deal: &[Vec<&str>],
    ) -> Result<Self, WireError> {
        let setup = Self::setup(config, players)?;
        if deal.len() != setup.owners.len() {
            return Err(WireError::BadDeal(format!(
                "{players} players have {} stands, the deal has {}",
                setup.owners.len(),
                deal.len()
            )));
        }
        let mut left: Vec<u32> = setup.wires.iter().map(|t| t.copies).collect();
        let mut stands = Vec::new();
        for keys in deal {
            let mut stand = Vec::new();
            for key in keys {
                let Some(id) = setup.wires.iter().position(|t| t.key == *key) else {
                    return Err(WireError::BadDeal(format!("unknown wire `{key}`")));
                };
                if left[id] == 0 {
                    return Err(WireError::BadDeal(format!("too many `{key}`")));
                }
                left[id] -= 1;
                stand.push(id);
            }
            stands.push(stand);
        }
        if let Some(id) = left.iter().position(|&n| n > 0) {
            return Err(WireError::BadDeal(format!(
                "`{}` is missing from the deal",
                setup.wires[id].key
            )));
        }
        let cards = setup.helpers.len().max(1);
        let helper_of = (0..players).map(|p| p % cards).collect();
        let mut game = Self::from_stands(config, setup, stands, 0, helper_of);
        game.init_goal(config.mission.rules.goal.as_ref(), None);
        game.begin();
        Ok(game)
    }

    /// The seat that holds `stand`.
    pub fn owner(&self, stand: StandId) -> PlayerId {
        self.owners[stand]
    }

    /// The stands of `player`, in order.
    pub fn stands_of(&self, player: PlayerId) -> Vec<StandId> {
        stands_of(&self.owners, player)
    }

    /// Uncut wires (hidden or marked) of `player` that have type `wire`.
    pub fn held(&self, player: PlayerId, wire: WireId) -> u32 {
        self.stands_of(player)
            .into_iter()
            .map(|s| {
                self.stands[s]
                    .iter()
                    .filter(|x| x.wire == wire && x.state != SlotState::Cut)
                    .count() as u32
            })
            .sum()
    }

    /// Uncut copies of `wire` over all stands.
    pub fn remaining(&self, wire: WireId) -> u32 {
        self.stands
            .iter()
            .flatten()
            .filter(|s| s.wire == wire && s.state != SlotState::Cut)
            .count() as u32
    }

    /// Whether `viewer` has peeked at that wire.
    pub fn peeked(&self, viewer: PlayerId, at: SlotRef) -> bool {
        self.peeks
            .iter()
            .any(|k| k.viewer == viewer && k.target == at)
    }

    /// The slot at `r`, if it exists.
    fn slot_at(&self, r: SlotRef) -> Option<&Slot> {
        self.stands.get(r.stand).and_then(|s| s.get(r.slot))
    }

    /// The helper ability `player` can use now, if any.
    pub fn helper_ready(&self, player: PlayerId) -> Option<HelperEffect> {
        if self.helper_used.get(player).copied().unwrap_or(true) {
            return None;
        }
        Some(self.helpers[self.helper_of[player]].effect)
    }

    /// Bit set of the wire types that may be named now: nameable ones whose
    /// place in the mission's `sequence` has come.
    fn nameable_mask(&self) -> u128 {
        let mut mask: u128 = 0;
        for (w, t) in self.wires.iter().enumerate() {
            if t.nameable && !self.is_mined(w) {
                mask |= 1 << w;
            }
        }
        let mut open = true;
        for group in &self.rules.sequence {
            if !open {
                for &w in group {
                    mask &= !(1u128 << w);
                }
            } else if group
                .iter()
                .any(|&w| self.remaining(w) > 0 && !self.is_mined(w))
            {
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
                mask & (1 << w) != 0
                    && held > 0
                    && held == self.remaining(w)
                    && self.solo_allowed(player, held)
            })
            .collect()
    }

    /// The uncut own wires of `player` that may be named now.
    fn own_wires(&self, player: PlayerId, mask: u128) -> Vec<SlotRef> {
        let mut out = Vec::new();
        for stand in self.stands_of(player) {
            for (slot, s) in self.stands[stand].iter().enumerate() {
                if s.state != SlotState::Cut && mask & (1 << s.wire) != 0 {
                    out.push(SlotRef { stand, slot });
                }
            }
        }
        out
    }

    /// Whether `player` can take a turn. The holder of the bomb needs a solo
    /// cut, or somebody else to act so that a pass is possible.
    fn can_act(&self, player: PlayerId) -> bool {
        if self.modules.bomb != Some(player) {
            return self.can_cut(player);
        }
        self.uncut_where(|p| p == player) > 0
            && (!self.solo_cuts(player, self.nameable_mask()).is_empty()
                || self.others_can_cut(player))
    }

    fn others_can_cut(&self, player: PlayerId) -> bool {
        (0..self.players).any(|p| p != player && self.can_cut(p))
    }

    /// Whether `player` has a move that cuts or points, bomb aside.
    fn can_cut(&self, player: PlayerId) -> bool {
        let others_uncut = |allowed: &dyn Fn(StandId) -> bool| {
            self.stands.iter().enumerate().any(|(s, stand)| {
                self.owners[s] != player
                    && stand.iter().any(|x| x.state != SlotState::Cut)
                    && allowed(s)
            })
        };
        // A declaration needs no own wire.
        if matches!(self.rules.goal, Some(Goal::RedHunt { .. })) && others_uncut(&|_| true) {
            return true;
        }
        let mask = self.nameable_mask();
        if self.own_wires(player, mask).is_empty() {
            return false;
        }
        others_uncut(&|s| self.pair_cut_allowed(player, s))
            || !self.solo_cuts(player, mask).is_empty()
    }

    fn all_required_cut(&self) -> bool {
        self.stands
            .iter()
            .flatten()
            .all(|s| s.state == SlotState::Cut || !self.wires[s.wire].must_cut())
    }

    /// Ends the game if the goal is met or out of reach. Returns whether the
    /// game is over.
    fn check_end(&mut self) -> bool {
        if self.outcome.is_some() {
            return true;
        }
        self.refresh_streak();
        if self.goal_met() {
            self.outcome = Some(Outcome::Won);
        } else if self.goal_impossible() {
            self.outcome = Some(Outcome::Lost {
                cause: LossCause::GoalImpossible,
            });
        }
        self.outcome.is_some()
    }

    /// Picks the first seat from `from` on that can act, or ends the game.
    /// While a die is on the table, `from` is where its offer goes on.
    fn settle_active(&mut self, from: PlayerId) {
        if self.check_end() {
            return;
        }
        if self.modules.die.is_some() {
            self.settle_offer(from);
            return;
        }
        let n = self.players;
        // A bomb that stops the only seat that could act moves on.
        for _ in 0..n {
            for step in 0..n {
                let p = (from + step) % n;
                if self.can_act(p) {
                    self.active = p;
                    return;
                }
            }
            if self.modules.bomb.is_none() {
                break;
            }
            self.pass_bomb();
        }
        self.outcome = Some(Outcome::Lost {
            cause: LossCause::Stalemate,
        });
    }

    /// The values a setup mark on the own wire `own` of `player` may show: the
    /// wire's own type first (when its pool has a token), then, under
    /// `mark_value: adjacent`, the types one below and above that have a token
    /// left. Empty when the wire cannot be marked.
    fn mark_choices(&self, player: PlayerId, own: SlotRef) -> Vec<WireId> {
        let mut out = Vec::new();
        if self.owners.get(own.stand) != Some(&player) {
            return out;
        }
        let Some(s) = self.slot_at(own) else {
            return out;
        };
        let Some(value) = self.wires[s.wire].value else {
            return out;
        };
        if s.state != SlotState::Hidden {
            return out;
        }
        if self.tokens_left[s.wire] > 0 {
            out.push(s.wire);
        }
        if self.rules.mark_value == MarkValue::Adjacent {
            let near = [value.checked_sub(1), value.checked_add(1)];
            for v in near.into_iter().flatten() {
                if let Some(w) = self.wires.iter().position(|t| t.value == Some(v)) {
                    if self.tokens_left[w] > 0 {
                        out.push(w);
                    }
                }
            }
        }
        out
    }

    /// Whether `own` is an own wire of `player` that a setup mark may mark.
    fn markable(&self, player: PlayerId, own: SlotRef) -> bool {
        !self.mark_choices(player, own).is_empty()
    }

    /// Cut wires of the numbered `value`.
    pub fn cut_count(&self, value: u32) -> u32 {
        self.stands
            .iter()
            .flatten()
            .filter(|s| s.state == SlotState::Cut && self.wires[s.wire].value == Some(value))
            .count() as u32
    }

    /// Lock state and progress of equipment `card`.
    pub fn equipment_status(&self, card: usize) -> EquipmentStatus {
        match self.equipment[card].unlock {
            None => EquipmentStatus {
                unlocked: true,
                progress: None,
            },
            Some(Unlock::Cut(c)) => {
                let have = self.cut_count(c.value);
                EquipmentStatus {
                    unlocked: have >= c.count,
                    progress: Some(UnlockProgress {
                        have,
                        need: c.count,
                    }),
                }
            }
        }
    }

    /// Whether equipment `card` is unlocked (it has no condition or it holds).
    pub fn is_unlocked(&self, card: usize) -> bool {
        self.equipment_status(card).unlocked
    }

    /// The public progress track: cut wires per value and the special wires.
    pub fn track(&self) -> Track {
        let top = self
            .wires
            .iter()
            .filter_map(|t| t.value)
            .max()
            .unwrap_or(0)
            .max(TRACK_VALUES);
        let numbers = (1..=top)
            .map(|value| TrackNumber {
                value,
                total: self
                    .wires
                    .iter()
                    .filter(|t| t.value == Some(value))
                    .map(|t| t.copies)
                    .sum(),
                cut: self.cut_count(value),
            })
            .collect();
        let count = |w: WireId, state: SlotState| {
            self.stands
                .iter()
                .flatten()
                .filter(|s| s.wire == w && s.state == state)
                .count() as u32
        };
        let specials = self
            .wires
            .iter()
            .enumerate()
            .filter(|(_, t)| t.value.is_none())
            .map(|(w, t)| TrackSpecial {
                wire: w,
                key: t.key.clone(),
                kind: t.kind.clone(),
                pos: t.pos,
                total: t.copies,
                cut: count(w, SlotState::Cut),
                revealed: count(w, SlotState::Marked),
                ends_game_on_cut: t.ends_game_on_cut,
            })
            .collect();
        Track { numbers, specials }
    }

    /// The helper cards in play, one per seat.
    pub fn helper_cards(&self) -> Vec<HelperCard> {
        self.helper_of
            .iter()
            .zip(&self.helper_used)
            .enumerate()
            .map(|(seat, (&card, &used))| HelperCard {
                seat,
                card,
                used,
                side: if used {
                    CardSide::Back
                } else {
                    CardSide::Front
                },
            })
            .collect()
    }

    /// Whether a token can be placed on the wire of type `wire`: wires
    /// without a value take no token from the pool.
    fn token_available(&self, wire: WireId) -> bool {
        self.wires[wire].value.is_none() || self.tokens_left[wire] > 0
    }

    /// Puts a public info token on the face-down wire at `r`, if the pool of
    /// its value has one left. Returns whether a token was placed.
    fn place_token(&mut self, r: SlotRef) -> bool {
        let wire = self.wire_at(r);
        if self.stands[r.stand][r.slot].state != SlotState::Hidden || !self.token_available(wire) {
            return false;
        }
        self.put_mark(r, wire, true);
        true
    }

    /// Puts a token showing `shown` on the face-down wire at `r`, taking it
    /// from the pool of `shown`.
    fn put_mark(&mut self, r: SlotRef, shown: WireId, exact: bool) {
        if self.wires[shown].value.is_some() {
            self.tokens_left[shown] -= 1;
        }
        let slot = &mut self.stands[r.stand][r.slot];
        slot.state = SlotState::Marked;
        slot.mark = Some(Mark {
            value: shown,
            exact,
        });
    }

    /// Whether a failed guess at `target` leaves the wire face down only
    /// because the pool of its value is empty (a public tell).
    fn token_blocked(&self, target: SlotRef) -> bool {
        !self.rules.hidden_tokens
            && self
                .slot_at(target)
                .is_some_and(|s| s.state == SlotState::Hidden && !self.token_available(s.wire))
    }

    /// Every wire `player` may mark now.
    fn markable_wires(&self, player: PlayerId) -> Vec<SlotRef> {
        let mut out = Vec::new();
        for stand in self.stands_of(player) {
            for slot in 0..self.stands[stand].len() {
                let r = SlotRef { stand, slot };
                if self.markable(player, r) {
                    out.push(r);
                }
            }
        }
        out
    }

    /// The first seat from `from` on that can still mark a wire.
    fn next_marker(&self, from: PlayerId) -> Option<PlayerId> {
        (from..self.players).find(|&p| !self.markable_wires(p).is_empty())
    }

    /// Whether `r` is a face-down wire that nobody has marked.
    fn is_hidden(&self, r: SlotRef) -> bool {
        self.slot_at(r)
            .is_some_and(|s| s.state == SlotState::Hidden)
    }

    /// Every face-down (hidden) wire.
    fn hidden_refs(&self) -> Vec<SlotRef> {
        let mut refs = Vec::new();
        for (stand, row) in self.stands.iter().enumerate() {
            for (slot, s) in row.iter().enumerate() {
                if s.state == SlotState::Hidden {
                    refs.push(SlotRef { stand, slot });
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
        if !self.is_unlocked(card) {
            return Err(WireError::Illegal(format!("`{}` is still locked", eq.id)));
        }
        Ok(eq.effect)
    }

    /// Checks the target of a guess: an uncut wire on a stand of another seat.
    fn check_target(&self, player: PlayerId, target: SlotRef) -> Result<(), WireError> {
        if target.stand >= self.stands.len() || self.owners[target.stand] == player {
            return Err(WireError::Illegal(
                "target must be on a stand of another seat".into(),
            ));
        }
        if self
            .slot_at(target)
            .is_none_or(|s| s.state == SlotState::Cut)
        {
            return Err(WireError::Illegal(
                "target wire is not an uncut wire".into(),
            ));
        }
        Ok(())
    }

    /// Goal `core`: the pair cut at `target` must be allowed.
    fn check_core(&self, player: PlayerId, target: SlotRef) -> Result<(), WireError> {
        if self.pair_cut_allowed(player, target.stand) {
            Ok(())
        } else {
            Err(WireError::Illegal(
                "the last wire of the protected seat waits for the others".into(),
            ))
        }
    }

    /// Checks a named own wire: an uncut wire of the actor whose type may be
    /// named now. Returns the type.
    fn check_own(&self, player: PlayerId, own: SlotRef, mask: u128) -> Result<WireId, WireError> {
        let bad = |m: &str| Err(WireError::Illegal(m.to_string()));
        if self.owners.get(own.stand) != Some(&player) {
            return bad("the named wire must be on a stand of the actor");
        }
        let Some(s) = self.slot_at(own) else {
            return bad("the named wire does not exist");
        };
        if s.state == SlotState::Cut {
            return bad("the named wire is cut already");
        }
        if mask & (1 << s.wire) == 0 {
            return bad("that wire cannot be named now");
        }
        Ok(s.wire)
    }

    /// Checks the target of an information card: a face-down wire on a stand
    /// of another seat that the actor does not know yet.
    fn check_unknown(&self, player: PlayerId, target: SlotRef) -> Result<(), WireError> {
        if target.stand >= self.stands.len()
            || self.owners[target.stand] == player
            || !self.is_hidden(target)
            || self.peeked(player, target)
        {
            return Err(WireError::Illegal(
                "target must be an unknown face-down wire of another seat".into(),
            ));
        }
        Ok(())
    }

    fn check(&self, player: PlayerId, action: &Action) -> Result<(), WireError> {
        let bad = |m: &str| Err(WireError::Illegal(m.to_string()));
        if self.marking {
            return match *action {
                Action::Mark { own } => {
                    let wire = self.slot_at(own).map(|s| s.wire);
                    if wire.is_some() && self.mark_choices(player, own).first() == wire.as_ref() {
                        Ok(())
                    } else {
                        bad("a mark needs an own face-down wire with a number and a free token")
                    }
                }
                Action::MarkAs { own, shown } => {
                    if self.rules.mark_value != MarkValue::Adjacent {
                        return bad("this mission's marks show the wire's own value");
                    }
                    let wire = self.slot_at(own).map(|s| s.wire);
                    if wire == Some(shown) || !self.mark_choices(player, own).contains(&shown) {
                        return bad("a mark shows a value one below or above, with a free token");
                    }
                    Ok(())
                }
                _ => bad("the setup marks come first"),
            };
        }
        let mask = self.turn_mask();
        if matches!(
            action,
            Action::Guess { .. }
                | Action::BetGuess { .. }
                | Action::DoubleGuess { .. }
                | Action::DoubleDetector { .. }
                | Action::Declare { .. }
                | Action::FreeGuess { .. }
        ) && self.modules.bomb == Some(player)
        {
            return bad("the holder of the bomb may not guess");
        }
        match *action {
            Action::Mark { .. } | Action::MarkAs { .. } => bad("the setup marks are over")?,
            Action::BetGuess { .. } if !self.rules.bet => bad("this mission has no bets")?,
            Action::Pass => {
                if !self.may_pass(player) {
                    return bad("the actor may not pass");
                }
            }
            Action::FreeGuess { target, own } => {
                if self.modules.free_guesses_of(player) == 0 {
                    return bad("the actor has no free guess");
                }
                self.check_target(player, target)?;
                self.check_own(player, own, self.nameable_mask())?;
                self.check_core(player, target)?;
            }
            Action::FreeToken { own } => {
                if self.modules.free_tokens_of(player) == 0 {
                    return bad("the actor has no free token");
                }
                if self.owners.get(own.stand) != Some(&player)
                    || !self.is_hidden(own)
                    || !self.token_available(self.wire_at(own))
                {
                    return bad("a token needs an own face-down wire and a token left");
                }
            }
            Action::Guess { target, own } | Action::BetGuess { target, own } => {
                self.check_target(player, target)?;
                self.check_own(player, own, mask)?;
                self.check_core(player, target)?;
            }
            Action::SoloCut { wire } => {
                if !self.toggles.solo_cut {
                    return bad("solo cuts are off in this mission");
                }
                if wire >= self.wires.len() || mask & (1 << wire) == 0 {
                    return bad("that wire cannot be named now");
                }
                let held = self.held(player, wire);
                if held == 0 || held != self.remaining(wire) {
                    return bad("the actor does not hold all remaining copies");
                }
                if !self.solo_allowed(player, held) {
                    return bad("the last wire of the protected seat waits for the others");
                }
            }
            Action::DoubleGuess {
                card,
                target,
                own,
                other,
            } => {
                if !matches!(self.card_effect(card)?, Effect::DoubleGuess {}) {
                    return bad("that card is not a double guess");
                }
                if self.modules.die.is_some() {
                    return bad("a die turn names one value only");
                }
                self.check_target(player, target)?;
                let w = self.check_own(player, own, mask)?;
                let v = self.check_own(player, other, mask)?;
                if own == other || w == v {
                    return bad("a double guess names two own wires of different types");
                }
                self.check_core(player, target)?;
            }
            Action::DoubleDetector { a, b, own } => {
                if !matches!(
                    self.helper_ready(player),
                    Some(HelperEffect::DoubleDetector {})
                ) {
                    return bad("the actor has no double detector to use");
                }
                self.check_target(player, a)?;
                self.check_target(player, b)?;
                if a.stand != b.stand || a.slot == b.slot {
                    return bad("the detector needs two different wires on one stand");
                }
                self.check_own(player, own, mask)?;
                self.check_core(player, a)?;
            }
            Action::Announce { own } => {
                if !self.rules.communication {
                    return bad("announcements are off in this mission");
                }
                if self.announced[player] {
                    return bad("the actor announced a wire already");
                }
                if self.owners.get(own.stand) != Some(&player) || !self.is_hidden(own) {
                    return bad("only an own face-down wire can be announced");
                }
            }
            Action::RevealParity { card, target } => {
                if !matches!(self.card_effect(card)?, Effect::RevealParity { .. }) {
                    return bad("that card does not reveal parity");
                }
                self.check_unknown(player, target)?;
            }
            Action::Peek { card, target } => {
                if !matches!(self.card_effect(card)?, Effect::Peek {}) {
                    return bad("that card is not a peek");
                }
                self.check_unknown(player, target)?;
            }
            Action::Compare { card, a, b } => {
                if !matches!(self.card_effect(card)?, Effect::Compare { .. }) {
                    return bad("that card does not compare");
                }
                if a == b || !self.is_hidden(a) || !self.is_hidden(b) {
                    return bad("compare needs two different face-down wires");
                }
                if self.owners[a.stand] == player && self.owners[b.stand] == player {
                    return bad("compare needs a wire of another seat");
                }
            }
            Action::SwapWires { card, a, b } => {
                if !matches!(self.card_effect(card)?, Effect::SwapWires {}) {
                    return bad("that card does not swap wires");
                }
                // Check the wires first: `is_hidden` also rejects stands that
                // do not exist, so the owner lookups below cannot go out of range.
                if !self.is_hidden(a)
                    || !self.is_hidden(b)
                    || self.owners[a.stand] == self.owners[b.stand]
                {
                    return bad("swap needs face-down wires of two different seats");
                }
            }
            Action::Declare { target } => {
                if !matches!(self.rules.goal, Some(Goal::RedHunt { .. })) {
                    return bad("this mission has no declarations");
                }
                self.check_target(player, target)?;
            }
        }
        Ok(())
    }

    /// Uses an `absorb_failure` card if one has a use left.
    fn absorb(&mut self) -> bool {
        let card = (0..self.equipment.len()).find(|&c| {
            self.uses_left[c] > 0
                && matches!(self.equipment[c].effect, Effect::AbsorbFailure {})
                && self.is_unlocked(c)
        });
        let Some(card) = card else { return false };
        self.uses_left[card] -= 1;
        self.log.push(Event::Absorb { card });
        true
    }

    /// A wrong guess at `target`, whose wire is really `actual`.
    fn miss(&mut self, target: SlotRef, actual: WireId) {
        let hazard = self.wires[actual].ends_game_on_cut;
        if hazard || !self.absorb() {
            self.failures += 1;
        }
        if let Some(die) = self.modules.die {
            self.stands[target.stand][target.slot].not_values |= 1 << die.value;
        } else if !self.rules.hidden_tokens {
            self.place_token(target);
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

    /// Costs `n` failures, each of which a card may absorb.
    fn penalty(&mut self, n: u32) {
        for _ in 0..n {
            if !self.absorb() {
                self.failures += 1;
            }
        }
        if self.failures >= self.failure_limit {
            self.outcome = Some(Outcome::Lost {
                cause: LossCause::FailureLimit,
            });
        }
    }

    /// Goal `minefields`: removes the mined wires among `targets` (2 failures
    /// each). Returns whether there was one; the move then does nothing else.
    fn detonate(&mut self, actor: PlayerId, targets: &[SlotRef]) -> bool {
        let mut any = false;
        for &target in targets {
            let wire = self.wire_at(target);
            if !self.is_mined(wire) {
                continue;
            }
            any = true;
            self.cut(target);
            self.log.push(Event::Mine {
                actor,
                target,
                wire,
            });
            self.penalty(2);
        }
        any
    }

    /// A declaration (already checked).
    /// Returns whether the declared wire was cut.
    fn declare(&mut self, actor: PlayerId, target: SlotRef) -> bool {
        let Some(Goal::RedHunt { forgiving, .. }) = self.rules.goal else {
            unreachable!("checked: a red hunt")
        };
        let hit = self.wires[self.wire_at(target)].ends_game_on_cut;
        let no_token = !hit && forgiving && self.token_blocked(target);
        self.log.push(Event::Declare {
            actor,
            target,
            hit,
            no_token,
        });
        if hit {
            self.cut(target);
        } else if forgiving {
            self.penalty(2);
            if !self.rules.hidden_tokens {
                self.place_token(target);
            }
        } else {
            self.outcome = Some(Outcome::Lost {
                cause: LossCause::WrongDeclaration,
            });
        }
        hit
    }

    fn cut(&mut self, r: SlotRef) {
        self.stands[r.stand][r.slot].state = SlotState::Cut;
    }

    fn wire_at(&self, r: SlotRef) -> WireId {
        self.stands[r.stand][r.slot].wire
    }

    /// Applies a free action (already checked).
    fn apply_free(&mut self, player: PlayerId, action: Action) {
        match action {
            Action::Announce { own } => {
                let wire = self.wire_at(own);
                // Said aloud either way; the token needs a free one in the pool.
                self.place_token(own);
                self.announced[player] = true;
                self.log.push(Event::Announce {
                    actor: player,
                    own,
                    wire,
                });
            }
            Action::RevealParity { card, target } => {
                self.uses_left[card] -= 1;
                let Effect::RevealParity { modulus } = self.equipment[card].effect else {
                    unreachable!("checked: a parity card")
                };
                let residue = self.wires[self.wire_at(target)].value.map(|v| v % modulus);
                self.log.push(Event::Parity {
                    actor: player,
                    card,
                    target,
                    modulus,
                    residue,
                });
            }
            Action::Compare { card, a, b } => {
                self.uses_left[card] -= 1;
                let Effect::Compare { or_equal } = self.equipment[card].effect else {
                    unreachable!("checked: a compare card")
                };
                let (wa, wb) = (self.wire_at(a), self.wire_at(b));
                self.log.push(Event::Compare {
                    actor: player,
                    card,
                    a,
                    b,
                    or_equal,
                    holds: if or_equal { wa <= wb } else { wa < wb },
                });
            }
            Action::Peek { card, target } => {
                self.uses_left[card] -= 1;
                self.peeks.push(Peek {
                    viewer: player,
                    target,
                });
                self.log.push(Event::Peek {
                    actor: player,
                    card,
                    target,
                });
            }
            Action::SwapWires { card, a, b } => {
                self.uses_left[card] -= 1;
                // The whole slot moves, so a `not X` mark stays with its wire.
                let (sa, sb) = (
                    self.stands[a.stand][a.slot],
                    self.stands[b.stand][b.slot],
                );
                self.stands[a.stand][a.slot] = sb;
                self.stands[b.stand][b.slot] = sa;
                self.sort_stand(a.stand);
                self.sort_stand(b.stand);
                self.peeks
                    .retain(|k| k.target.stand != a.stand && k.target.stand != b.stand);
                self.log.push(Event::Swap {
                    actor: player,
                    card,
                    a,
                    b,
                });
            }
            Action::FreeGuess { target, own } => self.free_guess(player, target, own),
            Action::FreeToken { own } => self.free_token(player, own),
            Action::Mark { .. }
            | Action::MarkAs { .. }
            | Action::Guess { .. }
            | Action::SoloCut { .. }
            | Action::DoubleGuess { .. }
            | Action::DoubleDetector { .. }
            | Action::Declare { .. }
            | Action::BetGuess { .. }
            | Action::Pass => {
                unreachable!("not a free action")
            }
        }
    }

    /// Applies a setup mark (already checked) and moves on to the next
    /// marker, or to the first turn.
    fn apply_mark(&mut self, player: PlayerId, own: SlotRef, shown: WireId) {
        // Under `adjacent` no setup mark is known to be true, whatever it shows.
        let exact = self.rules.mark_value == MarkValue::Exact;
        self.put_mark(own, shown, exact);
        self.log.push(Event::Mark {
            actor: player,
            own,
            wire: shown,
        });
        match self.next_marker(player + 1) {
            Some(next) => self.active = next,
            None => {
                self.marking = false;
                self.first_turn();
            }
        }
    }
}

/// The values of the numbered wires in the table, ascending.
fn numbered_values(wires: &[WireType]) -> Vec<u32> {
    wires.iter().filter_map(|t| t.value).collect()
}

/// Whether wires of type `wire` are mined under `rules`.
pub(crate) fn is_mined(rules: &Rules, wires: &[WireType], wire: WireId) -> bool {
    match (&rules.goal, wires[wire].value) {
        (Some(Goal::Minefields { values }), Some(v)) => values.contains(&v),
        _ => false,
    }
}

/// Checks that `goal` can be played with the mission and adds the wires it
/// needs to the table.
fn prepare_goal(
    config: &Config,
    goal: &GoalDef,
    players: usize,
    table: &mut Vec<WireType>,
) -> Result<(), WireError> {
    let id = &config.mission.id;
    let bad = |m: &str| {
        Err(WireError::Data(DataError(format!(
            "mission `{id}`: goal `{}` {m}",
            goal.id()
        ))))
    };
    let values = numbered_values(table);
    match goal {
        GoalDef::RedHunt { .. } => {
            add_hazards(&config.registry, id, table, players as u32 + 1)?;
        }
        GoalDef::Streak { length, .. } => {
            let possible = values
                .iter()
                .any(|&v| (v..v.saturating_add(*length)).all(|x| values.contains(&x)));
            if !possible {
                return bad("needs that many consecutive values");
            }
        }
        GoalDef::Vip { seat } | GoalDef::Core { seat } => {
            if seat.is_some_and(|s| s >= players) {
                return bad("names a seat that does not exist");
            }
            // A wire that is never cut would keep the other stands occupied.
            if matches!(goal, GoalDef::Core { .. }) && table.iter().any(|t| t.ends_game_on_cut) {
                return bad("cannot be played with game-ending wires");
            }
        }
        GoalDef::Minefields {
            count,
            values: mined,
        } => {
            let n = if mined.is_empty() {
                *count as usize
            } else {
                mined.len()
            };
            if n >= values.len() || mined.iter().any(|v| !values.contains(v)) {
                return bad("needs mined values in play and some value left to cut");
            }
        }
        GoalDef::Collector { values: need } => {
            let pairs = table
                .iter()
                .filter(|t| t.value.is_some() && t.copies >= 2)
                .count();
            if pairs < *need as usize {
                return bad("needs that many values with two copies");
            }
        }
    }
    Ok(())
}

fn stands_of(owners: &[PlayerId], player: PlayerId) -> Vec<StandId> {
    (0..owners.len()).filter(|&s| owners[s] == player).collect()
}

impl Game for WireCoop {
    type Config = Config;
    type Action = Action;
    type View = View;
    type Error = WireError;

    fn new_game(config: &Config, num_players: usize, seed: u64) -> Result<Self, WireError> {
        let setup = Self::setup(config, num_players)?;
        // A random deal gives every stand a wire.
        let wires: usize = setup.wires.iter().map(|t| t.copies as usize).sum();
        if wires < setup.owners.len() {
            return Err(WireError::TooFewWires {
                wires,
                stands: setup.owners.len(),
            });
        }
        let mut deck: Vec<WireId> = Vec::new();
        for (id, t) in setup.wires.iter().enumerate() {
            deck.extend(std::iter::repeat_n(id, t.copies as usize));
        }
        let mut rng = Rng::seed_from_u64(seed);
        rng.shuffle(&mut deck);
        let stand_total = setup.owners.len();
        let mut stands = vec![Vec::new(); stand_total];
        for (i, wire) in deck.into_iter().enumerate() {
            stands[i % stand_total].push(wire);
        }
        let first = rng.below(num_players);
        let mut cards: Vec<usize> = (0..setup.helpers.len()).collect();
        rng.shuffle(&mut cards);
        let helper_of = (0..num_players)
            .map(|p| cards.get(p % cards.len().max(1)).copied().unwrap_or(0))
            .collect();
        let mut game = Self::from_stands(config, setup, stands, first, helper_of);
        let face_up = config.mission.setup.face_up_start as usize;
        if face_up > 0 {
            for st in 0..game.stands.len() {
                let mut order: Vec<usize> = (0..game.stands[st].len()).collect();
                rng.shuffle(&mut order);
                // Face-up wires take their tokens from the pool too.
                let mut placed = 0;
                for i in order {
                    if placed == face_up {
                        break;
                    }
                    if game.place_token(SlotRef { stand: st, slot: i }) {
                        placed += 1;
                    }
                }
            }
        }
        // Last, so a mission without a goal draws the same numbers as before.
        game.init_goal(config.mission.rules.goal.as_ref(), Some(&mut rng));
        if game.rules.uses_chance() {
            game.chance = Some(rng.fork());
        }
        game.begin();
        Ok(game)
    }

    fn num_players(&self) -> usize {
        self.players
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
        if self.marking {
            let mut marks = Vec::new();
            for own in self.markable_wires(player) {
                let wire = self.wire_at(own);
                for shown in self.mark_choices(player, own) {
                    marks.push(if shown == wire {
                        Action::Mark { own }
                    } else {
                        Action::MarkAs { own, shown }
                    });
                }
            }
            return marks;
        }
        let mask = self.turn_mask();
        let armed = self.modules.bomb == Some(player);
        let mut actions: Vec<Action> = self
            .solo_cuts(player, mask)
            .into_iter()
            .map(|wire| Action::SoloCut { wire })
            .collect();
        let own = self.own_wires(player, mask);
        // Uncut wires on the stands of the others.
        let mut targets: Vec<SlotRef> = Vec::new();
        for (stand, row) in self.stands.iter().enumerate() {
            if self.owners[stand] == player {
                continue;
            }
            for (slot, s) in row.iter().enumerate() {
                if s.state != SlotState::Cut {
                    targets.push(SlotRef { stand, slot });
                }
            }
        }
        if armed {
            targets.clear();
        }
        if matches!(self.rules.goal, Some(Goal::RedHunt { .. })) {
            actions.extend(targets.iter().map(|&target| Action::Declare { target }));
        }
        targets.retain(|t| self.pair_cut_allowed(player, t.stand));
        for &target in &targets {
            for &o in &own {
                actions.push(Action::Guess { target, own: o });
            }
        }
        // Double guesses.
        for (card, eq) in self.equipment.iter().enumerate() {
            if self.uses_left[card] == 0
                || !matches!(eq.effect, Effect::DoubleGuess {})
                || !self.is_unlocked(card)
                || self.modules.die.is_some()
            {
                continue;
            }
            for &target in &targets {
                for (i, &o) in own.iter().enumerate() {
                    for &other in &own[i + 1..] {
                        if self.wire_at(o) != self.wire_at(other) {
                            actions.push(Action::DoubleGuess {
                                card,
                                target,
                                own: o,
                                other,
                            });
                        }
                    }
                }
            }
        }
        // The double detector of the helper card.
        if matches!(
            self.helper_ready(player),
            Some(HelperEffect::DoubleDetector {})
        ) {
            for (i, &a) in targets.iter().enumerate() {
                for &b in &targets[i + 1..] {
                    if a.stand != b.stand {
                        break; // `targets` is ordered by stand
                    }
                    for &o in &own {
                        actions.push(Action::DoubleDetector { a, b, own: o });
                    }
                }
            }
        }
        // Free actions.
        if self.rules.communication && !self.announced[player] {
            for stand in self.stands_of(player) {
                for (slot, s) in self.stands[stand].iter().enumerate() {
                    if s.state == SlotState::Hidden {
                        actions.push(Action::Announce {
                            own: SlotRef { stand, slot },
                        });
                    }
                }
            }
        }
        let hidden = self.hidden_refs();
        let unknown: Vec<SlotRef> = hidden
            .iter()
            .copied()
            .filter(|r| self.owners[r.stand] != player && !self.peeked(player, *r))
            .collect();
        for (card, eq) in self.equipment.iter().enumerate() {
            if self.uses_left[card] == 0 || !self.is_unlocked(card) {
                continue;
            }
            match eq.effect {
                Effect::RevealParity { .. } => {
                    for &target in &unknown {
                        actions.push(Action::RevealParity { card, target });
                    }
                }
                Effect::Peek {} => {
                    for &target in &unknown {
                        actions.push(Action::Peek { card, target });
                    }
                }
                Effect::Compare { .. } => {
                    for (i, &a) in hidden.iter().enumerate() {
                        for &b in &hidden[i + 1..] {
                            if self.owners[a.stand] != player || self.owners[b.stand] != player {
                                actions.push(Action::Compare { card, a, b });
                            }
                        }
                    }
                }
                Effect::SwapWires {} => {
                    for (i, &a) in hidden.iter().enumerate() {
                        for &b in &hidden[i + 1..] {
                            if self.owners[a.stand] != self.owners[b.stand] {
                                actions.push(Action::SwapWires { card, a, b });
                            }
                        }
                    }
                }
                Effect::DoubleGuess {} | Effect::AbsorbFailure {} => {}
            }
        }
        self.module_actions(player, &targets, &own, &mut actions);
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
        match action {
            Action::Mark { own } => {
                let shown = self.wire_at(own);
                self.apply_mark(player, own, shown);
                return Ok(());
            }
            Action::MarkAs { own, shown } => {
                self.apply_mark(player, own, shown);
                return Ok(());
            }
            _ => {}
        }
        let closed = self.closed_values();
        if action.is_free() {
            self.apply_free(player, action);
            self.draw_closed(player, closed);
            // The turn goes on, unless the action left the actor stuck.
            self.settle_active(player);
            if self.active != player {
                self.end_round(player);
            }
            return Ok(());
        }
        if action == Action::Pass {
            self.pass(player);
            return Ok(());
        }
        let bet = matches!(action, Action::BetGuess { .. });
        let die = self.modules.die.is_some();
        // Whether the move cut what it pointed at.
        let hit = match action {
            Action::Guess { target, own } | Action::BetGuess { target, own } => {
                let named = self.wire_at(own);
                let actual = self.wire_at(target);
                if bet {
                    self.log.push(Event::Bet { actor: player });
                }
                if self.detonate(player, &[target]) {
                    self.note_miss();
                    false
                } else if actual == named {
                    self.note_cut(named);
                    self.cut(target);
                    self.cut(own);
                    self.log.push(Event::Guess {
                        actor: player,
                        target,
                        own: Some(own),
                        wire: Some(named),
                        hit: true,
                        no_token: false,
                    });
                    true
                } else {
                    self.log.push(Event::Guess {
                        actor: player,
                        target,
                        own: Some(own),
                        // The value of a die turn is public anyway.
                        wire: (self.toggles.public_claims || die).then_some(named),
                        hit: false,
                        no_token: !die && self.token_blocked(target),
                    });
                    self.miss(target, actual);
                    self.note_miss();
                    false
                }
            }
            Action::DoubleGuess {
                card,
                target,
                own,
                other,
            } => {
                self.uses_left[card] -= 1;
                let (named, named_other) = (self.wire_at(own), self.wire_at(other));
                let actual = self.wire_at(target);
                if self.detonate(player, &[target]) {
                    self.note_miss();
                    false
                } else if actual == named || actual == named_other {
                    self.note_cut(actual);
                    self.cut(target);
                    self.cut(if actual == named { own } else { other });
                    self.log.push(Event::DoubleGuess {
                        actor: player,
                        target,
                        own: [Some(own), Some(other)],
                        wires: Some([named, named_other]),
                        hit: true,
                        cut: Some(actual),
                        no_token: false,
                    });
                    true
                } else {
                    self.log.push(Event::DoubleGuess {
                        actor: player,
                        target,
                        own: [Some(own), Some(other)],
                        wires: self.toggles.public_claims.then_some([named, named_other]),
                        hit: false,
                        cut: None,
                        no_token: self.token_blocked(target),
                    });
                    self.miss(target, actual);
                    self.note_miss();
                    false
                }
            }
            Action::DoubleDetector { a, b, own } => {
                self.helper_used[player] = true;
                let named = self.wire_at(own);
                let cut = [a, b]
                    .into_iter()
                    .filter(|&r| self.wire_at(r) == named)
                    .min_by_key(|r| r.slot);
                let mined = self.detonate(player, &[a, b]);
                match cut {
                    _ if mined => {
                        self.note_miss();
                        false
                    }
                    Some(hit) => {
                        self.note_cut(named);
                        self.cut(hit);
                        self.cut(own);
                        self.log.push(Event::DoubleDetector {
                            actor: player,
                            a,
                            b,
                            own: Some(own),
                            wire: Some(named),
                            hit: true,
                            cut: Some(hit),
                            no_token: false,
                        });
                        true
                    }
                    None => {
                        self.log.push(Event::DoubleDetector {
                            actor: player,
                            a,
                            b,
                            own: Some(own),
                            wire: (self.toggles.public_claims || die).then_some(named),
                            hit: false,
                            cut: None,
                            no_token: !die && self.token_blocked(a),
                        });
                        self.miss(a, self.wire_at(a));
                        self.note_miss();
                        false
                    }
                }
            }
            Action::Declare { target } => self.declare(player, target),
            Action::SoloCut { wire } => {
                self.note_cut(wire);
                let mut count = 0;
                for stand in self.stands_of(player) {
                    for s in self.stands[stand].iter_mut() {
                        if s.wire == wire && s.state != SlotState::Cut {
                            s.state = SlotState::Cut;
                            count += 1;
                        }
                    }
                }
                self.log.push(Event::SoloCut {
                    actor: player,
                    wire,
                    count,
                });
                true
            }
            _ => unreachable!("passes, free actions and marks are handled above"),
        };
        self.resolve(player, hit, bet, closed);
        self.turn += 1;
        self.end_turn(player);
        Ok(())
    }

    fn view(&self, player: PlayerId) -> View {
        let stands = self
            .stands
            .iter()
            .enumerate()
            .map(|(st, row)| {
                row.iter()
                    .enumerate()
                    .map(|(i, s)| SlotView {
                        state: s.state,
                        // A token that may not show the true type (setup
                        // marks under `adjacent`) does not reveal the wire.
                        wire: (self.owners[st] == player
                            || s.state == SlotState::Cut
                            || (s.state == SlotState::Marked && s.mark.is_none_or(|m| m.exact))
                            || self.peeked(player, SlotRef { stand: st, slot: i }))
                        .then_some(s.wire),
                        mark: s.mark,
                        not_values: s.not_values,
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
            equipment_status: (0..self.equipment.len())
                .map(|c| self.equipment_status(c))
                .collect(),
            helpers: Arc::clone(&self.helpers),
            helper_of: self.helper_of.clone(),
            helper_used: self.helper_used.clone(),
            helper_cards: self.helper_cards(),
            track: self.track(),
            players: self.players,
            owners: self.owners.clone(),
            announced: self.announced.clone(),
            tokens_left: self.tokens_left.clone(),
            marking: self.marking,
            start: self.start,
            active: self.outcome.is_none().then_some(self.active),
            turn: self.turn,
            outcome: self.outcome,
            stands,
            log: self.log.iter().map(|e| e.redacted_for(player)).collect(),
            streak: self.streak,
            modules: self.modules.clone(),
        }
    }

    fn scores(&self) -> Vec<i32> {
        let score = i32::from(self.outcome == Some(Outcome::Won));
        vec![score; self.players]
    }

    fn determinize(view: &View, rng: &mut Rng) -> Self {
        let knowledge = Knowledge::new(view);
        let fill = knowledge.sample_or_best_effort(rng);
        let mut peeks = Vec::new();
        let mut stands: Vec<Vec<Slot>> = Vec::new();
        for (st, row) in view.stands.iter().enumerate() {
            let mut out = Vec::new();
            for (i, s) in row.iter().enumerate() {
                let at = SlotRef { stand: st, slot: i };
                let wire = match knowledge.slot(st, i) {
                    SlotKnowledge::Known(w) => {
                        // A face-down wire of another seat that the view
                        // shows: a peek.
                        // A face-down wire, or one whose token may be off
                        // (a seat remembers a stand it swapped away).
                        let covered = s.state == SlotState::Hidden
                            || s.mark
                                .is_some_and(|m| !m.exact && s.state != SlotState::Cut);
                        if s.wire.is_some() && view.owners[st] != view.player && covered {
                            peeks.push(Peek {
                                viewer: view.player,
                                target: at,
                            });
                        }
                        w
                    }
                    SlotKnowledge::Unknown(v) => fill[v],
                };
                out.push(Slot {
                    wire,
                    state: s.state,
                    mark: s.mark,
                    not_values: s.not_values,
                });
            }
            stands.push(out);
        }
        WireCoop {
            mission: view.mission.clone(),
            wires: Arc::clone(&view.wires),
            failure_limit: view.failure_limit,
            toggles: view.toggles,
            rules: view.rules.clone(),
            equipment: Arc::clone(&view.equipment),
            uses_left: view.uses_left.clone(),
            helpers: Arc::clone(&view.helpers),
            helper_of: view.helper_of.clone(),
            helper_used: view.helper_used.clone(),
            players: view.players,
            owners: view.owners.clone(),
            announced: view.announced.clone(),
            peeks,
            stands,
            tokens_left: view.tokens_left.clone(),
            marking: view.marking,
            start: view.start,
            failures: view.failures,
            active: view.active.unwrap_or(view.player),
            turn: view.turn,
            outcome: view.outcome,
            log: view.log.clone(),
            streak: view.streak,
            modules: view.modules.clone(),
            chance: view.rules.uses_chance().then(|| rng.fork()),
        }
    }
}
