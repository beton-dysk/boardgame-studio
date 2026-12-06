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

pub use engine::RandomAgent;

use crate::game::{Action, SlotRef, SlotState, View, WireCoop, WireId};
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
            let unseen = view.wires[w].copies.saturating_sub(held);
            let score =
                unseen as f64 - 0.01 * (w as f64 - mid).abs() + self.rng.below(1000) as f64 * 1e-9;
            if best.is_none_or(|(s, _)| score > s) {
                best = Some((score, action));
            }
        }
        best.map(|(_, a)| a).unwrap_or_else(|| self.random(legal))
    }

    /// The announcement to make now, if one is worth it.
    fn announce(view: &View, legal: &[Action]) -> Option<Action> {
        let mut best: Option<(f64, Action)> = None;
        for &action in legal {
            let Action::Announce { own } = action else {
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
        let mut counts = vec![0u32; k.vars.len() * n_types];
        let Some(mut chain) = k.chain(&mut self.rng) else {
            return self.random(&guesses);
        };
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
            chain.step(&k, &mut self.rng, THINNING * k.vars.len());
            chain.fill(&k, &mut fill);
            if !k.fill_ok(&fill) {
                continue;
            }
            accepted += 1;
            for (i, &t) in fill.iter().enumerate() {
                counts[i * n_types + t] += 1;
            }
        }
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

impl DeductionAgent {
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
