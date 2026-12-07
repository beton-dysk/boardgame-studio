//! Batch simulation: plays many seeded games and summarizes the results.
//!
//! Pure functions (no threads, no clock, no I/O): the `wire-sim` binary adds
//! parallelism and printing. Game `i` of a batch uses [`game_seed`]`(seed, i)`,
//! so a batch gives the same numbers however it is split over threads.

use crate::bot::{DeductionAgent, RandomAgent};
use crate::data::Mission;
use crate::game::{Config, LossCause, Outcome, WireCoop};
use engine::{play, Agent, Game};
use serde::Serialize;
use std::collections::BTreeMap;
use std::str::FromStr;

/// Which bot sits on every seat.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentKind {
    Deduction,
    Random,
}

impl AgentKind {
    pub fn as_str(self) -> &'static str {
        match self {
            AgentKind::Deduction => "deduction",
            AgentKind::Random => "random",
        }
    }
}

impl FromStr for AgentKind {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, String> {
        match s {
            "deduction" => Ok(AgentKind::Deduction),
            "random" => Ok(AgentKind::Random),
            _ => Err(format!("unknown agent `{s}` (deduction or random)")),
        }
    }
}

/// Result of one game.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GameRecord {
    pub won: bool,
    pub failures: u32,
    pub turns: u32,
    pub cause: Option<LossCause>,
}

/// Seed of game `index` in a batch started with `seed`.
pub fn game_seed(seed: u64, index: u64) -> u64 {
    seed.wrapping_mul(0x9E37_79B9_7F4A_7C15)
        .wrapping_add(index.wrapping_mul(0xD1B5_4A32_D192_ED03))
        .wrapping_add(index)
}

/// One bot per seat, with their own seeds derived from `seed`.
pub fn agents(kind: AgentKind, players: usize, seed: u64) -> Vec<Box<dyn Agent<WireCoop>>> {
    (0..players)
        .map(|p| {
            let s = seed.wrapping_mul(1_000_003).wrapping_add(p as u64 + 1);
            match kind {
                AgentKind::Deduction => {
                    Box::new(DeductionAgent::new(s)) as Box<dyn Agent<WireCoop>>
                }
                AgentKind::Random => Box::new(RandomAgent::new(s)),
            }
        })
        .collect()
}

/// Upper bound of the decision steps of a game. Every main action cuts a
/// wire or costs a failure, and free actions are limited by the card uses, one
/// announcement and one setup mark per seat: the bound is never reached.
pub fn step_bound(game: &WireCoop, players: usize) -> usize {
    let bound = 4 * game.wires.iter().map(|t| t.copies as usize).sum::<usize>()
        + 4 * game.failure_limit as usize
        + game.uses_left.iter().sum::<u32>() as usize
        + 2 * players
        + 16;
    if game.rules.has_modules() {
        // Passes, free guesses and lives that come back add steps.
        8 * (players + 1) * bound
    } else {
        bound
    }
}

/// Plays one game to the end.
pub fn run_game(
    config: &Config,
    players: usize,
    seed: u64,
    kind: AgentKind,
) -> Result<GameRecord, String> {
    let mut game = WireCoop::new_game(config, players, seed).map_err(|e| e.to_string())?;
    let mut seats = agents(kind, players, seed);
    let max_steps = step_bound(&game, players);
    play(&mut game, &mut seats, max_steps).map_err(|e| e.to_string())?;
    let (won, cause) = match game.outcome {
        Some(Outcome::Won) => (true, None),
        Some(Outcome::Lost { cause }) => (false, Some(cause)),
        None => return Err("game ended without an outcome".to_string()),
    };
    Ok(GameRecord {
        won,
        failures: game.failures,
        turns: game.turn,
        cause,
    })
}

/// Plays games `0..games` one after the other.
pub fn run_batch(
    config: &Config,
    players: usize,
    games: u64,
    seed: u64,
    kind: AgentKind,
) -> Result<Vec<GameRecord>, String> {
    (0..games)
        .map(|i| run_game(config, players, game_seed(seed, i), kind))
        .collect()
}

/// 95% Wilson score interval for `wins` out of `games`.
pub fn wilson_95(wins: u64, games: u64) -> (f64, f64) {
    if games == 0 {
        return (0.0, 1.0);
    }
    const Z: f64 = 1.959_963_984_540_054;
    let n = games as f64;
    let p = wins as f64 / n;
    let z2 = Z * Z;
    let denom = 1.0 + z2 / n;
    let centre = (p + z2 / (2.0 * n)) / denom;
    let half = Z * (p * (1.0 - p) / n + z2 / (4.0 * n * n)).sqrt() / denom;
    // The interval always contains the observed rate (rounding could miss it).
    (
        if wins == 0 {
            0.0
        } else {
            (centre - half).max(0.0)
        },
        if wins == games {
            1.0
        } else {
            (centre + half).min(1.0)
        },
    )
}

/// Statistics of a batch.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Summary {
    pub mission: String,
    pub players: usize,
    pub agent: AgentKind,
    /// Ids of the equipment cards of the team.
    pub equipment: Vec<String>,
    /// Id of the mission's goal, if it has one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub goal: Option<String>,
    /// The turn rules and event lists of the mission, if any.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub rules: Vec<String>,
    pub seed: u64,
    pub games: u64,
    pub wins: u64,
    pub win_rate: f64,
    pub ci95_low: f64,
    pub ci95_high: f64,
    pub avg_failures: f64,
    pub avg_turns: f64,
    /// Losses by cause (`failure_limit`, `hazard`, `turn_limit`, `stalemate`,
    /// and with a goal `wrong_declaration` and `goal_impossible`).
    pub losses: BTreeMap<String, u64>,
}

/// Loss causes in the order of the CSV columns.
const LOSS_CAUSES: [LossCause; 4] = [
    LossCause::FailureLimit,
    LossCause::Hazard,
    LossCause::TurnLimit,
    LossCause::Stalemate,
];

/// The columns that CSV adds when a row has a goal.
const GOAL_LOSS_CAUSES: [LossCause; 2] = [LossCause::WrongDeclaration, LossCause::GoalImpossible];

/// Summarizes the records of a batch.
pub fn summarize(
    mission: &str,
    players: usize,
    agent: AgentKind,
    seed: u64,
    records: &[GameRecord],
) -> Summary {
    let games = records.len() as u64;
    let wins = records.iter().filter(|r| r.won).count() as u64;
    let mut losses = BTreeMap::new();
    for cause in records.iter().filter_map(|r| r.cause) {
        *losses.entry(cause.as_str().to_string()).or_insert(0) += 1;
    }
    let avg = |f: fn(&GameRecord) -> u32| {
        if records.is_empty() {
            0.0
        } else {
            records.iter().map(|r| f(r) as f64).sum::<f64>() / records.len() as f64
        }
    };
    let (ci95_low, ci95_high) = wilson_95(wins, games);
    Summary {
        mission: mission.to_string(),
        players,
        agent,
        equipment: Vec::new(),
        goal: None,
        rules: Vec::new(),
        seed,
        games,
        wins,
        win_rate: if games == 0 {
            0.0
        } else {
            wins as f64 / games as f64
        },
        ci95_low,
        ci95_high,
        avg_failures: avg(|r| r.failures),
        avg_turns: avg(|r| r.turns),
        losses,
    }
}

/// Plays and summarizes a batch on the current thread.
pub fn simulate(
    config: &Config,
    players: usize,
    games: u64,
    seed: u64,
    kind: AgentKind,
) -> Result<Summary, String> {
    let records = run_batch(config, players, games, seed, kind)?;
    Ok(summarize(&config.mission.id, players, kind, seed, &records).with_config(config))
}

impl Summary {
    /// Records the equipment, the goal and the turn rules of `config` in the
    /// summary.
    pub fn with_config(mut self, config: &Config) -> Summary {
        self.equipment = config.equipment.iter().map(|c| c.id.clone()).collect();
        self.goal = config
            .mission
            .rules
            .goal
            .as_ref()
            .map(|g| g.id().to_string());
        self.rules = config.mission.rules.modules();
        self
    }
}

/// The player counts a mission is compared at: its range within 2-5.
pub fn compare_players(mission: &Mission) -> std::ops::RangeInclusive<usize> {
    mission.players.min.max(2)..=mission.players.max.min(5)
}

/// A plain-text table of summaries: mission, players, win rate, 95%
/// confidence interval, average failures and turns.
pub fn format_table(rows: &[Summary]) -> String {
    let name = |r: &Summary| {
        let tags: Vec<&str> = r.goal.iter().chain(&r.rules).map(String::as_str).collect();
        if tags.is_empty() {
            r.mission.clone()
        } else {
            format!("{} [{}]", r.mission, tags.join(", "))
        }
    };
    let width = rows
        .iter()
        .map(|r| name(r).len())
        .chain([7])
        .max()
        .unwrap_or(7);
    let mut out = format!(
        "{:<width$}  {:>7}  {:>8}  {:>17}  {:>12}  {:>9}\n",
        "mission", "players", "win rate", "95% CI", "avg failures", "avg turns"
    );
    for r in rows {
        out.push_str(&format!(
            "{:<width$}  {:>7}  {:>7.2}%  {:>6.2}% - {:>6.2}%  {:>12.2}  {:>9.1}\n",
            name(r),
            r.players,
            100.0 * r.win_rate,
            100.0 * r.ci95_low,
            100.0 * r.ci95_high,
            r.avg_failures,
            r.avg_turns
        ));
    }
    out
}

fn csv_field(s: &str) -> String {
    if s.contains([',', '"', '\n']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

/// The summaries as CSV (rates are fractions, equipment ids are joined by
/// `;`).
pub fn to_csv(rows: &[Summary]) -> String {
    let mut out = String::from(
        "mission,players,agent,equipment,games,seed,wins,win_rate,ci95_low,ci95_high,\
         avg_failures,avg_turns",
    );
    let mut causes = LOSS_CAUSES.to_vec();
    let goals = rows.iter().any(|r| r.goal.is_some());
    if goals {
        causes.extend(GOAL_LOSS_CAUSES);
    }
    for cause in &causes {
        out.push_str(&format!(",loss_{}", cause.as_str()));
    }
    if goals {
        out.push_str(",goal");
    }
    let modules = rows.iter().any(|r| !r.rules.is_empty());
    if modules {
        out.push_str(",rules");
    }
    out.push('\n');
    for r in rows {
        out.push_str(&format!(
            "{},{},{},{},{},{},{},{:.6},{:.6},{:.6},{:.4},{:.2}",
            csv_field(&r.mission),
            r.players,
            r.agent.as_str(),
            csv_field(&r.equipment.join(";")),
            r.games,
            r.seed,
            r.wins,
            r.win_rate,
            r.ci95_low,
            r.ci95_high,
            r.avg_failures,
            r.avg_turns
        ));
        for cause in &causes {
            out.push_str(&format!(",{}", r.losses.get(cause.as_str()).unwrap_or(&0)));
        }
        if goals {
            out.push_str(&format!(",{}", r.goal.as_deref().unwrap_or("")));
        }
        if modules {
            out.push_str(&format!(",{}", csv_field(&r.rules.join(";"))));
        }
        out.push('\n');
    }
    out
}
