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
use engine::{Agent, Game, PlayerId, RandomAgent, Rng};
use serde::{Deserialize, Serialize};

/// Total number of draft turns in a game (3 ages of 6 turns).
const GAME_TURNS: f64 = 18.0;

/// Weights of the heuristic evaluation: a playing style.
///
/// Every field is a multiplier of one term of [`evaluate_with`]. `1.0`
/// keeps the term as tuned in the default bot, so [`Personality::default`]
/// reproduces the original bot exactly (multiplying by `1.0` is exact in
/// floating point); `0.0` ignores the term, larger values chase it harder.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Personality {
    /// Projected military result against both neighbours.
    pub military: f64,
    /// Science symbols (the quadratic science score rewards collecting).
    pub science: f64,
    /// Coins kept as a reserve for later trading.
    pub coins: f64,
    /// Production of missing resources.
    pub production: f64,
    /// Open chains that make later cards free.
    pub chains: f64,
    /// Wonder powers: free build once per age, the seventh card, building
    /// from the discard pile.
    pub wonders: f64,
    /// Guild points (on top of their face value in the score).
    pub guilds: f64,
    /// Trade discounts on neighbours' resources.
    pub trade: f64,
    /// Exponent applied to the share of the game still to be played. Above
    /// `1.0` investments for later (production, coins, science potential)
    /// fade faster, so the bot plays for points now; below `1.0` it keeps
    /// investing late.
    pub future_discount: f64,
}

impl Default for Personality {
    fn default() -> Self {
        Personality {
            military: 1.0,
            science: 1.0,
            coins: 1.0,
            production: 1.0,
            chains: 1.0,
            wonders: 1.0,
            guilds: 1.0,
            trade: 1.0,
            future_discount: 1.0,
        }
    }
}

/// A named playing style that can be assigned to a seat.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Preset {
    Balanced,
    Warrior,
    Scientist,
    Merchant,
    Builder,
    /// Uniformly random legal actions ([`RandomAgent`]).
    Random,
}

impl Preset {
    pub const ALL: [Preset; 6] = [
        Preset::Balanced,
        Preset::Warrior,
        Preset::Scientist,
        Preset::Merchant,
        Preset::Builder,
        Preset::Random,
    ];

    /// Stable English id.
    pub fn id(self) -> &'static str {
        match self {
            Preset::Balanced => "balanced",
            Preset::Warrior => "warrior",
            Preset::Scientist => "scientist",
            Preset::Merchant => "merchant",
            Preset::Builder => "builder",
            Preset::Random => "random",
        }
    }

    pub fn from_id(id: &str) -> Option<Preset> {
        Preset::ALL.into_iter().find(|p| p.id() == id)
    }

    /// Polish label.
    pub fn label(self) -> &'static str {
        match self {
            Preset::Balanced => "Zrównoważony",
            Preset::Warrior => "Wojownik",
            Preset::Scientist => "Naukowiec",
            Preset::Merchant => "Kupiec",
            Preset::Builder => "Budowniczy",
            Preset::Random => "Losowy",
        }
    }

    /// Polish plain-language description.
    pub fn description(self) -> &'static str {
        match self {
            Preset::Balanced => {
                "Domyślny bot: waży wszystkie źródła punktów tak, jak go dostrojono."
            }
            Preset::Warrior => {
                "Stawia na tarcze i wojny z sąsiadami, a naukę i handel traktuje po macoszemu."
            }
            Preset::Scientist => {
                "Zbiera symbole nauki i łańcuchy budowli, żeby domknąć komplety."
            }
            Preset::Merchant => {
                "Gromadzi monety, kupuje surowce od sąsiadów po zniżkach i buduje gildie."
            }
            Preset::Builder => {
                "Rozbudowuje cuda świata i produkcję surowców, buduje łańcuchami i myśli o dalszej przyszłości."
            }
            Preset::Random => "Wybiera losowo jedno z dozwolonych posunięć.",
        }
    }

    /// The weights of the preset, `None` for [`Preset::Random`].
    pub fn personality(self) -> Option<Personality> {
        let d = Personality::default();
        match self {
            Preset::Balanced => Some(d),
            Preset::Warrior => Some(Personality {
                military: 2.2,
                science: 0.6,
                coins: 0.7,
                trade: 0.7,
                ..d
            }),
            Preset::Scientist => Some(Personality {
                science: 2.5,
                chains: 1.6,
                military: 0.5,
                ..d
            }),
            Preset::Merchant => Some(Personality {
                coins: 2.5,
                trade: 2.0,
                guilds: 2.0,
                military: 0.7,
                production: 0.8,
                ..d
            }),
            Preset::Builder => Some(Personality {
                wonders: 2.5,
                production: 1.5,
                chains: 1.5,
                future_discount: 0.7,
                military: 0.7,
                ..d
            }),
            Preset::Random => None,
        }
    }

    /// An agent playing this style.
    pub fn agent(self, seed: u64) -> Box<dyn Agent<CivDraft>> {
        match self.personality() {
            Some(p) => Box::new(HeuristicAgent::with_personality(seed, p)),
            None => Box::new(RandomAgent::new(seed)),
        }
    }
}

/// Greedy one-ply heuristic agent for civ-draft.
#[derive(Clone, Debug)]
pub struct HeuristicAgent {
    rng: Rng,
    personality: Personality,
}

impl HeuristicAgent {
    /// The balanced default bot.
    pub fn new(seed: u64) -> Self {
        Self::with_personality(seed, Personality::default())
    }

    pub fn with_personality(seed: u64, personality: Personality) -> Self {
        HeuristicAgent {
            rng: Rng::seed_from_u64(seed),
            personality,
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
            let bonus = apply_own(&mut s, p, action, &self.personality);
            let value = evaluate_with(&s, p, &self.personality) + bonus;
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
fn apply_own(s: &mut CivDraft, p: PlayerId, action: Action, w: &Personality) -> f64 {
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
                3.0 * w.wonders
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
/// the start and `0.0` on the last turn, shaped by the personality's
/// `future_discount` exponent.
fn future(s: &CivDraft, w: &Personality) -> f64 {
    let played = (s.age as f64 - 1.0) * 6.0 + s.turn.min(6) as f64;
    let f = ((GAME_TURNS - played) / (GAME_TURNS - 1.0)).clamp(0.0, 1.0);
    // `powf(1.0)` is skipped so the default stays bit for bit the same.
    if w.future_discount == 1.0 {
        f
    } else {
        f.powf(w.future_discount)
    }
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

/// Heuristic value of the position for player `p` with the default
/// personality.
pub fn evaluate(s: &CivDraft, p: PlayerId) -> f64 {
    evaluate_with(s, p, &Personality::default())
}

/// Heuristic value of the position for player `p` under personality `w`.
pub fn evaluate_with(s: &CivDraft, p: PlayerId, w: &Personality) -> f64 {
    let f = future(s, w);
    let sc = score::best_score(s, p);
    let ps = &s.players[p];
    // Points now, with a smooth treasury instead of the rounded one.
    let mut v = (sc.total - sc.treasury) as f64 + ps.coins.max(0) as f64 / 3.0;
    // Coins also pay for trading later.
    v += ps.coins.clamp(0, 8) as f64 * 0.3 * f * w.coins;
    v += production_value(s, p) * 1.2 * f * w.production;
    v += military_projection(s, p) * w.military;
    // Guild points count at face value in `sc.total`; weight the surplus.
    v += (w.guilds - 1.0) * sc.guilds as f64;
    let mut symbols = 0.0;
    for e in s.effects(p) {
        match e {
            Effect::Science { .. } | Effect::ScienceChoice => symbols += 1.0,
            Effect::TradeDiscount { resources, sides } => {
                v += 0.6 * (resources.len() * sides.len()) as f64 * f * w.trade;
            }
            Effect::FreeBuildOncePerAge => v += 4.0 * f * w.wonders,
            Effect::PlaySeventhCard => v += 2.5 * f * w.wonders,
            _ => {}
        }
    }
    // Science points grow with the square of the symbols: reward collecting.
    v += symbols * 1.5 * f * w.science;
    // Open chains make later cards free.
    for &c in &ps.built {
        for &t in &card(c).chain_to {
            if card(t).age > s.age && !s.owns_structure(p, t) {
                v += w.chains;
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
