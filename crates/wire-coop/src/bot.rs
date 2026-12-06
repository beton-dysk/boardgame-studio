//! Bots for Wire Co-op through the engine [`Agent`] interface.
//!
//! [`DeductionAgent`] only uses its [`View`]:
//!
//! 1. a solo cut is free progress, so it is taken first,
//! 2. constraint propagation ([`Knowledge`]) gives every face-down wire the
//!    set of types it can still be; a guess that the sets prove right is
//!    taken at once,
//! 3. otherwise it draws determinizations (full fills consistent with
//!    sorted rows, cuts, tokens, copy counts and public claims) and guesses
//!    the pair (wire, type it holds) with the highest estimated chance,
//!    keeping away from wires that might be game-ending.
//!
//! The uniform [`RandomAgent`] of the engine is the baseline.

pub use engine::RandomAgent;

use crate::game::{Action, View, WireCoop};
use crate::knowledge::{Knowledge, SlotKnowledge};
use engine::{Agent, Rng};

/// Determinizations drawn per decision by default.
pub const DEFAULT_SAMPLES: usize = 64;
/// Swap proposals of the sampler between two samples, per face-down wire.
const THINNING: usize = 4;
/// How much a possible game-ending wire counts against a guess.
const HAZARD_WEIGHT: f64 = 3.0;

/// Deduction bot: constraint propagation plus sampled probabilities.
#[derive(Clone, Debug)]
pub struct DeductionAgent {
    rng: Rng,
    samples: usize,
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
        }
    }

    fn random(&mut self, legal: &[Action]) -> Action {
        *self.rng.choose(legal).expect("no legal action")
    }
}

impl Agent<WireCoop> for DeductionAgent {
    fn choose(&mut self, view: &View, legal: &[Action]) -> Action {
        assert!(!legal.is_empty(), "no legal action");
        if let Some(solo) = legal.iter().find(|a| matches!(a, Action::SoloCut { .. })) {
            return *solo;
        }
        let k = Knowledge::new(view);
        if !k.consistent {
            return self.random(legal);
        }

        // Split the guesses into proven right and possible (variable, wire).
        let mut certain: Vec<Action> = Vec::new();
        let mut possible: Vec<(Action, usize, usize)> = Vec::new();
        for &action in legal {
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
            return self.random(legal);
        }

        // Estimate the chance of every possible guess from determinizations.
        let n_types = view.wires.len();
        let mut counts = vec![0u32; k.vars.len() * n_types];
        let Some(mut chain) = k.chain(&mut self.rng) else {
            return self.random(legal);
        };
        let fills = self.samples as u32;
        let mut fill = Vec::new();
        for _ in 0..self.samples {
            chain.step(&k, &mut self.rng, THINNING * k.vars.len());
            chain.fill(&k, &mut fill);
            for (i, &t) in fill.iter().enumerate() {
                counts[i * n_types + t] += 1;
            }
        }
        let mut best = possible[0].0;
        let mut best_score = f64::NEG_INFINITY;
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
            let score =
                (hit - HAZARD_WEIGHT * hazard) / fills as f64 + self.rng.below(1000) as f64 * 1e-9;
            if score > best_score {
                best_score = score;
                best = action;
            }
        }
        best
    }
}
