//! Heuristic bot: greedy one-ply evaluation through the engine [`Agent`]
//! interface.
//!
//! The bot only sees its [`View`]. It rebuilds a full position consistent
//! with the view ([`Game::determinize`]; the hidden cards do not matter for
//! the evaluation), applies each legal action to its own player only, and
//! keeps the action with the best evaluation: current victory points plus
//! estimates of what the position is worth for the rest of the game
//! (production it lacks, science potential, the projected military result
//! against both neighbours, coins, open chains and wonder powers).
//!
//! Stronger agents (MCTS over determinized states, LLM players) plug into the
//! same [`Agent`] interface.

use crate::data::{card, res, Effect, NUM_RESOURCES};
use crate::game::{Action, CivDraft, Payment, View, DISCARD_COINS, MILITARY_VICTORY};
use crate::score;
use crate::trade::production;
use engine::{Agent, Game, PlayerId, Rng};

/// Total number of draft turns in a game (3 ages of 6 turns).
const GAME_TURNS: f64 = 18.0;

/// Greedy one-ply heuristic agent for civ-draft.
#[derive(Clone, Debug)]
pub struct HeuristicAgent {
    rng: Rng,
}

impl HeuristicAgent {
    pub fn new(seed: u64) -> Self {
        HeuristicAgent {
            rng: Rng::seed_from_u64(seed),
        }
    }
}

impl Agent<CivDraft> for HeuristicAgent {
    fn choose(&mut self, view: &View, legal: &[Action]) -> Action {
        assert!(!legal.is_empty(), "no legal action");
        let base = CivDraft::determinize(view, &mut self.rng);
        let p = view.player;
        let mut best = legal[0];
        let mut best_value = f64::NEG_INFINITY;
        for &action in legal {
            let mut s = base.clone();
            let bonus = apply_own(&mut s, p, action);
            let value = evaluate(&s, p) + bonus;
            if value > best_value {
                best_value = value;
                best = action;
            }
        }
        best
    }
}

/// Applies `action` to player `p` only (the other players are left as they
/// are). Returns a one-off bonus for effects the static evaluation misses.
fn apply_own(s: &mut CivDraft, p: PlayerId, action: Action) -> f64 {
    let take = |s: &mut CivDraft, c| {
        let hand = &mut s.players[p].hand;
        if let Some(i) = hand.iter().position(|&h| h == c) {
            hand.swap_remove(i);
        }
    };
    match action {
        Action::Build { card: c, payment } => {
            take(s, c);
            match payment {
                Payment::Chain => {}
                Payment::FreeBuild => s.players[p].free_build_used_age = s.age,
                Payment::Trade { left, right } => {
                    s.players[p].coins -= card(c).cost.coins as i32 + left as i32 + right as i32;
                }
            }
            s.players[p].built.push(c);
            let coins = s.immediate_coins(p, &card(c).effects);
            s.players[p].coins += coins;
            0.0
        }
        Action::Wonder {
            card: c,
            left,
            right,
        } => {
            let Some(stage) = s.next_stage(p) else {
                return 0.0;
            };
            take(s, c);
            s.players[p].coins -= stage.cost.coins as i32 + left as i32 + right as i32;
            s.players[p].stages_built += 1;
            let coins = s.immediate_coins(p, &stage.effects);
            s.players[p].coins += coins;
            // Building from the discard pile is worth about one good card.
            if stage.effects.contains(&Effect::BuildFromDiscard) && !s.discard.is_empty() {
                3.0
            } else {
                0.0
            }
        }
        Action::Discard { card: c } => {
            take(s, c);
            s.players[p].coins += DISCARD_COINS;
            0.0
        }
        Action::BuildFromDiscard { card: c } => {
            s.players[p].built.push(c);
            let coins = s.immediate_coins(p, &card(c).effects);
            s.players[p].coins += coins;
            0.0
        }
    }
}

/// Share of the game still to be played after the current turn, `1.0` at
/// the start and `0.0` on the last turn.
fn future(s: &CivDraft) -> f64 {
    let played = (s.age as f64 - 1.0) * 6.0 + s.turn.min(6) as f64;
    ((GAME_TURNS - played) / (GAME_TURNS - 1.0)).clamp(0.0, 1.0)
}

/// Value of the production of `p`: one unit of a missing resource is worth
/// more than a third unit of a resource already produced. Fixed bundles
/// (e.g. 2 wood and 1 stone) count in full.
fn production_value(s: &CivDraft, p: PlayerId) -> f64 {
    const RAW: [f64; 5] = [0.0, 1.0, 1.7, 2.1, 2.3];
    const MANUFACTURED: [f64; 3] = [0.0, 1.3, 1.6];
    let prod = production(s, p, false);
    let mut units = [0.0f64; NUM_RESOURCES];
    for r in 0..NUM_RESOURCES {
        units[r] = prod.fixed[r] as f64;
    }
    // A choice counts each of its bundles at 3/4 of the bundle's units.
    for options in &prod.choices {
        for bundle in options.iter() {
            for (u, &n) in units.iter_mut().zip(bundle) {
                if n > 0 {
                    *u += 0.75 * n as f64;
                }
            }
        }
    }
    let curve = |table: &[f64], u: f64| {
        let i = (u.floor() as usize).min(table.len() - 1);
        let frac = u - u.floor();
        let next = table[(i + 1).min(table.len() - 1)];
        table[i] + (next - table[i]) * frac
    };
    (0..NUM_RESOURCES)
        .map(|r| {
            if res::is_raw(r as u8) {
                curve(&RAW, units[r])
            } else {
                curve(&MANUFACTURED, units[r])
            }
        })
        .sum()
}

/// Projected military points: the conflicts of the current age at full
/// weight, the later ages (shields are kept) at a lower weight.
fn military_projection(s: &CivDraft, p: PlayerId) -> f64 {
    let mine = s.shields(p);
    let mut total = 0.0;
    for q in [s.left(p), s.right(p)] {
        let theirs = s.shields(q);
        for age in s.age..=3 {
            let weight = if age == s.age { 0.8 } else { 0.35 };
            let outcome = match mine.cmp(&theirs) {
                std::cmp::Ordering::Greater => MILITARY_VICTORY[age as usize - 1] as f64,
                std::cmp::Ordering::Less => -1.0,
                std::cmp::Ordering::Equal => 0.0,
            };
            total += weight * outcome;
        }
    }
    total
}

/// Heuristic value of the position for player `p`.
pub fn evaluate(s: &CivDraft, p: PlayerId) -> f64 {
    let f = future(s);
    let sc = score::best_score(s, p);
    let ps = &s.players[p];
    // Points now, with a smooth treasury instead of the rounded one.
    let mut v = (sc.total - sc.treasury) as f64 + ps.coins.max(0) as f64 / 3.0;
    // Coins also pay for trading later.
    v += ps.coins.clamp(0, 8) as f64 * 0.3 * f;
    v += production_value(s, p) * 1.2 * f;
    v += military_projection(s, p);
    let mut symbols = 0.0;
    for e in s.effects(p) {
        match e {
            Effect::Science { .. } | Effect::ScienceChoice => symbols += 1.0,
            Effect::TradeDiscount { resources, sides } => {
                v += 0.6 * (resources.len() * sides.len()) as f64 * f;
            }
            Effect::FreeBuildOncePerAge => v += 4.0 * f,
            Effect::PlaySeventhCard => v += 2.5 * f,
            _ => {}
        }
    }
    // Science points grow with the square of the symbols: reward collecting.
    v += symbols * 1.5 * f;
    // Open chains make later cards free.
    for &c in &ps.built {
        for &t in &card(c).chain_to {
            if card(t).age > s.age && !s.owns_structure(p, t) {
                v += 1.0;
            }
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::{Config, SidePolicy};
    use engine::{play, RandomAgent};

    const MAX_STEPS: usize = 1000;

    /// Plays one game with the heuristic bot in seat `hero` and random agents
    /// elsewhere; returns the scores.
    fn game(n: usize, seed: u64, hero: usize) -> Vec<i32> {
        let config = Config {
            sides: [SidePolicy::A, SidePolicy::B, SidePolicy::Random][seed as usize % 3],
        };
        let mut g = CivDraft::new_game(&config, n, seed).unwrap();
        let mut agents: Vec<Box<dyn Agent<CivDraft>>> = (0..n)
            .map(|p| {
                let s = seed.wrapping_mul(7919) + p as u64;
                if p == hero {
                    Box::new(HeuristicAgent::new(s)) as Box<dyn Agent<CivDraft>>
                } else {
                    Box::new(RandomAgent::new(s)) as Box<dyn Agent<CivDraft>>
                }
            })
            .collect();
        play(&mut g, &mut agents, MAX_STEPS).unwrap()
    }

    #[test]
    fn heuristic_beats_random_on_average() {
        for n in [3, 4, 5, 7] {
            let games = 60u64;
            let mut hero_total = 0i64;
            let mut random_total = 0i64;
            let mut random_count = 0i64;
            let mut wins = 0;
            for seed in 0..games {
                let hero = seed as usize % n;
                let scores = game(n, seed, hero);
                hero_total += scores[hero] as i64;
                for (p, &s) in scores.iter().enumerate() {
                    if p != hero {
                        random_total += s as i64;
                        random_count += 1;
                    }
                }
                if scores
                    .iter()
                    .enumerate()
                    .all(|(p, &s)| p == hero || s < scores[hero])
                {
                    wins += 1;
                }
            }
            let hero_avg = hero_total as f64 / games as f64;
            let random_avg = random_total as f64 / random_count as f64;
            eprintln!(
                "{n} players: heuristic {hero_avg:.1}, random {random_avg:.1}, wins {wins}/{games}"
            );
            assert!(
                hero_avg > random_avg * 1.5,
                "{n} players: heuristic {hero_avg:.1} vs random {random_avg:.1}"
            );
            assert!(
                wins as f64 > 0.8 * games as f64,
                "{n} players: heuristic won {wins}/{games}"
            );
        }
    }

    #[test]
    fn heuristic_games_complete_and_are_reproducible() {
        for n in 3..=7 {
            let run = |seed: u64| {
                let mut g = CivDraft::new_game(&Config::default(), n, seed).unwrap();
                let mut agents: Vec<Box<dyn Agent<CivDraft>>> = (0..n)
                    .map(|p| {
                        Box::new(HeuristicAgent::new(seed + p as u64)) as Box<dyn Agent<CivDraft>>
                    })
                    .collect();
                play(&mut g, &mut agents, MAX_STEPS).unwrap()
            };
            for seed in 0..5 {
                assert_eq!(run(seed), run(seed));
            }
        }
    }
}
