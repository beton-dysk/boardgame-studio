//! Generic simulation lab over any game.
//!
//! A game plugs in by implementing [`GameLab`]; everything else (scenario
//! expansion with fair seat rotation, batch running, statistics and Polish
//! verdicts) is game-agnostic and lives here. This crate must stay free of
//! game-specific code and of I/O.

pub mod schema;
pub mod stats;
pub mod verdict;

pub use engine::{Trace, TraceStep};
pub use schema::{
    Choice, MetricDef, OptionField, OptionKind, OutcomeKind, PlayersRange, Profile, Schema,
};
pub use stats::{compare, summarize, Comparison, Summary};

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Seed of game `index` in a batch started with `seed`.
pub fn game_seed(seed: u64, index: u64) -> u64 {
    seed.wrapping_mul(0x9E37_79B9_7F4A_7C15)
        .wrapping_add(index.wrapping_mul(0xD1B5_4A32_D192_ED03))
        .wrapping_add(index)
}

/// A batch of games to simulate.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Scenario {
    /// Game id, see [`GameLab::id`].
    pub game: String,
    pub players: usize,
    /// Game options (keyed by `OptionField::id`).
    #[serde(default)]
    pub options: serde_json::Value,
    /// Profile id per seat (`players` entries).
    pub profiles: Vec<String>,
    /// Rotate the profile list by the game index, so every profile sits in
    /// every seat equally often and seat advantages cancel out.
    #[serde(default)]
    pub seat_rotation: bool,
    pub games: u64,
    pub seed: u64,
}

impl Scenario {
    /// Seed of game `index` of this scenario.
    pub fn game_seed(&self, index: u64) -> u64 {
        game_seed(self.seed, index)
    }

    /// Profile per seat in game `index`: with rotation, seat `s` plays
    /// `profiles[(s + index) % n]`.
    pub fn seat_profiles(&self, index: u64) -> Vec<String> {
        let n = self.profiles.len();
        if !self.seat_rotation || n == 0 {
            return self.profiles.clone();
        }
        let shift = (index % n as u64) as usize;
        (0..n)
            .map(|s| self.profiles[(s + shift) % n].clone())
            .collect()
    }

    /// Checks the scenario against the game's schema.
    pub fn validate(&self, schema: &Schema) -> Result<(), String> {
        if self.game != schema.game {
            return Err(format!("scenario is for game {}, not {}", self.game, schema.game));
        }
        if self.players < schema.players.min || self.players > schema.players.max {
            return Err(format!(
                "players must be {}..={}",
                schema.players.min, schema.players.max
            ));
        }
        if self.profiles.len() != self.players {
            return Err("need exactly one profile per seat".into());
        }
        if let Some(p) = self
            .profiles
            .iter()
            .find(|p| !schema.profiles.iter().any(|d| &d.id == *p))
        {
            return Err(format!("unknown profile {p}"));
        }
        if self.games == 0 {
            return Err("games must be positive".into());
        }
        Ok(())
    }
}

/// Result of one simulated game.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GameRecord {
    pub seed: u64,
    /// Index in the batch (set by [`run_batch`]).
    #[serde(default)]
    pub index: u64,
    /// Profile id per seat actually used (set by [`run_batch`]).
    #[serde(default)]
    pub profiles: Vec<String>,
    /// Final score per seat (empty if the game failed before the end).
    pub scores: Vec<i32>,
    /// Metric id -> value, per seat.
    pub metrics: Vec<BTreeMap<String, f64>>,
    /// Winning seats (ties list several). Coop: all seats on a win, none on
    /// a loss.
    pub winners: Vec<usize>,
    /// Short outcome tag; for coop games the loss cause.
    pub outcome: String,
    /// Number of decision steps played.
    pub steps: usize,
    /// Set when the game failed (illegal move, rule error, ...).
    pub error: Option<String>,
    /// Set when the game hit the step limit (also counted as an error).
    #[serde(default)]
    pub step_limit: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trace: Option<Trace>,
    /// Game-specific data to draw a replay step by step. Like `trace`, set
    /// only for traced games, and only by games that support it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frames: Option<serde_json::Value>,
}

impl GameRecord {
    /// A record of a game that failed with `error`.
    pub fn failed(seed: u64, steps: usize, error: String, step_limit: bool) -> Self {
        GameRecord {
            seed,
            index: 0,
            profiles: Vec::new(),
            scores: Vec::new(),
            metrics: Vec::new(),
            winners: Vec::new(),
            outcome: "error".into(),
            steps,
            error: Some(error),
            step_limit,
            trace: None,
            frames: None,
        }
    }

    /// True if the game ended normally.
    pub fn completed(&self) -> bool {
        self.error.is_none()
    }
}

/// What a game must provide to be simulated. Object safe, so a registry can
/// hold `Box<dyn GameLab>`.
pub trait GameLab: Send + Sync {
    /// Stable game id.
    fn id(&self) -> &'static str;

    /// Options, profiles and metrics of the game.
    fn describe(&self) -> Schema;

    /// Plays one game of `scenario` with `seed`. `scenario.profiles` already
    /// holds the per-seat profiles of this game (rotation applied). Failures
    /// are reported in the record, never by panicking. The implementation
    /// fills `trace` and `frames` only if `trace` is true.
    fn run_game(&self, scenario: &Scenario, seed: u64, trace: bool) -> GameRecord;
}

/// Plays game `index` of `scenario`: rotates profiles, derives the seed and
/// stamps the record with `index` and the seat profiles.
pub fn run_one(lab: &dyn GameLab, scenario: &Scenario, index: u64, trace: bool) -> GameRecord {
    let profiles = scenario.seat_profiles(index);
    let mut per_game = scenario.clone();
    per_game.profiles = profiles.clone();
    let mut record = lab.run_game(&per_game, scenario.game_seed(index), trace);
    record.index = index;
    record.profiles = profiles;
    record
}

/// Plays all games of `scenario` in order.
pub fn run_batch(lab: &dyn GameLab, scenario: &Scenario) -> Vec<GameRecord> {
    (0..scenario.games)
        .map(|i| run_one(lab, scenario, i, false))
        .collect()
}
