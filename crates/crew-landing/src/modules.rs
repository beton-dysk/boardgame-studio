//! The advanced modules a scenario may switch on, and the features of the track
//! format that are not played.
//!
//! - **Wind**: a dial of 20 notches ([`WIND_DIAL`]) starts at +3. Each time the
//!   axis resolves, the dial turns by as many notches as the axis is tilted,
//!   toward the same side, even if the axis did not move. The value under the
//!   dial is added to the engine speed in every round, the last one included.
//!   The dial is symmetric around its start, so the sense of rotation does not
//!   change any speed.
//! - **Kerosene** (`fuel`): the gauge starts at 20. Either seat may put one die
//!   a round on [`Slot::Kerosene`], which burns its value at once. Without a
//!   die there, the end of the round burns 6. Reading of the gauge: 0 is still
//!   flying, the game is lost as soon as the level drops **below** 0, in any
//!   round.
//! - **Kerosene leak** (`leak`): uses the same gauge, but the slot is closed and
//!   nothing is burnt at the end of the round. Instead, resolving the engines
//!   burns the difference of the two engine dice plus 1, before the plane
//!   moves. A scenario listing both `fuel` and `leak` plays the leak.
//! - **Intern**: the tokens 1 to 6 lie face up in one shuffled row. The pilot
//!   takes from its front, the copilot from its back. Once a round each seat may
//!   put a die that differs from its next token on [`Slot::Intern`] and must
//!   place that token at once on one of its slots, as a die of that value
//!   ([`Action::Intern`]). Coffee may change the die but never the token, and
//!   the token cannot go to concentration. A token left at the end of the game
//!   loses it.
//! - **Ice brakes** (`ice`): replace the brakes with four columns (2, 3, 4, 5),
//!   each with a top slot for the pilot and a bottom slot for either seat, both
//!   taking only the column's value. The marker advances when both slots of the
//!   next column are filled in the same round; a lone die is lost. Columns are
//!   worked left to right, several a round if the dice allow. The landing speed
//!   must be below the marker (at most the value of the last finished column),
//!   and all four columns must be finished when the game ends.
//!
//! Skill cards, real time, alarm, silence, turbulence and bad visibility are not
//! played: a game lists them in [`Board::unsupported`].
//!
//! [`Slot::Kerosene`]: crate::Slot::Kerosene
//! [`Slot::Intern`]: crate::Slot::Intern
//! [`Action::Intern`]: crate::Action::Intern
//! [`Board::unsupported`]: crate::Board::unsupported

use serde::{Deserialize, Serialize};
use std::fmt::{self, Display};

use crate::scenario::{Scenario, TrackModule};

/// Speed modifiers around the wind dial; notch 0 is the starting one.
pub const WIND_DIAL: [i8; 20] = [
    3, 3, 2, 2, 1, 0, -1, -2, -2, -3, -3, -3, -2, -2, -1, 0, 1, 2, 2, 3,
];
/// Kerosene on the gauge at setup.
pub const KEROSENE_START: i8 = 20;
/// Kerosene burnt by a round without a die on the kerosene slot.
pub const KEROSENE_IDLE_BURN: u8 = 6;
/// Values of the intern tokens.
pub const INTERN_TOKENS: [u8; 6] = [1, 2, 3, 4, 5, 6];
/// Values of the ice brake columns, in the order they are finished.
pub const ICE_VALUES: [u8; 4] = [2, 3, 4, 5];

/// The notch of the wind dial after the axis resolved at tilt `axis`.
pub fn turn_wind(notch: u8, axis: i8) -> u8 {
    let notches = WIND_DIAL.len() as i16;
    (i16::from(notch) + i16::from(axis)).rem_euclid(notches) as u8
}

/// The modules in play.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Modules {
    pub wind: bool,
    pub kerosene: bool,
    pub leak: bool,
    pub intern: bool,
    pub ice_brakes: bool,
}

impl Modules {
    /// True if the kerosene gauge is on the table.
    pub fn has_gauge(&self) -> bool {
        self.kerosene || self.leak
    }

    /// True if the kerosene slot can be played.
    pub fn has_kerosene_slot(&self) -> bool {
        self.kerosene && !self.leak
    }
}

/// A feature of a scenario that the game ignores.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Unsupported {
    Skill1,
    Skill2,
    RealTime,
    Alarm,
    Silence,
    Turbulence,
    BadVisibility,
}

impl Display for Unsupported {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = match self {
            Unsupported::Skill1 => "skill1",
            Unsupported::Skill2 => "skill2",
            Unsupported::RealTime => "real time",
            Unsupported::Alarm => "alarm",
            Unsupported::Silence => "silence",
            Unsupported::Turbulence => "turbulence",
            Unsupported::BadVisibility => "bad visibility",
        };
        write!(f, "unsupported module: {name}")
    }
}

impl Scenario {
    /// The modules of either track that are played.
    pub fn modules(&self) -> Modules {
        let has = |m| self.approach.modules.contains(&m);
        Modules {
            wind: has(TrackModule::Wind),
            kerosene: has(TrackModule::Fuel),
            leak: has(TrackModule::Leak),
            intern: has(TrackModule::Intern),
            ice_brakes: has(TrackModule::Ice),
        }
    }

    /// Everything the scenario asks for that is not played, each once.
    pub fn unsupported(&self) -> Vec<Unsupported> {
        let has = |m| self.approach.modules.contains(&m);
        let approach = &self.approach.spaces;
        let altitude = &self.altitude.spaces;
        [
            (has(TrackModule::Skill1), Unsupported::Skill1),
            (has(TrackModule::Skill2), Unsupported::Skill2),
            (has(TrackModule::Realtime), Unsupported::RealTime),
            (approach.iter().any(|s| s.alarm), Unsupported::Alarm),
            (approach.iter().any(|s| s.silence), Unsupported::Silence),
            (
                altitude.iter().any(|s| s.turbulence),
                Unsupported::Turbulence,
            ),
            (
                altitude.iter().any(|s| s.bad_visibility),
                Unsupported::BadVisibility,
            ),
        ]
        .into_iter()
        .filter_map(|(present, feature)| present.then_some(feature))
        .collect()
    }
}
