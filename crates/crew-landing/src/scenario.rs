//! Flight scenario: the approach track and the altitude track.
//!
//! The JSON field names and the space order are those of the card-forge track
//! model (`src/tracks/model.ts`), which also covers the links of the community
//! track generator:
//!
//! - `approach.spaces[0]` is the **airport**, the last entry is where the
//!   flight starts. The engine counts *positions* from the start instead, see
//!   [`Scenario::space`].
//! - `altitude.spaces[0]` is the first round, the last entry is the landing
//!   round.
//!
//! `turns` lists the axis values allowed when the plane leaves or crosses a
//! space, index `0..5` = axis `-2..=2` (negative: tilted toward the pilot).

use engine::PlayerId;
use serde::{Deserialize, Serialize};
use std::fmt::{self, Display};

use crate::game::{COPILOT, PILOT};

/// Smallest and largest number of spaces of a track.
pub const MIN_SPACES: usize = 2;
pub const MAX_SPACES: usize = 12;
/// Most planes or traffic dice printed on one approach space.
pub const MAX_PER_SPACE: u8 = 3;
/// Plane tokens in the game: on the track and in the reserve together.
pub const PLANE_SUPPLY: u8 = 12;

/// Advanced modules a scenario may ask for, see [`crate::modules`]. `Realtime`
/// is not part of the card-forge list; the others not played are the skills.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TrackModule {
    Skill1,
    Skill2,
    Ice,
    Intern,
    Fuel,
    Leak,
    Wind,
    Realtime,
}

/// One space of the approach track.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct ApproachSpace {
    /// Planes on the space at setup.
    pub planes: u8,
    /// Traffic dice rolled when a round starts on this space.
    pub traffic_dice: u8,
    /// Allowed axis values when leaving or crossing the space. No entry set
    /// means no restriction.
    pub turns: [bool; 5],
    /// Unused by the base rules.
    pub alarm: bool,
    /// Unused by the base rules.
    pub silence: bool,
}

impl Default for ApproachSpace {
    fn default() -> Self {
        ApproachSpace {
            planes: 0,
            traffic_dice: 0,
            turns: [true; 5],
            alarm: false,
            silence: false,
        }
    }
}

impl ApproachSpace {
    /// True if a plane with this axis value (`-2..=2`) may leave the space.
    pub fn allows_axis(&self, axis: i8) -> bool {
        if !self.turns.contains(&true) {
            return true;
        }
        usize::try_from(axis + 2)
            .ok()
            .and_then(|i| self.turns.get(i))
            .is_some_and(|&allowed| allowed)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct ApproachTrack {
    pub name: String,
    pub code: String,
    pub color: Option<String>,
    pub take_off: bool,
    pub modules: Vec<TrackModule>,
    /// Index 0 is the airport, the last entry the start.
    pub spaces: Vec<ApproachSpace>,
}

/// One space of the altitude track, i.e. one round.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct AltitudeSpace {
    /// The team gets a reroll token when this round starts.
    pub reroll: bool,
    /// Unused by the base rules.
    pub turbulence: bool,
    /// Unused by the base rules.
    pub bad_visibility: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct AltitudeTrack {
    pub code: String,
    pub take_off: bool,
    /// The copilot, not the pilot, starts the landing round.
    pub copilot_lands: bool,
    /// Index 0 is the first round.
    pub spaces: Vec<AltitudeSpace>,
}

/// A scenario: one approach track and one altitude track.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scenario {
    pub approach: ApproachTrack,
    pub altitude: AltitudeTrack,
}

/// Invalid scenario data.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScenarioError(pub String);

impl Display for ScenarioError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid scenario: {}", self.0)
    }
}

impl std::error::Error for ScenarioError {}

impl Default for Scenario {
    /// An original training scenario: seven spaces, seven rounds.
    fn default() -> Self {
        let space = |planes, traffic_dice| ApproachSpace {
            planes,
            traffic_dice,
            ..ApproachSpace::default()
        };
        let round = |reroll| AltitudeSpace {
            reroll,
            ..AltitudeSpace::default()
        };
        Scenario {
            approach: ApproachTrack {
                name: "Training".into(),
                code: "TRN".into(),
                // Airport first, start last.
                spaces: vec![
                    space(1, 0),
                    space(2, 0),
                    space(1, 0),
                    space(0, 1),
                    space(1, 0),
                    space(0, 0),
                    space(0, 0),
                ],
                ..ApproachTrack::default()
            },
            altitude: AltitudeTrack {
                code: "TRN".into(),
                spaces: [true, false, false, false, true, false, false]
                    .map(round)
                    .to_vec(),
                ..AltitudeTrack::default()
            },
        }
    }
}

impl Scenario {
    /// Parses and validates a JSON scenario.
    pub fn from_json(json: &str) -> Result<Self, ScenarioError> {
        let scenario: Scenario =
            serde_json::from_str(json).map_err(|e| ScenarioError(e.to_string()))?;
        scenario.validate()?;
        Ok(scenario)
    }

    /// Checks track lengths, per-space counts and the plane supply.
    pub fn validate(&self) -> Result<(), ScenarioError> {
        let fail = |message: String| Err(ScenarioError(message));
        for (track, len) in [
            ("approach", self.approach.spaces.len()),
            ("altitude", self.altitude.spaces.len()),
        ] {
            if !(MIN_SPACES..=MAX_SPACES).contains(&len) {
                return fail(format!(
                    "the {track} track needs {MIN_SPACES} to {MAX_SPACES} spaces, got {len}"
                ));
            }
        }
        for (i, s) in self.approach.spaces.iter().enumerate() {
            if s.planes > MAX_PER_SPACE || s.traffic_dice > MAX_PER_SPACE {
                return fail(format!(
                    "approach space {i} has more than {MAX_PER_SPACE} planes or traffic dice"
                ));
            }
        }
        let planes: u32 = self
            .approach
            .spaces
            .iter()
            .map(|s| u32::from(s.planes))
            .sum();
        if planes > PLANE_SUPPLY.into() {
            return fail(format!(
                "{planes} planes on the approach, the supply is {PLANE_SUPPLY}"
            ));
        }
        Ok(())
    }

    /// Number of rounds (altitude spaces).
    pub fn rounds(&self) -> usize {
        self.altitude.spaces.len()
    }

    /// Position of the airport, counted from the start (position 0).
    pub fn airport(&self) -> usize {
        self.approach.spaces.len() - 1
    }

    /// The approach space at `position`, counted from the start. Panics beyond
    /// the airport.
    pub fn space(&self, position: usize) -> &ApproachSpace {
        &self.approach.spaces[self.airport() - position]
    }

    /// Who places the first die of round `round` (0 is the first round).
    /// The generator's rule works on its ground-first index
    /// `g = rounds - 1 - round`: copilot iff `g % 2 == (copilot_lands ? 0 : 1)`.
    pub fn first_player(&self, round: usize) -> PlayerId {
        let rounds = self.altitude.spaces.len();
        let g = rounds.saturating_sub(1).saturating_sub(round);
        let copilot_parity = usize::from(!self.altitude.copilot_lands);
        if g % 2 == copilot_parity {
            COPILOT
        } else {
            PILOT
        }
    }
}
