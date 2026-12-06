//! Bots for Wire Co-op through the engine [`Agent`] interface.
//!
//! [`DeductionAgent`] only uses its [`View`]:
//!
//! 1. a solo cut is free progress, so it is taken first,
//! 2. a mission with `communication` lets it announce a wire once: a
//!    game-ending wire first (so nobody points at it), else the wire whose
//!    type the others are most likely to hold,
//! 3. constraint propagation ([`Knowledge`]) gives every face-down wire the
//!    set of types it can still be; a guess that the sets prove right is
//!    taken at once,
//! 4. otherwise it draws determinizations (full fills consistent with
//!    sorted rows, cuts, tokens, copy counts, public claims and the facts of
//!    equipment) and guesses the pair (wire, type it holds) with the highest
//!    estimated chance, keeping away from wires that might be game-ending,
//! 5. **equipment** by a simple value heuristic: when the best guess has a
//!    chance below the threshold ([`DEFAULT_USE_THRESHOLD`]), it spends a
//!    card. It prefers `peek`, then `reveal_parity`, then `compare` (all free,
//!    at most one per turn, aimed at the wires it is most likely to hit), then
//!    `double_guess` if that raises the chance. `absorb_failure` works by
//!    itself. The bot never uses `swap_wires`: a blind swap has no value
//!    estimate.
//!
//! The uniform [`RandomAgent`] of the engine is the baseline.

pub use engine::RandomAgent;

use crate::game::{Action, SlotRef, View, WireCoop};
use crate::knowledge::{Knowledge, SlotKnowledge, THINNING};
use engine::{Agent, Rng};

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

    /// The announcement to make now, if one is worth it.
    fn announce(view: &View, legal: &[Action]) -> Option<Action> {
        let mut best: Option<(f64, Action)> = None;
        for &action in legal {
            let Action::Announce { slot } = action else {
                continue;
            };
            let Some(wire) = view.rows[view.player][slot].wire else {
                continue;
            };
            let t = &view.wires[wire];
            let visible = view
                .rows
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

    /// Chance that variable `i` is one of `wires`.
    fn chance_of(&self, i: usize, wires: &[usize]) -> f64 {
        let row = &self.counts[i * self.n_types..(i + 1) * self.n_types];
        wires.iter().map(|&w| row[w] as f64).sum::<f64>() / self.accepted as f64
    }

    /// How promising it is to learn something about `at`.
    fn interest(&self, at: SlotRef) -> f64 {
        match self.k.slot(at.player, at.slot) {
            SlotKnowledge::Unknown(i) => self.match_chance(i),
            SlotKnowledge::Known(_) => 0.0,
        }
    }
}

impl Agent<WireCoop> for DeductionAgent {
    fn choose(&mut self, view: &View, legal: &[Action]) -> Action {
        assert!(!legal.is_empty(), "no legal action");
        if let Some(solo) = legal.iter().find(|a| matches!(a, Action::SoloCut { .. })) {
            return *solo;
        }
        if let Some(announce) = Self::announce(view, legal) {
            return announce;
        }
        let guesses: Vec<Action> = legal
            .iter()
            .copied()
            .filter(|a| matches!(a, Action::Guess { .. }))
            .collect();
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
            let Action::Guess { target, slot, wire } = action else {
                continue;
            };
            match k.slot(target, slot) {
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
            let pick = self.random_possible(&possible);
            return pick;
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

        if best_chance < self.threshold && legal.iter().any(|a| !matches!(a, Action::Guess { .. }))
        {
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

    /// Picks an equipment action that is worth its use, if any.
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
                    Action::Peek { target, slot, .. } => Some((
                        odds.interest(SlotRef {
                            player: target,
                            slot,
                        }),
                        a,
                    )),
                    _ => None,
                })
                .max_by(|x, y| x.0.total_cmp(&y.0));
            let parity = legal
                .iter()
                .filter_map(|&a| match a {
                    Action::RevealParity { target, slot, .. } => Some((
                        odds.interest(SlotRef {
                            player: target,
                            slot,
                        }),
                        a,
                    )),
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
        // A double guess: the most likely pair of types for a slot.
        let mut best: Option<(f64, Action)> = None;
        for &action in legal {
            let Action::DoubleGuess {
                target,
                slot,
                wire,
                other,
                ..
            } = action
            else {
                continue;
            };
            let chance = match odds.k.slot(target, slot) {
                SlotKnowledge::Unknown(i) => odds.chance_of(i, &[wire, other]),
                SlotKnowledge::Known(w) => f64::from(w == wire || w == other),
            };
            if best.is_none_or(|(c, _)| chance > c) {
                best = Some((chance, action));
            }
        }
        best.filter(|&(chance, _)| chance > best_chance)
            .map(|(_, a)| a)
    }
}
