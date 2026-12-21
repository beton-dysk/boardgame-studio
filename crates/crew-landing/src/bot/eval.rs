//! How good a table looks: an estimate of the team's chance to win.
//!
//! - At a round boundary, and at the projected end of the current round, the
//!   approach is scored by a logistic function of hand-picked features.
//! - Within a round the two mandatory pairs (axis, engines) that are still open
//!   are resolved from what is known of each hand: a known hand (or a placed
//!   die) offers its values, a hidden hand of `n` dice is `n` uniform dice and
//!   both sides are assumed to choose well.
//! - The landing round is the product of the chances of each landing condition.
//!
//! The evaluation only reads [`Board`] and [`Scenario`]; a hidden hand is
//! never looked at.

use crate::game::{Board, Outcome, PlacedDie, Slot, COPILOT, DICE_PER_SEAT, PILOT, SEATS};
use crate::modules::ICE_VALUES;
use crate::scenario::Scenario;

/// What the evaluating side knows of a hand.
#[derive(Clone, Copy, Debug)]
pub enum Hand<'a> {
    /// The unplaced dice.
    Known(&'a [u8]),
    /// Only their number.
    Unknown(usize),
}

impl Hand<'_> {
    fn len(&self) -> usize {
        match self {
            Hand::Known(dice) => dice.len(),
            Hand::Unknown(n) => *n,
        }
    }
}

const FRESH: [Hand<'static>; SEATS] = [Hand::Unknown(DICE_PER_SEAT); SEATS];

/// Number of features of [`approach_value`].
pub const FEATURES: usize = 26;

/// Weights of the approach features, tuned by self-play (cross-entropy method
/// on the win rate) over several approaches.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Weights(pub [f64; FEATURES]);

impl Default for Weights {
    fn default() -> Self {
        Weights([
            2.0,  // bias
            -2.0, // missing gear per round left
            -2.0, // ... squared
            -2.0, // missing flaps per round left
            -2.0, // ... squared
            -1.5, // no brake, per round left
            -1.0, // missing brakes per round left
            -1.0, // planes per round left
            -0.8, // planes on the current space
            -0.5, // planes one ahead
            -0.3, // planes two ahead
            -0.2, // planes by closeness
            -0.3, // traffic dice ahead per round left
            -0.2, // tilt
            -0.5, // tilt of 2
            -0.5, // tilt per round left
            -1.0, // tilt the next turns do not allow
            0.2,  // coffee
            0.4,  // reroll tokens
            -0.8, // spaces that need a double advance
            -0.8, // ... squared, per round left
            -0.1, // rounds to wait at or before the airport
            -0.1, // gear deployed while behind
            -0.3, // holding at the airport
            0.3,  // ... made easier by the gear
            -0.1, // flaps deployed while behind
        ])
    }
}

/// Die values as a set: bit `v - 1`.
type Values = u8;

fn values_within(die: u8, coffee: u8) -> Values {
    let low = die.saturating_sub(coffee).max(1);
    let high = (die + coffee).min(6);
    (low..=high).fold(0, |set, v| set | 1 << (v - 1))
}

fn iter(values: Values) -> impl Iterator<Item = u8> {
    (1..=6).filter(move |v| values & (1 << (v - 1)) != 0)
}

/// One side of a mandatory pair.
#[derive(Clone, Copy)]
enum Side {
    /// Picks any of these values.
    Choice(Values),
    /// Picks the best of `n` hidden dice.
    Hidden(usize),
}

fn side(board: &Board, placed: &[PlacedDie], seat: usize, slot: Slot, hand: Hand) -> Side {
    if let Some(die) = placed.iter().find(|d| d.seat == seat && d.slot == slot) {
        return Side::Choice(1 << (die.value - 1));
    }
    match hand {
        Hand::Known(dice) => Side::Choice(
            dice.iter()
                .fold(0, |set, &d| set | values_within(d, board.coffee)),
        ),
        Hand::Unknown(n) => Side::Hidden(n),
    }
}

/// Cost of a pair that loses the game.
const LOST: f64 = 100.0;

/// Probability of each outcome `0..N` of a pair when both sides keep `cost`
/// low. `outcome(pilot, copilot)` is `None` for a lost game, so the
/// probabilities sum to less than 1 by the chance of losing.
fn pair<const N: usize>(
    pilot: Side,
    copilot: Side,
    coffee: u8,
    outcome: impl Fn(u8, u8) -> Option<usize>,
    cost: &[f64; N],
) -> [f64; N] {
    let cost_of = |o: Option<usize>| o.map_or(LOST, |o| cost[o]);
    let mut out = [0.0; N];
    match (pilot, copilot) {
        (Side::Choice(p), Side::Choice(c)) => {
            let best = iter(p)
                .flat_map(|p| iter(c).map(move |c| (p, c)))
                .map(|(p, c)| outcome(p, c))
                .min_by(|a, b| cost_of(*a).total_cmp(&cost_of(*b)));
            if let Some(o) = best.flatten() {
                out[o] = 1.0;
            }
        }
        (Side::Choice(own), Side::Hidden(n)) => {
            out = against_hidden(own, n, coffee, &outcome, cost);
        }
        (Side::Hidden(n), Side::Choice(own)) => {
            out = against_hidden(own, n, coffee, &|c, p| outcome(p, c), cost);
        }
        (Side::Hidden(_), Side::Hidden(n)) => {
            for v in 1..=6 {
                let one = against_hidden(1 << (v - 1), n, coffee, &outcome, cost);
                for (total, p) in out.iter_mut().zip(one) {
                    *total += p / 6.0;
                }
            }
        }
    }
    out
}

/// The known side commits to the value with the lowest expected cost, the
/// hidden side answers with its best die.
fn against_hidden<const N: usize>(
    own: Values,
    dice: usize,
    coffee: u8,
    outcome: &impl Fn(u8, u8) -> Option<usize>,
    cost: &[f64; N],
) -> [f64; N] {
    let cost_of = |o: Option<usize>| o.map_or(LOST, |o| cost[o]);
    let mut best = (f64::INFINITY, [0.0; N]);
    if dice == 0 {
        return best.1;
    }
    // Chance that the best of `dice` rolls is the i-th best face.
    let mut chance = [0.0; 6];
    for (i, c) in chance.iter_mut().enumerate() {
        let at_least = |from: usize| ((6 - from) as f64 / 6.0).powi(dice as i32);
        *c = at_least(i) - at_least(i + 1);
    }
    for v in iter(own) {
        let mut faces: [(f64, Option<usize>); 6] = [(LOST, None); 6];
        for (face, entry) in (1..=6).zip(faces.iter_mut()) {
            for w in iter(values_within(face, coffee)) {
                let o = outcome(v, w);
                if cost_of(o) < entry.0 {
                    *entry = (cost_of(o), o);
                }
            }
        }
        faces.sort_by(|a, b| a.0.total_cmp(&b.0));
        let expected: f64 = faces.iter().zip(chance).map(|((c, _), p)| c * p).sum();
        if expected < best.0 {
            let mut out = [0.0; N];
            for ((_, o), p) in faces.iter().zip(chance) {
                if let Some(o) = *o {
                    out[o] += p;
                }
            }
            best = (expected, out);
        }
    }
    best.1
}

/// How far the axis is from a value the space lets it leave with.
fn turn_gap(scenario: &Scenario, position: usize, axis: i8) -> u8 {
    let space = scenario.space(position);
    (-2..=2i8)
        .filter(|&a| space.allows_axis(a))
        .map(|a| a.abs_diff(axis))
        .min()
        .unwrap_or(0)
}

/// Estimated win chance with the plane at `position` and `rounds_left` rounds
/// still to play, the landing round included.
fn approach_value(
    scenario: &Scenario,
    board: &Board,
    position: usize,
    axis: i8,
    rounds_left: usize,
    w: &Weights,
) -> f64 {
    let airport = scenario.airport();
    let distance = airport - position;
    let approaches = rounds_left.saturating_sub(1);
    if distance > 2 * approaches {
        return 0.0;
    }
    if approaches == 0 {
        return landing_value(scenario, board, &[], position, axis, FRESH);
    }

    let r = rounds_left as f64;
    let gear = board.gear.iter().filter(|&&g| g).count() as f64;
    let flaps = f64::from(board.flaps);
    let brakes = f64::from(board.brakes);
    let gear_missing = (3.0 - gear) / r;
    let flaps_missing = (4.0 - flaps).max(0.0) / r;
    let mut planes = 0.0;
    let mut near = [0.0; 3];
    let mut close = 0.0;
    let mut traffic = 0.0;
    for (ahead, &planes_here) in board.planes[position..=airport].iter().enumerate() {
        let q = position + ahead;
        let n = f64::from(planes_here);
        planes += n;
        close += n / (ahead + 1) as f64;
        if ahead < near.len() {
            near[ahead] = n;
        }
        if ahead > 0 {
            traffic += f64::from(scenario.space(q).traffic_dice);
        }
    }
    let tilt = f64::from(axis.unsigned_abs());
    let gaps: f64 = [1.0, 0.5, 0.25]
        .iter()
        .enumerate()
        .take(distance)
        .map(|(i, weight)| weight * f64::from(turn_gap(scenario, position + i, axis)))
        .sum();
    let overdue = distance.saturating_sub(approaches) as f64;
    let waiting = approaches.saturating_sub(distance) as f64;
    let holding = f64::from(u8::from(distance == 0));

    let features: [f64; FEATURES] = [
        1.0,
        gear_missing,
        gear_missing * gear_missing,
        flaps_missing,
        flaps_missing * flaps_missing,
        f64::from(u8::from(board.brakes == 0)) / r,
        (3.0 - brakes).max(0.0) / r,
        planes / r,
        near[0],
        near[1],
        near[2],
        close,
        traffic / r,
        tilt,
        f64::from(u8::from(axis.unsigned_abs() == 2)),
        tilt / r,
        gaps,
        f64::from(board.coffee),
        f64::from(board.reroll_tokens),
        overdue,
        overdue * overdue / approaches as f64,
        waiting,
        gear * overdue,
        holding,
        holding * gear,
        flaps * overdue,
    ];
    let score: f64 = features.iter().zip(w.0).map(|(f, w)| f * w).sum();
    1.0 / (1.0 + (-score).exp())
}

/// Chance that at least one of the hand's dice can show a value of `wanted`.
fn can_show(hand: Hand, coffee: u8, wanted: Values) -> f64 {
    match hand {
        Hand::Known(dice) => {
            let any = dice.iter().any(|&d| values_within(d, coffee) & wanted != 0);
            f64::from(u8::from(any))
        }
        Hand::Unknown(n) => {
            let faces = (1..=6)
                .filter(|&d| values_within(d, coffee) & wanted != 0)
                .count();
            1.0 - (1.0 - faces as f64 / 6.0).powi(n as i32)
        }
    }
}

/// Values `seat` may put on `slot`.
fn accepted(board: &Board, seat: usize, slot: Slot) -> Values {
    (1..=6)
        .filter(|&v| board.accepts(seat, slot, v))
        .fold(0, |set, v| set | 1 << (v - 1))
}

/// Chance to win in the landing round: the product of the chances of each
/// condition, treated as independent.
fn landing_value(
    scenario: &Scenario,
    board: &Board,
    placed: &[PlacedDie],
    position: usize,
    axis: i8,
    hands: [Hand; SEATS],
) -> f64 {
    let coffee = board.coffee;
    // Dice left after the open mandatory slots.
    let mut free = [0usize; SEATS];
    for seat in [PILOT, COPILOT] {
        let open = [Slot::Axis, Slot::Engines]
            .iter()
            .filter(|&&slot| !placed.iter().any(|d| d.seat == seat && d.slot == slot))
            .count();
        match hands[seat].len().checked_sub(open) {
            Some(n) => free[seat] = n,
            None => return 0.0,
        }
    }
    let gear: Vec<u8> = (0..3).filter(|&i| !board.gear[usize::from(i)]).collect();
    let flaps = 4u8.saturating_sub(board.flaps);
    let planes: usize = (position..=scenario.airport())
        .map(|q| usize::from(board.planes[q]))
        .sum();
    let radios = |seat: usize| {
        let used = placed
            .iter()
            .filter(|d| d.seat == seat && d.slot == Slot::Radio)
            .count();
        (if seat == PILOT { 1usize } else { 2 })
            .saturating_sub(used)
            .min(free[seat])
    };
    let pilot_radio = radios(PILOT);
    let copilot_radio = radios(COPILOT);
    // Ice brakes: every open column still needs two dice of its exact value.
    let ice = if board.modules.ice_brakes {
        ice_columns_open(board)
    } else {
        0
    };
    if gear.len() > free[PILOT]
        || usize::from(flaps) > free[COPILOT]
        || planes > pilot_radio + copilot_radio
        || planes + gear.len() + usize::from(flaps) + 2 * ice > free[PILOT] + free[COPILOT]
    {
        return 0.0;
    }

    let mut chance = 1.0;
    // In the landing round every plane is on the airport: radio value 1.
    if planes > 0 {
        let pilot = if pilot_radio > 0 {
            can_show(hands[PILOT], coffee, 1)
        } else {
            0.0
        };
        let copilot = if copilot_radio > 0 {
            can_show(hands[COPILOT], coffee, 1)
        } else {
            0.0
        };
        chance *= (1.0 - (1.0 - pilot) * (1.0 - copilot)).powi(planes as i32);
    }
    for &i in &gear {
        chance *= can_show(hands[PILOT], coffee, accepted(board, PILOT, Slot::Gear(i)));
    }
    if flaps > 0 {
        let mut probe = board.clone();
        probe.placed.clear();
        for i in board.flaps..4 {
            probe.flaps = i;
            let wanted = accepted(&probe, COPILOT, Slot::Flaps(i));
            chance *= can_show(hands[COPILOT], coffee, wanted);
        }
    }
    for column in board.brakes..4 {
        if !board.modules.ice_brakes {
            break;
        }
        let value = ICE_VALUES[usize::from(column)];
        let wanted: Values = 1 << (value - 1);
        let top = can_show(hands[PILOT], coffee, wanted);
        let bottom =
            can_show(hands[PILOT], coffee, wanted).max(can_show(hands[COPILOT], coffee, wanted));
        // A column half filled by the dice already placed is worth more.
        let started = placed
            .iter()
            .any(|d| matches!(d.slot, Slot::IceTop(i) | Slot::IceBottom(i) if i == column));
        chance *= if started {
            top.max(bottom)
        } else {
            top * bottom
        };
    }
    if chance == 0.0 {
        return 0.0;
    }

    if !(placed.iter().filter(|d| d.slot == Slot::Axis).count() == SEATS) {
        let level = pair::<1>(
            side(board, placed, PILOT, Slot::Axis, hands[PILOT]),
            side(board, placed, COPILOT, Slot::Axis, hands[COPILOT]),
            coffee,
            |p, c| (axis + c as i8 - p as i8 == 0).then_some(0),
            &[0.0],
        );
        chance *= level[0];
    } else if axis != 0 {
        return 0.0;
    }

    if let Some(landing) = board.landing.filter(|_| !placed.is_empty()) {
        return if landing.speed_ok() { chance } else { 0.0 };
    }
    let slow_enough = |brake: u8| {
        pair::<1>(
            side(board, placed, PILOT, Slot::Engines, hands[PILOT]),
            side(board, placed, COPILOT, Slot::Engines, hands[COPILOT]),
            coffee,
            |p, c| (i16::from(p + c) + i16::from(board.wind) <= i16::from(brake)).then_some(0),
            &[0.0],
        )[0]
    };
    // Unfinished ice columns are finished before the engines, so the marker
    // that counts is the last one.
    let mut speed = slow_enough(if ice > 0 {
        ICE_VALUES[ICE_VALUES.len() - 1]
    } else {
        board.brake_marker()
    });
    // The pilot may still deploy the next brake first.
    if !board.modules.ice_brakes && board.brakes < 3 && free[PILOT] > gear.len() {
        let mut next = board.clone();
        next.brakes += 1;
        next.placed.clear();
        let wanted = accepted(&next, PILOT, Slot::Brakes(board.brakes));
        speed =
            speed.max(can_show(hands[PILOT], coffee, wanted) * slow_enough(next.brake_marker()));
    }
    chance * speed
}

/// Ice brake columns that are not finished yet.
fn ice_columns_open(board: &Board) -> usize {
    usize::from(4u8.saturating_sub(board.brakes))
}

/// Kerosene burnt per round by a crew that watches the gauge: the die put on
/// the kerosene slot is a low one.
const FUEL_BURN: f64 = 2.0;
/// The same with the leak, where the engine dice decide the burn.
const LEAK_BURN: f64 = 2.4;
/// What a round without a die on the kerosene slot is assumed to burn while it
/// is still open (the idle burn is 6).
const FUEL_PENDING: f64 = 4.0;

/// How much the advanced modules cut the chance of the plain approach: the
/// kerosene that is left against the rounds to come, the intern tokens against
/// the dice that can place them, the ice columns against the rounds left.
fn module_factor(scenario: &Scenario, board: &Board) -> f64 {
    let m = &board.modules;
    if !(m.has_gauge() || m.intern || m.ice_brakes) {
        return 1.0;
    }
    let rounds = scenario.rounds();
    // Rounds not yet started, the one in progress excluded.
    let between = board.placed.is_empty();
    let after = rounds.saturating_sub(board.round + 1) as f64;
    let mut factor = 1.0;
    if let Some(level) = board.kerosene {
        let fuelled = board.placed.iter().any(|d| d.slot == Slot::Kerosene);
        let engines = board.die_on(PILOT, Slot::Engines).is_some()
            && board.die_on(COPILOT, Slot::Engines).is_some();
        let (per_round, this_round) = if m.leak {
            (LEAK_BURN, if engines { 0.0 } else { LEAK_BURN })
        } else if fuelled {
            (FUEL_BURN, 0.0)
        } else if between {
            (FUEL_BURN, FUEL_BURN)
        } else {
            (FUEL_BURN, FUEL_PENDING)
        };
        let slack = f64::from(level) - per_round * after - this_round;
        factor *= ((slack + 4.0) / 8.0).clamp(0.0, 1.0);
    }
    if m.intern {
        let tokens = board.intern.len() as f64;
        // Two tokens a round at most, one per seat.
        let rounds_left = rounds.saturating_sub(board.round) as f64;
        let slack = 2.0 * rounds_left - tokens;
        factor *= (0.6 + 0.2 * slack).clamp(0.0, 1.0);
    }
    if m.ice_brakes {
        // The ice columns are finished left to right with dice of an exact
        // value: about one per round at best.
        let open = ice_columns_open(board) as f64;
        let half = f64::from(u8::from(
            board
                .placed
                .iter()
                .any(|d| matches!(d.slot, Slot::IceTop(_) | Slot::IceBottom(_))),
        ));
        let rounds_left = rounds.saturating_sub(board.round) as f64;
        let open = (open - 0.5 * half).max(0.0);
        factor *= (rounds_left / (1.7 * open + 0.01)).clamp(0.0, 1.0) * (1.0 - 0.04 * open);
    }
    factor
}

/// Estimated chance of winning from `board`. Between rounds (no die placed)
/// the hands are ignored.
pub fn evaluate(scenario: &Scenario, board: &Board, hands: [Hand; SEATS], w: &Weights) -> f64 {
    let base = evaluate_plain(scenario, board, hands, w);
    if base == 0.0 || board.outcome.is_some() {
        return base;
    }
    base * module_factor(scenario, board)
}

fn evaluate_plain(scenario: &Scenario, board: &Board, hands: [Hand; SEATS], w: &Weights) -> f64 {
    match &board.outcome {
        Some(Outcome::Win) => return 1.0,
        Some(_) => return 0.0,
        None => {}
    }
    let position = board.position;
    let rounds = scenario.rounds();
    if board.placed.is_empty() {
        let rounds_left = rounds - board.round;
        return if rounds_left == 1 {
            landing_value(scenario, board, &[], position, board.axis, FRESH)
        } else {
            approach_value(scenario, board, position, board.axis, rounds_left, w)
        };
    }
    let placed = &board.placed;
    if board.round + 1 == rounds {
        return landing_value(scenario, board, placed, position, board.axis, hands);
    }

    for seat in [PILOT, COPILOT] {
        let open = [Slot::Axis, Slot::Engines]
            .iter()
            .filter(|&&slot| board.die_on(seat, slot).is_none())
            .count();
        if hands[seat].len() < open {
            return 0.0;
        }
    }
    let rounds_left = rounds - board.round - 1;
    let done = |slot| board.die_on(PILOT, slot).is_some() && board.die_on(COPILOT, slot).is_some();

    let mut axes = [0.0; 5];
    if done(Slot::Axis) {
        axes[(board.axis + 2) as usize] = 1.0;
    } else {
        let cost: [f64; 5] = std::array::from_fn(|i| {
            let axis = i as i8 - 2;
            f64::from(axis.unsigned_abs()) + f64::from(turn_gap(scenario, position, axis))
        });
        axes = pair(
            side(board, placed, PILOT, Slot::Axis, hands[PILOT]),
            side(board, placed, COPILOT, Slot::Axis, hands[COPILOT]),
            board.coffee,
            |p, c| {
                let axis = board.axis + c as i8 - p as i8;
                (-2..=2).contains(&axis).then_some((axis + 2) as usize)
            },
            &cost,
        );
    }

    // May the plane move `spaces` with this axis?
    let clear = |spaces: usize, axis: i8| {
        (position..position + spaces).all(|q| {
            q < scenario.airport() && board.planes[q] == 0 && scenario.space(q).allows_axis(axis)
        })
    };
    let value = |spaces: usize, axis: i8| {
        approach_value(scenario, board, position + spaces, axis, rounds_left, w)
    };

    let engines_done = done(Slot::Engines);
    let mut moves = [1.0, 0.0, 0.0];
    if !engines_done {
        let likely = (0..5)
            .max_by(|&a, &b| axes[a].total_cmp(&axes[b]))
            .map_or(0, |i| i as i8 - 2);
        let cost: [f64; 3] = std::array::from_fn(|spaces| {
            if clear(spaces, likely) {
                1.0 - value(spaces, likely)
            } else {
                LOST
            }
        });
        moves = pair(
            side(board, placed, PILOT, Slot::Engines, hands[PILOT]),
            side(board, placed, COPILOT, Slot::Engines, hands[COPILOT]),
            board.coffee,
            |p, c| {
                let speed = (p + c) as i8 + board.wind;
                let spaces = board.advance_for(speed);
                clear(spaces, likely).then_some(spaces)
            },
            &cost,
        );
    }

    let mut total = 0.0;
    for (i, &axis_chance) in axes.iter().enumerate() {
        if axis_chance == 0.0 {
            continue;
        }
        let axis = i as i8 - 2;
        for (spaces, &move_chance) in moves.iter().enumerate() {
            if move_chance > 0.0 && (engines_done || clear(spaces, axis)) {
                total += axis_chance * move_chance * value(spaces, axis);
            }
        }
    }
    total
}
