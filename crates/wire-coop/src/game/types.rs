//! Slots, outcomes, actions and the event log.

use super::*;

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
