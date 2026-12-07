//! Bots for Wire Co-op through the engine [`Agent`] interface.
//!
//! [`DeductionAgent`] only uses its [`View`]:
//!
//! 0. **setup mark**: it marks the own wire whose value the most *unseen*
//!    copies are left of (copies minus the ones it holds itself): those are
//!    the copies its teammates hold, so the token lets them cut with a sure
//!    guess at once. Ties go to the middle of the value range, where a known
//!    wire narrows the sorted neighbours of a stand the most,
//! 1. a solo cut is free progress, so it is taken first,
//! 2. a mission with `communication` lets it announce a wire once: a
//!    game-ending wire first (so nobody points at it), else the wire whose
//!    type the others are most likely to hold,
//! 3. constraint propagation ([`Knowledge`]) gives every face-down wire the
//!    set of types it can still be; a guess that the sets prove right is
//!    taken at once,
//! 4. otherwise it draws determinizations (full fills consistent with
//!    sorted stands, cuts, tokens, copy counts, public claims, the token pool
//!    and the facts of equipment) and guesses the pair (wire, type it holds)
//!    with the highest estimated chance, keeping away from wires that might
//!    be game-ending. Of several own wires of the named type it names a
//!    face-down one (the cut then reveals new information),
//! 5. **equipment and helpers** by a simple value heuristic: when the best
//!    guess has a chance below the threshold ([`DEFAULT_USE_THRESHOLD`]), it
//!    spends a card. It prefers `peek`, then `reveal_parity`, then `compare`
//!    (all free, at most one per turn, aimed at the wires it is most likely
//!    to hit), then the better of `double_guess` and the helper's **double
//!    detector** if that raises the chance. `absorb_failure` works by itself.
//!    The bot never uses `swap_wires`: a blind swap has no value estimate.
//!
//! The uniform [`RandomAgent`] of the engine is the baseline.
//!
//! A mission with a [`Goal`] takes another path with the same deductions (the
//! bot without a goal is unchanged). Proven cuts and solo cuts are ranked by
//! how much they serve the goal, and unproven guesses weigh that against the
//! chance to hit and the risk of a game-ending or mined wire:
//!
//! - `red_hunt`: a proven game-ending wire is declared at once; an unproven
//!   one only when it is very likely or safer than guessing,
//! - `streak`: extends the streak, and prefers a likely extension over a
//!   proven cut that would break it,
//! - `vip` cuts wires of the chosen seat first, `core` keeps them for later,
//! - `minefields`: stays away from likely mines and announces own mined wires,
//! - `collector`: cuts values that have no pair yet.
//!
//! The turn rules and events add moves around the same decisions (without
//! them the bot is unchanged): it uses a free token like an announcement and a
//! free guess when it cannot end the game; it takes the die when the guess is
//! at least [`DIE_TAKE`] likely (any safe chance as the last seat asked); it
//! doubles a guess that is almost sure when a life can come back; as the
//! holder of the bomb it solo-cuts or passes.

pub use engine::RandomAgent;

use crate::game::{is_mined, Action, Goal, SlotRef, SlotState, View, WireCoop, WireId};
use crate::knowledge::{Knowledge, SlotKnowledge, THINNING};
use engine::{Agent, Rng};
use std::collections::BTreeMap;

/// Determinizations drawn per decision by default.
pub const DEFAULT_SAMPLES: usize = 64;
/// Equipment is used when the best guess is right with a lower chance.
pub const DEFAULT_USE_THRESHOLD: f64 = 0.5;
/// How much a possible game-ending wire counts against a guess.
const HAZARD_WEIGHT: f64 = 3.0;
/// Fills drawn per accepted sample at most, when facts reject some.
const REJECTION_FACTOR: usize = 8;
/// How much a possible mine counts against a guess (it costs 2 failures).
const MINE_WEIGHT: f64 = 2.0;
/// Chance that a declaration needs when a wrong one loses the game.
const DECLARE_STRICT: f64 = 0.95;
/// Chance that a declaration needs when a wrong one costs 2 failures.
const DECLARE_FORGIVING: f64 = 0.7;
/// A wire that may be mined or end the game gets no double guess or detector
/// above this chance.
const MINE_LIMIT: f64 = 0.15;
/// [`HAZARD_WEIGHT`] of the goal `red_hunt`.
const RED_HUNT_WEIGHT: f64 = 6.0;
/// Score from which the bot takes the die although others are still asked.
pub const DIE_TAKE: f64 = 0.5;
/// Chance from which an unproven guess is doubled.
const BET_CHANCE: f64 = 0.8;
/// Highest risk of a game-ending wire for a free guess.
const FREE_HAZARD_LIMIT: f64 = 0.02;

/// Deduction bot: constraint propagation plus sampled probabilities.
#[derive(Clone, Debug)]
pub struct DeductionAgent {
    rng: Rng,
    samples: usize,
    threshold: f64,
    /// Turn in which a free equipment action was taken last.
    free_turn: Option<u32>,
}

/// The type of an own wire (own stands are fully visible).
fn own_wire(view: &View, r: SlotRef) -> WireId {
    view.stands[r.stand][r.slot]
        .wire
        .expect("the bot sees its own wires")
}

/// Which own wire to name among equals: face-down first (cutting it reveals
/// new information), then the lowest place.
fn own_rank(view: &View, r: SlotRef) -> (bool, SlotRef) {
    (view.stands[r.stand][r.slot].state != SlotState::Hidden, r)
}

impl DeductionAgent {
    pub fn new(seed: u64) -> Self {
        Self::with_samples(seed, DEFAULT_SAMPLES)
    }

    /// A bot that draws `samples` determinizations per decision.
    pub fn with_samples(seed: u64, samples: usize) -> Self {
        DeductionAgent {
            rng: Rng::seed_from_u64(seed),
            samples: samples.max(1),
            threshold: DEFAULT_USE_THRESHOLD,
            free_turn: None,
        }
    }

    /// The same bot with another equipment threshold: it uses a card when its
    /// best guess has a lower chance (0 never uses cards, 1 always does).
    pub fn with_threshold(mut self, threshold: f64) -> Self {
        self.threshold = threshold;
        self
    }

    fn random(&mut self, legal: &[Action]) -> Action {
        *self.rng.choose(legal).expect("no legal action")
    }

    /// The setup mark to make: see the module docs.
    fn mark(&mut self, view: &View, legal: &[Action]) -> Action {
        let mid = (view.wires.len() as f64 - 1.0) / 2.0;
        let mut best: Option<(f64, Action)> = None;
        for &action in legal {
            let Action::Mark { own } = action else {
                continue;
            };
            let w = own_wire(view, own);
            let held = view
                .stands
                .iter()
                .enumerate()
                .filter(|(st, _)| view.is_own(*st))
                .flat_map(|(_, row)| row)
                .filter(|s| s.wire == Some(w))
                .count() as u32;
            // A token on a mined wire only warns the others.
            let unseen = if is_mined(&view.rules, &view.wires, w) {
                1
            } else {
                view.wires[w].copies.saturating_sub(held)
            };
            let score =
                unseen as f64 - 0.01 * (w as f64 - mid).abs() + self.rng.below(1000) as f64 * 1e-9;
            if best.is_none_or(|(s, _)| score > s) {
                best = Some((score, action));
            }
        }
        best.map(|(_, a)| a).unwrap_or_else(|| self.random(legal))
    }

    /// The announcement (or free token) to make now, if one is worth it.
    fn announce(view: &View, legal: &[Action]) -> Option<Action> {
        let mut best: Option<(f64, Action)> = None;
        for &action in legal {
            let (Action::Announce { own } | Action::FreeToken { own }) = action else {
                continue;
            };
            let Some(wire) = view.stands[own.stand][own.slot].wire else {
                continue;
            };
            let t = &view.wires[wire];
            let visible = view
                .stands
                .iter()
                .flatten()
                .filter(|s| s.wire == Some(wire))
                .count() as u32;
            let others = t.copies.saturating_sub(visible);
            let value = if t.ends_game_on_cut {
                1000.0
            } else if is_mined(&view.rules, &view.wires, wire) {
                500.0
            } else if t.nameable && others > 0 {
                others as f64
            } else {
                continue;
            };
            if best.is_none_or(|(v, _)| value > v) {
                best = Some((value, action));
            }
        }
        best.map(|(_, a)| a)
    }

    /// One guess per (target, named type): of several own wires of a type the
    /// preferred one (see [`own_rank`]).
    fn canonical_guesses(view: &View, legal: &[Action]) -> Vec<Action> {
        let mut best: BTreeMap<(SlotRef, WireId), ((bool, SlotRef), Action)> = BTreeMap::new();
        for &action in legal {
            let Action::Guess { target, own } = action else {
                continue;
            };
            let key = (target, own_wire(view, own));
            let rank = own_rank(view, own);
            if best.get(&key).is_none_or(|(r, _)| rank < *r) {
                best.insert(key, (rank, action));
            }
        }
        best.into_values().map(|(_, a)| a).collect()
    }
}

/// Sampled odds over the face-down wires, for the equipment heuristics.
struct Odds<'a> {
    k: &'a Knowledge<'a>,
    /// Per variable and wire type: samples with that type.
    counts: &'a [u32],
    n_types: usize,
    accepted: u32,
    /// Types the actor holds and may name.
    held: u128,
}

impl Odds<'_> {
    /// Chance that variable `i` is one of the types the actor holds.
    fn match_chance(&self, i: usize) -> f64 {
        let row = &self.counts[i * self.n_types..(i + 1) * self.n_types];
        let hits: u32 = (0..self.n_types)
            .filter(|&t| self.held & (1u128 << t) != 0)
            .map(|t| row[t])
            .sum();
        hits as f64 / self.accepted as f64
    }

    /// Chance that the wire at `at` is one of `wires`.
    fn chance_of(&self, at: SlotRef, wires: &[usize]) -> f64 {
        match self.k.slot(at.stand, at.slot) {
            SlotKnowledge::Unknown(i) => {
                let row = &self.counts[i * self.n_types..(i + 1) * self.n_types];
                wires.iter().map(|&w| row[w] as f64).sum::<f64>() / self.accepted as f64
            }
            SlotKnowledge::Known(w) => f64::from(wires.contains(&w)),
        }
    }

    /// How promising it is to learn something about `at`.
    fn interest(&self, at: SlotRef) -> f64 {
        match self.k.slot(at.stand, at.slot) {
            SlotKnowledge::Unknown(i) => self.match_chance(i),
            SlotKnowledge::Known(_) => 0.0,
        }
    }
}

impl Agent<WireCoop> for DeductionAgent {
    fn choose(&mut self, view: &View, legal: &[Action]) -> Action {
        assert!(!legal.is_empty(), "no legal action");
        if view.marking {
            return self.mark(view, legal);
        }
        if view.rules.has_modules() {
            return self.choose_modules(view, legal);
        }
        self.choose_turn(view, legal)
    }
}

/// A move that points at wires, with its sampled odds.
#[derive(Clone, Copy, Debug)]
struct Rated {
    action: Action,
    hit: f64,
    proven: bool,
    /// Chance that the wire pointed at ends the game.
    hazard: f64,
    /// `hit` minus the risk of a game-ending or mined wire.
    score: f64,
}

impl DeductionAgent {
    /// The odds of the guesses, free guesses and detectors among `actions`.
    fn rate(&mut self, view: &View, actions: &[Action]) -> Vec<Rated> {
        let k = Knowledge::new(view);
        if !k.consistent {
            return Vec::new();
        }
        let chances = Chances {
            k: &k,
            sample: self.sample(&k),
        };
        let hazards = type_mask(view, |t| view.wires[t].ends_game_on_cut);
        let mines = type_mask(view, |t| is_mined(&view.rules, &view.wires, t));
        let mut out = Vec::new();
        for &action in actions {
            let (target, hit, proven) = match action {
                Action::Guess { target, own } | Action::FreeGuess { target, own } => {
                    let (hit, proven) = chances.of(target, 1u128 << own_wire(view, own));
                    (target, hit, proven)
                }
                Action::DoubleDetector { a, b, own } => {
                    let mask = 1u128 << own_wire(view, own);
                    let (x, y) = (chances.of(a, mask), chances.of(b, mask));
                    (a, 1.0 - (1.0 - x.0) * (1.0 - y.0), x.1 || y.1)
                }
                _ => continue,
            };
            let hazard = chances.of(target, hazards).0;
            let mine = chances.of(target, mines).0;
            let score = hit - HAZARD_WEIGHT * hazard - MINE_WEIGHT * mine + self.noise();
            out.push(Rated {
                action,
                hit,
                proven,
                hazard,
                score,
            });
        }
        out
    }

    /// The best of `rated`: proven first (a plain guess before the one-use
    /// detector), then by score.
    fn best(rated: &[Rated]) -> Option<Rated> {
        let rank = |r: &Rated| {
            let plain = !matches!(r.action, Action::DoubleDetector { .. });
            (r.proven, r.proven && plain)
        };
        rated
            .iter()
            .copied()
            .max_by(|a, b| rank(a).cmp(&rank(b)).then(a.score.total_cmp(&b.score)))
    }

    /// The decision of a game with turn rules or events: see the module docs.
    fn choose_modules(&mut self, view: &View, legal: &[Action]) -> Action {
        let only = |keep: fn(&Action) -> bool| -> Vec<Action> {
            legal.iter().copied().filter(keep).collect()
        };
        let tokens = only(|a| matches!(a, Action::FreeToken { .. }));
        if let Some(action) = Self::announce(view, &tokens) {
            return action;
        }
        let free = only(|a| matches!(a, Action::FreeGuess { .. }));
        if !free.is_empty() {
            let rated = self.rate(view, &free);
            if let Some(r) = Self::best(&rated) {
                if r.proven || (r.hit > 0.0 && r.hazard <= FREE_HAZARD_LIMIT) {
                    return r.action;
                }
            }
        }
        let core = only(|a| {
            !matches!(
                a,
                Action::BetGuess { .. }
                    | Action::Pass
                    | Action::FreeGuess { .. }
                    | Action::FreeToken { .. }
            )
        });
        let solo = core
            .iter()
            .copied()
            .find(|a| matches!(a, Action::SoloCut { .. }));
        if view.modules.die.is_some() {
            if let Some(action) = solo.or_else(|| Self::announce(view, &core)) {
                return action;
            }
            let rated = self.rate(view, &core);
            let last = !(view.player + 1..view.players).any(|p| {
                view.stands.iter().enumerate().any(|(st, row)| {
                    view.owners[st] == p && row.iter().any(|s| s.state != SlotState::Cut)
                })
            });
            let wanted = if last { 0.0 } else { DIE_TAKE };
            return match Self::best(&rated) {
                Some(r) if r.proven || r.score > wanted => r.action,
                _ => Action::Pass,
            };
        }
        if view.modules.bomb == Some(view.player) && legal.contains(&Action::Pass) {
            return solo
                .or_else(|| Self::announce(view, &core))
                .unwrap_or(Action::Pass);
        }
        if core.is_empty() {
            return self.random(legal);
        }
        let action = self.choose_turn(view, &core);
        self.maybe_bet(view, legal, action)
    }

    /// The same guess doubled, when that is worth it.
    fn maybe_bet(&mut self, view: &View, legal: &[Action], action: Action) -> Action {
        let Action::Guess { target, own } = action else {
            return action;
        };
        let double = Action::BetGuess { target, own };
        // A hit only helps when a life is gone.
        if view.failures == 0 || !legal.contains(&double) {
            return action;
        }
        let safe = view.failures + 2 < view.failure_limit;
        match self.rate(view, &[action]).first() {
            Some(r) if r.proven || (safe && r.hit >= BET_CHANCE && r.hazard == 0.0) => double,
            _ => action,
        }
    }

    /// The decision of a turn without turn rules or events.
    fn choose_turn(&mut self, view: &View, legal: &[Action]) -> Action {
        if let Some(goal) = &view.rules.goal {
            return self.choose_goal(view, legal, goal);
        }
        if let Some(solo) = legal.iter().find(|a| matches!(a, Action::SoloCut { .. })) {
            return *solo;
        }
        if let Some(announce) = Self::announce(view, legal) {
            return announce;
        }
        let guesses = Self::canonical_guesses(view, legal);
        let guesses = if guesses.is_empty() {
            legal.to_vec()
        } else {
            guesses
        };
        let k = Knowledge::new(view);
        if !k.consistent {
            return self.random(&guesses);
        }

        // Split the guesses into proven right and possible (variable, wire).
        let mut certain: Vec<Action> = Vec::new();
        let mut possible: Vec<(Action, usize, usize)> = Vec::new();
        for &action in &guesses {
            let Action::Guess { target, own } = action else {
                continue;
            };
            let wire = own_wire(view, own);
            match k.slot(target.stand, target.slot) {
                SlotKnowledge::Known(w) => {
                    if w == wire {
                        certain.push(action);
                    }
                }
                SlotKnowledge::Unknown(i) => {
                    let d = k.domains[i];
                    if d == 1u128 << wire {
                        certain.push(action);
                    } else if d & (1u128 << wire) != 0 {
                        possible.push((action, i, wire));
                    }
                }
            }
        }
        if !certain.is_empty() {
            return self.random(&certain);
        }
        if possible.is_empty() {
            return self.random(&guesses);
        }

        // Estimate the chance of every possible guess from determinizations.
        let n_types = view.wires.len();
        let Some((counts, accepted)) = self.sample(&k) else {
            return self.random(&guesses);
        };
        if accepted == 0 {
            return self.random_possible(&possible);
        }
        let fills = accepted as f64;
        let mut best = possible[0].0;
        let mut best_score = f64::NEG_INFINITY;
        let mut best_chance = 0.0;
        for &(action, i, wire) in &possible {
            let row = &counts[i * n_types..(i + 1) * n_types];
            let hit = row[wire] as f64;
            let hazard: f64 = view
                .wires
                .iter()
                .zip(row)
                .filter(|(w, _)| w.ends_game_on_cut)
                .map(|(_, &c)| c as f64)
                .sum();
            let score = (hit - HAZARD_WEIGHT * hazard) / fills + self.rng.below(1000) as f64 * 1e-9;
            if score > best_score {
                best_score = score;
                best = action;
                best_chance = hit / fills;
            }
        }

        let only_guesses = legal
            .iter()
            .all(|a| matches!(a, Action::Guess { .. } | Action::SoloCut { .. }));
        if best_chance < self.threshold && !only_guesses {
            let held = possible
                .iter()
                .fold(0u128, |m, &(_, _, w)| m | (1u128 << w));
            let odds = Odds {
                k: &k,
                counts: &counts,
                n_types,
                accepted,
                held,
            };
            if let Some(action) = self.use_equipment(view, legal, &odds, best_chance) {
                return action;
            }
        }
        best
    }
}

/// A cut the bot of a game with a goal may try: a solo cut or a guess.
#[derive(Clone, Copy, Debug)]
struct Cut {
    action: Action,
    /// Chance that it cuts.
    hit: f64,
    /// The deductions prove that it cuts.
    proven: bool,
    /// How well the cut serves the goal.
    bonus: f64,
    /// The score of an unproven cut.
    score: f64,
    /// Chance that the target ends the game.
    hazard: f64,
}

/// Sampled chances of the wire types of every slot.
struct Chances<'a> {
    k: &'a Knowledge<'a>,
    sample: Option<(Vec<u32>, u32)>,
}

impl Chances<'_> {
    /// Chance that the wire at `at` is one of `mask`, and whether it is proven.
    fn of(&self, at: SlotRef, mask: u128) -> (f64, bool) {
        let i = match self.k.slot(at.stand, at.slot) {
            SlotKnowledge::Known(w) => {
                let yes = mask & (1u128 << w) != 0;
                return (f64::from(yes), yes);
            }
            SlotKnowledge::Unknown(i) => i,
        };
        let d = self.k.domains[i];
        if d & mask == 0 {
            return (0.0, false);
        }
        if d & !mask == 0 {
            return (1.0, true);
        }
        let n = self.k.view.wires.len();
        let chance = match &self.sample {
            Some((counts, accepted)) if *accepted > 0 => {
                (0..n)
                    .filter(|&t| mask & (1u128 << t) != 0)
                    .map(|t| counts[i * n + t] as f64)
                    .sum::<f64>()
                    / *accepted as f64
            }
            _ => (d & mask).count_ones() as f64 / d.count_ones() as f64,
        };
        (chance, false)
    }
}

/// The wire types that `keep` selects, as a bit set.
fn type_mask(view: &View, keep: impl Fn(WireId) -> bool) -> u128 {
    (0..view.wires.len())
        .filter(|&t| keep(t))
        .fold(0, |m, t| m | (1u128 << t))
}

/// For the streak goal, per value `v`: how likely the seats after the actor
/// can go on with `v + 1`, `v + 2`, ... in turn order (the expected number of
/// further steps).
fn follow_ups(view: &View, chances: &Chances) -> BTreeMap<u32, f64> {
    let Some(Goal::Streak { length, .. }) = view.rules.goal else {
        return BTreeMap::new();
    };
    // Chance that `seat` holds an uncut wire of `value`.
    let holds = |seat: usize, value: u32| {
        let mask = type_mask(view, |t| view.wires[t].value == Some(value));
        let mut none = 1.0;
        for (stand, row) in view.stands.iter().enumerate() {
            if view.owners[stand] != seat {
                continue;
            }
            for (slot, s) in row.iter().enumerate() {
                if s.state != SlotState::Cut {
                    none *= 1.0 - chances.of(SlotRef { stand, slot }, mask).0;
                }
            }
        }
        1.0 - none
    };
    view.track
        .numbers
        .iter()
        .map(|n| {
            let mut all = 1.0;
            let mut steps = 0.0;
            for i in 1..length {
                all *= holds((view.player + i as usize) % view.players, n.value + i);
                steps += all;
            }
            (n.value, steps)
        })
        .collect()
}

/// How well cutting wires of type `wire` serves the goal; `vip` says whether
/// the cut takes a wire of the chosen seat, `follow` comes from [`follow_ups`].
fn goal_bonus(
    view: &View,
    goal: &Goal,
    wire: WireId,
    vip: bool,
    follow: &BTreeMap<u32, f64>,
) -> f64 {
    let value = view.wires[wire].value;
    let number = |v: u32| view.track.numbers.iter().find(|n| n.value == v);
    match goal {
        Goal::Vip { .. } => f64::from(u8::from(vip)),
        Goal::Core { .. } => -f64::from(u8::from(vip)),
        Goal::Collector { .. } => {
            let unpaired = value.and_then(number).is_some_and(|n| n.cut < 2);
            f64::from(u8::from(unpaired))
        }
        Goal::Streak { length, forgiving } => {
            let run = view.streak;
            let next = value.map_or(0.0, |v| follow.get(&v).copied().unwrap_or(0.0));
            if let (Some(s), Some(v)) = (run, value) {
                if v == s.value + 1 {
                    return 2.0 + 0.2 * s.length as f64 + 0.3 * next;
                }
            }
            // Using up a value closes every run that needs it.
            let last = value.and_then(number).is_some_and(|n| n.total - n.cut <= 2);
            let spent = if last { 0.5 } else { 0.0 };
            if let (true, Some(s)) = (*forgiving, run) {
                // Other cuts do not break the run, so values it does not
                // need are the way to wait for the next one.
                let needed = value.is_some_and(|v| v > s.value && v <= s.value + length - s.length);
                return match (needed, last) {
                    (false, _) => 0.5,
                    (true, false) => -0.5,
                    (true, true) => -3.0,
                };
            }
            let lost = run.map_or(0.0, |s| 0.5 * s.length as f64);
            let start = value.is_some_and(|v| {
                (v..v.saturating_add(*length)).all(|x| number(x).is_some_and(|n| n.total > n.cut))
            });
            let begin = if start { 0.3 + next } else { 0.0 };
            begin - spent - lost
        }
        Goal::RedHunt { .. } | Goal::Minefields { .. } => 0.0,
    }
}

impl DeductionAgent {
    /// Draws determinizations: how often every variable has every type, and
    /// the number of accepted fills. `None` if no fill exists.
    fn sample(&mut self, k: &Knowledge) -> Option<(Vec<u32>, u32)> {
        let n_types = k.view.wires.len();
        let mut counts = vec![0u32; k.vars.len() * n_types];
        let mut chain = k.chain(&mut self.rng)?;
        let max_tries = if k.has_facts() {
            self.samples * REJECTION_FACTOR
        } else {
            self.samples
        };
        let mut accepted = 0u32;
        let mut fill = Vec::new();
        for _ in 0..max_tries {
            if accepted as usize >= self.samples {
                break;
            }
            chain.step(k, &mut self.rng, THINNING * k.vars.len());
            chain.fill(k, &mut fill);
            if !k.fill_ok(&fill) {
                continue;
            }
            accepted += 1;
            for (i, &t) in fill.iter().enumerate() {
                counts[i * n_types + t] += 1;
            }
        }
        Some((counts, accepted))
    }

    /// A tiny random number that breaks ties.
    fn noise(&mut self) -> f64 {
        self.rng.below(1000) as f64 * 1e-9
    }

    /// The decision of a game with a goal: see the module docs.
    fn choose_goal(&mut self, view: &View, legal: &[Action], goal: &Goal) -> Action {
        if let Some(announce) = Self::announce(view, legal) {
            return announce;
        }
        let mut main: Vec<Action> = legal.iter().copied().filter(|a| !a.is_free()).collect();
        if main.is_empty() {
            main = legal.to_vec();
        }
        let k = Knowledge::new(view);
        if !k.consistent {
            return self.random(&main);
        }
        let chances = Chances {
            k: &k,
            sample: self.sample(&k),
        };
        let hazards = type_mask(view, |t| view.wires[t].ends_game_on_cut);
        let mines = type_mask(view, |t| is_mined(&view.rules, &view.wires, t));
        let vip = match *goal {
            Goal::Vip { seat } | Goal::Core { seat } => Some(seat),
            _ => None,
        };
        let mine_weight = if view.failures + 2 >= view.failure_limit {
            HAZARD_WEIGHT
        } else {
            MINE_WEIGHT
        };

        let follow = follow_ups(view, &chances);
        // A game-ending wire counts more where declaring it is the safe way.
        let hazard_weight = match goal {
            Goal::RedHunt { .. } => RED_HUNT_WEIGHT,
            _ => HAZARD_WEIGHT,
        };
        // How much the goal counts against the chance to hit: a streak is
        // only won by the right values.
        let weight = match goal {
            Goal::Streak { .. } => 0.5,
            _ => 0.2,
        };

        let mut cuts: Vec<Cut> = Vec::new();
        for &action in legal {
            let Action::SoloCut { wire } = action else {
                continue;
            };
            let by_vip = vip == Some(view.player);
            let bonus = goal_bonus(view, goal, wire, by_vip, &follow) + self.noise();
            cuts.push(Cut {
                action,
                hit: 1.0,
                proven: true,
                bonus,
                score: 0.0,
                hazard: 0.0,
            });
        }
        // The least risky guess (chance to lose or to hit a mine), for when
        // nothing can cut.
        let mut safest: Option<(f64, f64, Action)> = None;
        for action in Self::canonical_guesses(view, legal) {
            let Action::Guess { target, own } = action else {
                continue;
            };
            let wire = own_wire(view, own);
            let (hit, proven) = chances.of(target, 1u128 << wire);
            let hazard = chances.of(target, hazards).0;
            let mine = chances.of(target, mines).0;
            let risk = hazard * hazard_weight + mine * mine_weight;
            let order = risk + self.noise();
            if safest.is_none_or(|(o, _, _)| order < o) {
                safest = Some((order, hazard, action));
            }
            if hit <= 0.0 {
                continue;
            }
            let takes_vip = vip.is_some_and(|v| v == view.player || v == view.owners[target.stand]);
            let bonus = goal_bonus(view, goal, wire, takes_vip, &follow) + self.noise();
            cuts.push(Cut {
                action,
                hit,
                proven,
                bonus,
                score: hit * (1.0 + weight * bonus) - risk,
                hazard,
            });
        }
        let proven = cuts
            .iter()
            .filter(|c| c.proven)
            .max_by(|a, b| a.bonus.total_cmp(&b.bonus))
            .copied();
        let risky = cuts
            .iter()
            .filter(|c| !c.proven)
            .max_by(|a, b| a.score.total_cmp(&b.score))
            .copied();

        // The most likely game-ending wire to declare.
        let mut declare: Option<(f64, bool, Action)> = None;
        for &action in legal {
            let Action::Declare { target } = action else {
                continue;
            };
            let (p, sure) = chances.of(target, hazards);
            let p = p + self.noise();
            if declare.is_none_or(|(q, s, _)| (sure, p) > (s, q)) {
                declare = Some((p, sure, action));
            }
        }
        if let Some((_, true, action)) = declare {
            return action;
        }

        if let Some(sure) = proven {
            // A streak: rather try a likely extension than break the run.
            let extend = risky.filter(|r| {
                matches!(goal, Goal::Streak { .. })
                    && sure.bonus < -0.5
                    && r.bonus >= 2.0
                    && r.hit >= 0.4
                    && view.failures + 1 < view.failure_limit
                    && r.hazard == 0.0
            });
            return extend.map_or(sure.action, |r| r.action);
        }

        if let Some((p, _, action)) = declare {
            let forgiving = matches!(
                goal,
                Goal::RedHunt {
                    forgiving: true,
                    ..
                }
            ) && view.failures + 2 < view.failure_limit;
            let wanted = if forgiving {
                DECLARE_FORGIVING
            } else {
                DECLARE_STRICT
            };
            let better = match risky {
                // Likely enough, or every guess is more dangerous.
                Some(r) => {
                    (p >= wanted && p > r.hit)
                        || (!forgiving
                            && r.hazard > 1.0 - p
                            && safest.is_none_or(|(_, hazard, _)| hazard > 1.0 - p))
                }
                // No guess can cut: a safe miss costs only one failure.
                None => {
                    p >= wanted
                        || view.failures + 1 >= view.failure_limit
                        || safest.is_none_or(|(_, hazard, _)| hazard >= 1.0 - p)
                }
            };
            if better {
                return action;
            }
        }

        let Some(best) = risky else {
            return match safest {
                Some((_, _, action)) => action,
                None => self.random(&main),
            };
        };
        // A safe miss beats a guess that may well end the game.
        if best.score < 0.0 && view.failures + 1 < view.failure_limit {
            if let Some((_, hazard, action)) = safest {
                if hazard * 3.0 < best.hazard {
                    return action;
                }
            }
        }
        if best.hit < self.threshold {
            if let Some((counts, accepted)) = chances.sample.as_ref().filter(|s| s.1 > 0) {
                let odds = Odds {
                    k: &k,
                    counts,
                    n_types: view.wires.len(),
                    accepted: *accepted,
                    held: cuts.iter().fold(0, |m, c| match c.action {
                        Action::Guess { own, .. } => m | (1u128 << own_wire(view, own)),
                        _ => m,
                    }),
                };
                let safe = |at: SlotRef| {
                    chances.of(at, mines).0 <= MINE_LIMIT && chances.of(at, hazards).0 <= MINE_LIMIT
                };
                let careful: Vec<Action> = legal
                    .iter()
                    .copied()
                    .filter(|&action| match action {
                        Action::DoubleGuess { target, .. } => safe(target),
                        Action::DoubleDetector { a, b, .. } => safe(a) && safe(b),
                        _ => true,
                    })
                    .collect();
                if let Some(action) = self.use_equipment(view, &careful, &odds, best.hit) {
                    return action;
                }
            }
        }
        best.action
    }

    fn random_possible(&mut self, possible: &[(Action, usize, usize)]) -> Action {
        possible[self.rng.below(possible.len())].0
    }

    /// Picks an equipment or helper action that is worth its use, if any.
    fn use_equipment(
        &mut self,
        view: &View,
        legal: &[Action],
        odds: &Odds,
        best_chance: f64,
    ) -> Option<Action> {
        if self.free_turn.is_some_and(|t| t > view.turn) {
            self.free_turn = None; // a new game
        }
        // One free action per turn: the next decision sees what it taught.
        if self.free_turn != Some(view.turn) {
            let peek = legal
                .iter()
                .filter_map(|&a| match a {
                    Action::Peek { target, .. } => Some((odds.interest(target), a)),
                    _ => None,
                })
                .max_by(|x, y| x.0.total_cmp(&y.0));
            let parity = legal
                .iter()
                .filter_map(|&a| match a {
                    Action::RevealParity { target, .. } => Some((odds.interest(target), a)),
                    _ => None,
                })
                .max_by(|x, y| x.0.total_cmp(&y.0));
            let compare = legal
                .iter()
                .filter_map(|&a| match a {
                    Action::Compare { a: x, b: y, .. } => {
                        Some((odds.interest(x) + odds.interest(y), a))
                    }
                    _ => None,
                })
                .max_by(|x, y| x.0.total_cmp(&y.0));
            if let Some((_, action)) = peek.or(parity).or(compare) {
                self.free_turn = Some(view.turn);
                return Some(action);
            }
        }
        // A double guess or the double detector: the likeliest cut.
        let mut best: Option<(f64, (bool, bool), Action)> = None;
        for &action in legal {
            let (chance, rank) = match action {
                Action::DoubleGuess {
                    target, own, other, ..
                } => (
                    odds.chance_of(target, &[own_wire(view, own), own_wire(view, other)]),
                    (own_rank(view, own).0, own_rank(view, other).0),
                ),
                Action::DoubleDetector { a, b, own } => {
                    let w = own_wire(view, own);
                    let (pa, pb) = (odds.chance_of(a, &[w]), odds.chance_of(b, &[w]));
                    (
                        1.0 - (1.0 - pa) * (1.0 - pb),
                        (own_rank(view, own).0, false),
                    )
                }
                _ => continue,
            };
            let better = best.is_none_or(|(c, r, _)| chance > c || (chance == c && rank < r));
            if better {
                best = Some((chance, rank, action));
            }
        }
        best.filter(|&(chance, _, _)| chance > best_chance)
            .map(|(_, _, a)| a)
    }
}
