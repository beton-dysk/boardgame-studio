//! The rules as an [`engine::Game`]: the base game here, the advanced modules
//! described in [`crate::modules`].
//!
//! # Round
//!
//! 1. The team takes the reroll token of the altitude space, traffic dice add
//!    planes, and both seats roll four hidden dice.
//! 2. Seats place one die each in turn; the altitude space names who starts.
//!    Axis and engines resolve as soon as their second die is placed, every
//!    other slot at once.
//! 3. Both axis and both engine slots must be filled, then the plane descends.
//!
//! In the last round the engines do not move the plane: their speed is held
//! against the brakes instead, and the landing conditions are checked at the
//! end of the round. With kerosene in play, the end of every round first burns
//! the idle kerosene.
//!
//! # Modelling decisions
//!
//! - **Reroll tokens** may be spent at any time by either player in the
//!   tabletop game. Here only the player whose turn it is can spend one, before
//!   placing ([`Action::SpendReroll`]). Then every seat that still holds dice
//!   picks what to reroll ([`Action::Reroll`]), simultaneously.
//! - **Active switches** (gear, flaps, brakes already deployed) still accept a
//!   die of the right value, with no effect.
//! - **Markers** sit between two speeds. [`Board::blue_marker`] and
//!   [`Board::orange_marker`] return the speed just below the marker, so a
//!   marker at 4.5 is reported as 4. The brake marker sits just above the
//!   highest deployed brake value `b`, so a landing speed passes if it is at
//!   most `b`; with no brake deployed it always fails. The speed is compared
//!   with the brakes deployed when the second engine die is placed.

use engine::{Game, PlayerId, Rng};
use serde::{Deserialize, Serialize};
use std::fmt::{self, Display};
use std::sync::Arc;

use crate::modules::{
    turn_wind, Modules, Unsupported, ICE_VALUES, INTERN_TOKENS, KEROSENE_IDLE_BURN, KEROSENE_START,
    WIND_DIAL,
};
use crate::scenario::{Scenario, ScenarioError, PLANE_SUPPLY};

/// Seat of the pilot (blue dice).
pub const PILOT: PlayerId = 0;
/// Seat of the copilot (orange dice).
pub const COPILOT: PlayerId = 1;
/// Number of seats.
pub const SEATS: usize = 2;
/// Dice each seat rolls per round.
pub const DICE_PER_SEAT: usize = 4;
/// Most coffee tokens the team can hold.
pub const MAX_COFFEE: u8 = 3;

/// The plane spins when the axis reaches this tilt.
const SPIN_AXIS: i8 = 3;
/// Blue and orange markers with nothing deployed (they sit at 4.5 and 8.5).
const BLUE_START: u8 = 4;
const ORANGE_START: u8 = 8;
/// Accepted die values of the landing gear and flap slots.
const GEAR_VALUES: [[u8; 2]; 3] = [[1, 2], [3, 4], [5, 6]];
const FLAP_VALUES: [[u8; 2]; 4] = [[1, 2], [2, 3], [4, 5], [5, 6]];
const BRAKE_VALUES: [u8; 3] = [2, 4, 6];
/// Concentration (coffee) slots, shared by both seats.
const CONCENTRATION_SLOTS: usize = 3;

/// A place for a die on the control panel. Slots of which a seat has several
/// equivalent copies (radio, concentration) are not numbered.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Slot {
    /// One per seat, mandatory.
    Axis,
    /// One per seat, mandatory.
    Engines,
    /// One for the pilot, two for the copilot.
    Radio,
    /// Pilot only, `0..3`, any order.
    Gear(u8),
    /// Copilot only, `0..4`, in order.
    Flaps(u8),
    /// Pilot only, `0..3`, in order.
    Brakes(u8),
    /// Three slots for either seat.
    Concentration,
    /// Kerosene module: one slot for either seat.
    Kerosene,
    /// Intern module: one per seat, played with [`Action::Intern`].
    Intern,
    /// Ice brake module: the pilot's slot of a column, `0..4`.
    IceTop(u8),
    /// Ice brake module: the shared slot of a column, `0..4`.
    IceBottom(u8),
}

impl Slot {
    /// Every slot.
    pub const ALL: [Slot; 24] = [
        Slot::Axis,
        Slot::Engines,
        Slot::Radio,
        Slot::Gear(0),
        Slot::Gear(1),
        Slot::Gear(2),
        Slot::Flaps(0),
        Slot::Flaps(1),
        Slot::Flaps(2),
        Slot::Flaps(3),
        Slot::Brakes(0),
        Slot::Brakes(1),
        Slot::Brakes(2),
        Slot::Concentration,
        Slot::Kerosene,
        Slot::Intern,
        Slot::IceTop(0),
        Slot::IceTop(1),
        Slot::IceTop(2),
        Slot::IceTop(3),
        Slot::IceBottom(0),
        Slot::IceBottom(1),
        Slot::IceBottom(2),
        Slot::IceBottom(3),
    ];
}

/// One move.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Action {
    /// Places the die showing `die` as `value`; each step of difference costs
    /// one coffee token.
    Place { die: u8, value: u8, slot: Slot },
    /// Places the die showing `die` as `value` on the intern slot, then the next
    /// intern token on `slot`.
    Intern { die: u8, value: u8, slot: Slot },
    /// Spends a reroll token.
    SpendReroll,
    /// Rerolls these unplaced own dice (sorted faces, may be empty).
    Reroll { dice: Vec<u8> },
}

/// What the game waits for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    /// The player on turn places a die.
    Place,
    /// A reroll token was spent: seats choose their dice.
    Reroll,
    /// The game has ended.
    Over,
}

/// A die on the panel this round.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlacedDie {
    pub seat: PlayerId,
    pub slot: Slot,
    pub value: u8,
}

/// The engine speed of the landing round and the brakes it met.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Landing {
    pub speed: i8,
    /// [`Board::brake_marker`] when the second engine die was placed.
    pub brake: u8,
}

impl Landing {
    /// True if the plane can stop.
    pub fn speed_ok(&self) -> bool {
        self.brake > 0 && i16::from(self.speed) <= i16::from(self.brake)
    }
}

/// Why the team lost.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LossCause {
    /// The axis tilted too far.
    Spin,
    /// Advanced while a plane was on the current space.
    Collision,
    /// Advanced past the airport.
    Overshoot,
    /// The axis was not allowed by a space left or crossed.
    Turn,
    /// Reached the ground before the airport.
    Ground,
    /// An axis or engine slot stayed empty.
    MissingMandatory,
    LandingAxis,
    LandingPlanes,
    LandingGear,
    LandingFlaps,
    LandingSpeed,
    /// The kerosene ran out.
    FuelEmpty,
    /// Intern tokens were left at the end.
    InternUnfinished,
    /// The ice brakes were not finished at the end.
    IceBrakesUnfinished,
}

/// The result of a finished game.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum Outcome {
    Win,
    Loss {
        cause: LossCause,
        /// Round (from 1) in which the game was decided.
        round: u8,
        /// Human-readable description. With several failed landing conditions
        /// `cause` is the first one (planes, gear, flaps, axis, speed) and
        /// this names them all.
        detail: String,
    },
}

/// Everything on the table: all of it is public.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Board {
    /// Current altitude space (0-based round).
    pub round: usize,
    /// Position on the approach, counted from the start.
    pub position: usize,
    /// Planes per position.
    pub planes: Vec<u8>,
    /// `-2..=2` while flying; negative is tilted toward the pilot.
    pub axis: i8,
    /// Deployed landing gear.
    pub gear: [bool; 3],
    /// Number of deployed flaps.
    pub flaps: u8,
    /// Number of deployed brakes, or of finished ice brake columns.
    pub brakes: u8,
    pub coffee: u8,
    pub reroll_tokens: u8,
    /// Added to the engine speed: the value under the wind dial, 0 without it.
    pub wind: i8,
    /// Notch of the wind dial in [`WIND_DIAL`].
    pub wind_notch: u8,
    /// Modules in play.
    pub modules: Modules,
    /// Level of the kerosene gauge, if it is in play.
    pub kerosene: Option<i8>,
    /// Intern tokens left, in row order (see [`Board::intern_token`]).
    pub intern: Vec<u8>,
    /// Features of the scenario the game ignores.
    pub unsupported: Vec<Unsupported>,
    /// Dice placed this round, in order.
    pub placed: Vec<PlacedDie>,
    /// Seat that places next.
    pub turn: PlayerId,
    pub phase: Phase,
    /// Set in the landing round once both engine dice are placed.
    pub landing: Option<Landing>,
    pub outcome: Option<Outcome>,
}

impl Board {
    /// Highest speed that does not move the plane.
    pub fn blue_marker(&self) -> u8 {
        BLUE_START + self.gear.iter().filter(|&&deployed| deployed).count() as u8
    }

    /// Highest speed that moves the plane one space.
    pub fn orange_marker(&self) -> u8 {
        ORANGE_START + self.flaps
    }

    /// Highest landing speed the deployed brakes can stop (0: none).
    pub fn brake_marker(&self) -> u8 {
        let values: &[u8] = if self.modules.ice_brakes {
            &ICE_VALUES
        } else {
            &BRAKE_VALUES
        };
        match usize::from(self.brakes).min(values.len()) {
            0 => 0,
            n => values[n - 1],
        }
    }

    /// The intern token `seat` would take next.
    pub fn intern_token(&self, seat: PlayerId) -> Option<u8> {
        let token = if seat == PILOT {
            self.intern.first()
        } else {
            self.intern.last()
        };
        token.copied()
    }

    /// Spaces the plane advances at `speed` outside the landing round.
    pub fn advance_for(&self, speed: i8) -> usize {
        if i16::from(speed) <= i16::from(self.blue_marker()) {
            0
        } else if i16::from(speed) <= i16::from(self.orange_marker()) {
            1
        } else {
            2
        }
    }

    /// The die of `seat` on `slot` this round.
    pub fn die_on(&self, seat: PlayerId, slot: Slot) -> Option<u8> {
        self.placed
            .iter()
            .find(|d| d.seat == seat && d.slot == slot)
            .map(|d| d.value)
    }

    /// True if `seat` may put a die showing `value` on `slot` now. For
    /// [`Slot::Intern`] this is about the die only, not where the token can go.
    pub fn accepts(&self, seat: PlayerId, slot: Slot, value: u8) -> bool {
        if !(1..=6).contains(&value) {
            return false;
        }
        let used = |s: Slot| self.placed.iter().filter(|d| d.slot == s).count();
        let own = |s: Slot| {
            self.placed
                .iter()
                .filter(|d| d.seat == seat && d.slot == s)
                .count()
        };
        // Switch slots: right seat, free, value accepted, not ahead of order.
        let switch = |owner: PlayerId, values: &[u8]| {
            seat == owner && used(slot) == 0 && values.contains(&value)
        };
        match slot {
            Slot::Axis | Slot::Engines => own(slot) == 0,
            Slot::Radio => own(slot) < if seat == PILOT { 1 } else { 2 },
            Slot::Gear(i) => GEAR_VALUES
                .get(usize::from(i))
                .is_some_and(|v| switch(PILOT, v)),
            Slot::Flaps(i) => FLAP_VALUES
                .get(usize::from(i))
                .is_some_and(|v| i <= self.flaps && switch(COPILOT, v)),
            Slot::Brakes(i) => BRAKE_VALUES.get(usize::from(i)).is_some_and(|&v| {
                !self.modules.ice_brakes && i <= self.brakes && switch(PILOT, &[v])
            }),
            Slot::Concentration => used(slot) < CONCENTRATION_SLOTS,
            Slot::Kerosene => self.modules.has_kerosene_slot() && used(slot) == 0,
            Slot::Intern => own(slot) == 0 && self.intern_token(seat).is_some_and(|t| t != value),
            // Only the next column is open.
            Slot::IceTop(i) | Slot::IceBottom(i) => {
                self.modules.ice_brakes
                    && i == self.brakes
                    && (seat == PILOT || slot == Slot::IceBottom(i))
                    && used(slot) == 0
                    && ICE_VALUES.get(usize::from(i)) == Some(&value)
            }
        }
    }
}

/// What one seat knows.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct View {
    pub player: PlayerId,
    pub scenario: Arc<Scenario>,
    pub board: Board,
    /// Own unplaced dice, sorted.
    pub dice: Vec<u8>,
    /// Number of unplaced dice of the partner.
    pub partner_dice: usize,
}

/// Setup or move error.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CrewError {
    PlayerCount(usize),
    Scenario(ScenarioError),
    /// A feature the engine does not play yet.
    Unsupported(&'static str),
    /// The joint action does not match the acting seats or is illegal.
    IllegalAction,
}

impl Display for CrewError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CrewError::PlayerCount(n) => write!(f, "the game needs {SEATS} players, got {n}"),
            CrewError::Scenario(e) => e.fmt(f),
            CrewError::Unsupported(what) => write!(f, "unsupported: {what}"),
            CrewError::IllegalAction => write!(f, "illegal action"),
        }
    }
}

impl std::error::Error for CrewError {}

/// The full game state.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CrewLanding {
    scenario: Arc<Scenario>,
    board: Board,
    hands: [Vec<u8>; SEATS],
    rng: Rng,
}

fn roll(rng: &mut Rng) -> u8 {
    rng.below(6) as u8 + 1
}

fn roll_hand(rng: &mut Rng, count: usize) -> Vec<u8> {
    let mut dice: Vec<u8> = (0..count).map(|_| roll(rng)).collect();
    dice.sort_unstable();
    dice
}

/// All distinct sub-multisets of the sorted `dice`, the empty one first.
fn subsets(dice: &[u8]) -> Vec<Vec<u8>> {
    let mut out: Vec<Vec<u8>> = vec![Vec::new()];
    for mask in 1u32..1 << dice.len() {
        let subset: Vec<u8> = dice
            .iter()
            .enumerate()
            .filter(|(i, _)| mask & (1 << i) != 0)
            .map(|(_, &d)| d)
            .collect();
        if !out.contains(&subset) {
            out.push(subset);
        }
    }
    out
}

impl CrewLanding {
    pub fn scenario(&self) -> &Scenario {
        &self.scenario
    }

    pub fn board(&self) -> &Board {
        &self.board
    }

    /// Unplaced dice of `seat`, sorted. Hidden from the partner.
    pub fn dice(&self, seat: PlayerId) -> &[u8] {
        &self.hands[seat]
    }

    pub fn outcome(&self) -> Option<&Outcome> {
        self.board.outcome.as_ref()
    }

    /// Edits the table directly, to set up tests, puzzles and analyses. The
    /// rules do not check the result.
    pub fn board_mut(&mut self) -> &mut Board {
        &mut self.board
    }

    /// Replaces the unplaced dice of `seat`, to set up tests, puzzles and
    /// analyses.
    pub fn set_dice(&mut self, seat: PlayerId, dice: &[u8]) {
        self.hands[seat] = dice.to_vec();
        self.hands[seat].sort_unstable();
    }

    fn is_landing_round(&self) -> bool {
        self.board.round + 1 == self.scenario.rounds()
    }

    fn start_round(&mut self) {
        if self.scenario.altitude.spaces[self.board.round].reroll {
            self.board.reroll_tokens += 1;
        }
        self.roll_traffic();
        for hand in &mut self.hands {
            *hand = roll_hand(&mut self.rng, DICE_PER_SEAT);
        }
        self.board.placed.clear();
        self.board.turn = self.scenario.first_player(self.board.round);
        self.board.phase = Phase::Place;
    }

    /// One die per traffic icon of the current space; a die counts the current
    /// space as 1 and stops at the airport.
    fn roll_traffic(&mut self) {
        let position = self.board.position;
        for _ in 0..self.scenario.space(position).traffic_dice {
            let distance = usize::from(roll(&mut self.rng));
            let on_track: u32 = self.board.planes.iter().map(|&p| u32::from(p)).sum();
            if on_track < u32::from(PLANE_SUPPLY) {
                let target = (position + distance - 1).min(self.scenario.airport());
                self.board.planes[target] += 1;
            }
        }
    }

    fn finish(&mut self, outcome: Outcome) {
        self.board.outcome = Some(outcome);
        self.board.phase = Phase::Over;
    }

    fn lose(&mut self, cause: LossCause, detail: impl Into<String>) {
        self.finish(Outcome::Loss {
            cause,
            round: self.board.round as u8 + 1,
            detail: detail.into(),
        });
    }

    /// Takes the die showing `die` from the hand, paying the coffee to play it
    /// as `value`.
    fn take_die(&mut self, seat: PlayerId, die: u8, value: u8) {
        let hand = &mut self.hands[seat];
        let index = hand.iter().position(|&d| d == die).expect("die in hand");
        hand.remove(index);
        self.board.coffee -= die.abs_diff(value);
    }

    /// Puts a die or an intern token on the panel and resolves its slot.
    fn put_on(&mut self, seat: PlayerId, slot: Slot, value: u8) {
        self.board.placed.push(PlacedDie { seat, slot, value });

        match slot {
            Slot::Axis => self.resolve_axis(),
            Slot::Engines => self.resolve_engines(),
            Slot::Radio => {
                let target = self.board.position + usize::from(value) - 1;
                if let Some(planes) = self.board.planes.get_mut(target) {
                    *planes = planes.saturating_sub(1);
                }
            }
            Slot::Gear(i) => self.board.gear[usize::from(i)] = true,
            // Replaying a deployed switch changes nothing.
            Slot::Flaps(i) => self.board.flaps = self.board.flaps.max(i + 1),
            Slot::Brakes(i) => self.board.brakes = self.board.brakes.max(i + 1),
            Slot::Concentration => {
                self.board.coffee = (self.board.coffee + 1).min(MAX_COFFEE);
            }
            Slot::Kerosene => self.burn(value),
            Slot::Intern => {}
            Slot::IceTop(i) | Slot::IceBottom(i) => {
                let filled = |s: Slot| self.board.placed.iter().any(|d| d.slot == s);
                if filled(Slot::IceTop(i)) && filled(Slot::IceBottom(i)) {
                    self.board.brakes = i + 1;
                }
            }
        }
    }

    /// Hands the turn on after `seat` played, ending the round after the last die.
    fn pass_turn(&mut self, seat: PlayerId) {
        if self.board.phase == Phase::Over {
            return;
        }
        let partner = SEATS - 1 - seat;
        if !self.hands[partner].is_empty() {
            self.board.turn = partner;
        } else if self.hands[seat].is_empty() {
            self.end_round();
        }
    }

    /// Lowers the kerosene gauge; below 0 the game is lost.
    fn burn(&mut self, amount: u8) {
        let Some(level) = self.board.kerosene.as_mut() else {
            return;
        };
        *level = level.saturating_sub_unsigned(amount);
        if *level < 0 {
            self.lose(LossCause::FuelEmpty, "out of kerosene");
        }
    }

    /// Both values of a mandatory slot, pilot first.
    fn pair(&self, slot: Slot) -> Option<(u8, u8)> {
        Some((
            self.board.die_on(PILOT, slot)?,
            self.board.die_on(COPILOT, slot)?,
        ))
    }

    fn resolve_axis(&mut self) {
        let Some((pilot, copilot)) = self.pair(Slot::Axis) else {
            return;
        };
        // Tilts toward the higher die; the pilot side is negative.
        self.board.axis += copilot as i8 - pilot as i8;
        if self.board.axis.abs() >= SPIN_AXIS {
            let detail = format!(
                "axis {} (pilot {pilot}, copilot {copilot})",
                self.board.axis
            );
            return self.lose(LossCause::Spin, detail);
        }
        if self.board.modules.wind {
            self.board.wind_notch = turn_wind(self.board.wind_notch, self.board.axis);
            self.board.wind = WIND_DIAL[usize::from(self.board.wind_notch)];
        }
    }

    fn resolve_engines(&mut self) {
        let Some((pilot, copilot)) = self.pair(Slot::Engines) else {
            return;
        };
        let speed = (pilot + copilot) as i8 + self.board.wind;
        if self.board.modules.leak {
            self.burn(pilot.abs_diff(copilot) + 1);
            if self.board.phase == Phase::Over {
                return;
            }
        }
        if self.is_landing_round() {
            self.board.landing = Some(Landing {
                speed,
                brake: self.board.brake_marker(),
            });
            return;
        }
        let spaces = self.board.advance_for(speed);
        for _ in 0..spaces {
            let position = self.board.position;
            if position == self.scenario.airport() {
                let detail = format!("speed {speed} moved past the airport");
                return self.lose(LossCause::Overshoot, detail);
            }
            if self.board.planes[position] > 0 {
                let detail = format!("speed {speed} hit a plane at position {position}");
                return self.lose(LossCause::Collision, detail);
            }
            if !self.scenario.space(position).allows_axis(self.board.axis) {
                let detail = format!(
                    "axis {} not allowed leaving position {position}",
                    self.board.axis
                );
                return self.lose(LossCause::Turn, detail);
            }
            self.board.position += 1;
        }
    }

    fn end_round(&mut self) {
        let fuelled = self.board.placed.iter().any(|d| d.slot == Slot::Kerosene);
        if self.board.modules.has_kerosene_slot() && !fuelled {
            self.burn(KEROSENE_IDLE_BURN);
            if self.board.phase == Phase::Over {
                return;
            }
        }
        let filled = |slot| self.pair(slot).is_some();
        if !filled(Slot::Axis) || !filled(Slot::Engines) {
            return self.lose(
                LossCause::MissingMandatory,
                "an axis or engine slot stayed empty",
            );
        }
        if self.is_landing_round() {
            return self.land();
        }
        let next = self.board.round + 1;
        if next + 1 == self.scenario.rounds() && self.board.position != self.scenario.airport() {
            let left = self.scenario.airport() - self.board.position;
            return self.lose(
                LossCause::Ground,
                format!("touched down {left} spaces short of the airport"),
            );
        }
        self.board.round = next;
        self.start_round();
    }

    fn land(&mut self) {
        let board = &self.board;
        let failed: Vec<(LossCause, &str)> = [
            (
                board.planes.iter().all(|&p| p == 0),
                LossCause::LandingPlanes,
                "planes left on the approach",
            ),
            (
                board.gear.iter().all(|&g| g),
                LossCause::LandingGear,
                "landing gear not fully deployed",
            ),
            (
                usize::from(board.flaps) == FLAP_VALUES.len(),
                LossCause::LandingFlaps,
                "flaps not fully deployed",
            ),
            (board.axis == 0, LossCause::LandingAxis, "axis not level"),
            (
                board.intern.is_empty(),
                LossCause::InternUnfinished,
                "intern tokens left",
            ),
            (
                !board.modules.ice_brakes || usize::from(board.brakes) == ICE_VALUES.len(),
                LossCause::IceBrakesUnfinished,
                "ice brakes not finished",
            ),
            (
                board.landing.is_some_and(|l| l.speed_ok()),
                LossCause::LandingSpeed,
                "too fast for the brakes",
            ),
        ]
        .into_iter()
        .filter(|&(ok, ..)| !ok)
        .map(|(_, cause, text)| (cause, text))
        .collect();

        match failed.first() {
            None => self.finish(Outcome::Win),
            Some(&(cause, _)) => {
                let detail: Vec<&str> = failed.iter().map(|&(_, text)| text).collect();
                self.lose(cause, detail.join(", "));
            }
        }
    }
}

impl Game for CrewLanding {
    type Config = Scenario;
    type Action = Action;
    type View = View;
    type Error = CrewError;

    fn new_game(config: &Scenario, num_players: usize, seed: u64) -> Result<Self, CrewError> {
        if num_players != SEATS {
            return Err(CrewError::PlayerCount(num_players));
        }
        config.validate().map_err(CrewError::Scenario)?;
        if config.approach.take_off || config.altitude.take_off {
            return Err(CrewError::Unsupported("take-off scenarios"));
        }
        let planes = config.approach.spaces.iter().rev().map(|s| s.planes);
        let modules = config.modules();
        let mut rng = Rng::seed_from_u64(seed);
        let mut intern = Vec::new();
        if modules.intern {
            intern = INTERN_TOKENS.to_vec();
            rng.shuffle(&mut intern);
        }
        let wind = if modules.wind { WIND_DIAL[0] } else { 0 };
        let mut game = CrewLanding {
            board: Board {
                round: 0,
                position: 0,
                planes: planes.collect(),
                axis: 0,
                gear: [false; 3],
                flaps: 0,
                brakes: 0,
                coffee: 0,
                reroll_tokens: 0,
                wind,
                wind_notch: 0,
                modules,
                kerosene: modules.has_gauge().then_some(KEROSENE_START),
                intern,
                unsupported: config.unsupported(),
                placed: Vec::new(),
                turn: PILOT,
                phase: Phase::Place,
                landing: None,
                outcome: None,
            },
            scenario: Arc::new(config.clone()),
            hands: Default::default(),
            rng,
        };
        game.start_round();
        Ok(game)
    }

    fn num_players(&self) -> usize {
        SEATS
    }

    fn to_act(&self) -> Vec<PlayerId> {
        match self.board.phase {
            Phase::Place => vec![self.board.turn],
            Phase::Reroll => (0..SEATS).filter(|&s| !self.hands[s].is_empty()).collect(),
            Phase::Over => Vec::new(),
        }
    }

    fn legal_actions(&self, player: PlayerId) -> Vec<Action> {
        if !self.to_act().contains(&player) {
            return Vec::new();
        }
        let hand = &self.hands[player];
        if self.board.phase == Phase::Reroll {
            return subsets(hand)
                .into_iter()
                .map(|dice| Action::Reroll { dice })
                .collect();
        }
        let mut actions = Vec::new();
        for (i, &die) in hand.iter().enumerate() {
            // The hand is sorted: equal faces give the same actions.
            if i > 0 && hand[i - 1] == die {
                continue;
            }
            for value in 1..=6 {
                if die.abs_diff(value) > self.board.coffee {
                    continue;
                }
                for slot in Slot::ALL {
                    if slot != Slot::Intern && self.board.accepts(player, slot, value) {
                        actions.push(Action::Place { die, value, slot });
                    }
                }
                if !self.board.accepts(player, Slot::Intern, value) {
                    continue;
                }
                let Some(token) = self.board.intern_token(player) else {
                    continue;
                };
                for slot in Slot::ALL {
                    if !matches!(slot, Slot::Intern | Slot::Concentration)
                        && self.board.accepts(player, slot, token)
                    {
                        actions.push(Action::Intern { die, value, slot });
                    }
                }
            }
        }
        if self.board.reroll_tokens > 0 {
            actions.push(Action::SpendReroll);
        }
        actions
    }

    fn apply(&mut self, joint: &[(PlayerId, Action)]) -> Result<(), CrewError> {
        let acting = self.to_act();
        let legal = !acting.is_empty()
            && joint.iter().map(|(p, _)| *p).eq(acting.iter().copied())
            && joint
                .iter()
                .all(|(p, a)| self.legal_actions(*p).contains(a));
        if !legal {
            return Err(CrewError::IllegalAction);
        }
        for (seat, action) in joint {
            match action {
                Action::Place { die, value, slot } => {
                    self.take_die(*seat, *die, *value);
                    self.put_on(*seat, *slot, *value);
                    self.pass_turn(*seat);
                }
                Action::Intern { die, value, slot } => {
                    let token = self.board.intern_token(*seat).expect("intern token");
                    self.take_die(*seat, *die, *value);
                    self.put_on(*seat, Slot::Intern, *value);
                    let end = if *seat == PILOT {
                        0
                    } else {
                        self.board.intern.len() - 1
                    };
                    self.board.intern.remove(end);
                    self.put_on(*seat, *slot, token);
                    self.pass_turn(*seat);
                }
                Action::SpendReroll => {
                    self.board.reroll_tokens -= 1;
                    self.board.phase = Phase::Reroll;
                }
                Action::Reroll { dice } => {
                    let hand = &mut self.hands[*seat];
                    for die in dice {
                        let index = hand.iter().position(|d| d == die).expect("die in hand");
                        hand.remove(index);
                    }
                    hand.extend(roll_hand(&mut self.rng, dice.len()));
                    hand.sort_unstable();
                    self.board.phase = Phase::Place;
                }
            }
        }
        Ok(())
    }

    fn view(&self, player: PlayerId) -> View {
        View {
            player,
            scenario: Arc::clone(&self.scenario),
            board: self.board.clone(),
            dice: self.hands[player].clone(),
            partner_dice: self.hands[SEATS - 1 - player].len(),
        }
    }

    /// Cooperative: 1 for both seats on a win.
    fn scores(&self) -> Vec<i32> {
        vec![i32::from(self.outcome() == Some(&Outcome::Win)); SEATS]
    }

    fn determinize(view: &View, rng: &mut Rng) -> Self {
        let mut hands: [Vec<u8>; SEATS] = Default::default();
        hands[view.player] = view.dice.clone();
        hands[SEATS - 1 - view.player] = roll_hand(rng, view.partner_dice);
        CrewLanding {
            scenario: Arc::clone(&view.scenario),
            board: view.board.clone(),
            hands,
            rng: rng.fork(),
        }
    }
}
