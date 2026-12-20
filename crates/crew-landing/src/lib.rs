//! Crew Landing: an original engine for the generic mechanics of a cooperative
//! two-player dice game about landing an airliner.
//!
//! The pilot (seat 0) and the copilot (seat 1) roll four private dice each
//! round and place them in turn on a shared control panel. The team wins if,
//! after the last round, the plane stands level at the airport with a clear
//! approach, everything deployed and a speed the brakes can handle. The crate
//! has no I/O (it also builds for WebAssembly):
//!
//! - [`scenario`]: the approach and altitude tracks (JSON, the field names of
//!   the card-forge track model),
//! - [`game`]: the base rules, traffic dice and turns, as an [`engine::Game`],
//! - [`modules`]: wind, kerosene, kerosene leak, intern and ice brakes.
//!
//! Take-off scenarios are refused. The other features of the format (skills,
//! real time, alarm, silence, turbulence, bad visibility) are accepted and
//! reported as unsupported.

pub mod game;
pub mod modules;
pub mod scenario;

pub use engine::RandomAgent;
pub use game::{
    Action, Board, CrewError, CrewLanding, Landing, LossCause, Outcome, Phase, PlacedDie, Slot,
    View, COPILOT, DICE_PER_SEAT, MAX_COFFEE, PILOT, SEATS,
};
pub use modules::{
    Modules, Unsupported, ICE_VALUES, INTERN_TOKENS, KEROSENE_IDLE_BURN, KEROSENE_START, WIND_DIAL,
};
pub use scenario::{
    AltitudeSpace, AltitudeTrack, ApproachSpace, ApproachTrack, Scenario, ScenarioError,
    TrackModule, PLANE_SUPPLY,
};
