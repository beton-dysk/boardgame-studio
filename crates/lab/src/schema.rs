//! Self-description of a game for the lab: what can be configured, which bot
//! profiles exist and which metrics a game reports. A UI can render a
//! scenario form from it without knowing anything about the game.

use serde::{Deserialize, Serialize};

/// How the game is won.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutcomeKind {
    /// Seats compete; `GameRecord::winners` lists the winning seat(s).
    #[default]
    Competitive,
    /// All seats play as one team: `winners` holds every seat on a team win
    /// and is empty on a loss; `GameRecord::outcome` names the loss cause.
    Coop,
}

/// Allowed number of players (inclusive).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayersRange {
    pub min: usize,
    pub max: usize,
}

/// One selectable value of an enum or multi option.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    pub id: String,
    /// Polish label.
    pub label: String,
}

/// Type and default of a game option.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum OptionKind {
    Enum { choices: Vec<Choice>, default: String },
    Int { min: i64, max: i64, default: i64 },
    Bool { default: bool },
    Multi { choices: Vec<Choice>, default: Vec<String> },
}

/// A game option, stored in `Scenario::options` under `id`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OptionField {
    pub id: String,
    /// Polish label.
    pub label: String,
    /// Polish plain-language help.
    pub description: String,
    #[serde(flatten)]
    pub kind: OptionKind,
}

/// A bot profile (a playing style) that can be assigned to a seat.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Profile {
    pub id: String,
    /// Polish label.
    pub label: String,
    /// Polish plain-language description.
    pub description: String,
}

/// A per-seat number a game reports besides the score.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MetricDef {
    pub id: String,
    /// Polish label.
    pub label: String,
    /// Unit text, e.g. `"szt."`; empty if none.
    pub unit: String,
    pub higher_is_better: bool,
}

/// Everything the lab needs to know about a game.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Schema {
    pub game: String,
    pub outcome: OutcomeKind,
    pub players: PlayersRange,
    pub options: Vec<OptionField>,
    pub profiles: Vec<Profile>,
    pub metrics: Vec<MetricDef>,
}

impl Schema {
    /// Label of profile `id`, or `id` itself if unknown.
    pub fn profile_label<'a>(&'a self, id: &'a str) -> &'a str {
        self.profiles
            .iter()
            .find(|p| p.id == id)
            .map_or(id, |p| p.label.as_str())
    }
}
