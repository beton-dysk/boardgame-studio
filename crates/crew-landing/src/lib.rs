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
//! - [`game`]: the base rules, traffic dice and turns, as an [`engine::Game`].
//!
//! Take-off scenarios and the modules listed by a scenario are accepted by the
//! format but not played yet.

pub mod game;
pub mod scenario;

pub use engine::RandomAgent;
pub use game::{
    Action, Board, CrewError, CrewLanding, Landing, LossCause, Outcome, Phase, PlacedDie, Slot,
    View, COPILOT, DICE_PER_SEAT, MAX_COFFEE, PILOT, SEATS,
};
pub use scenario::{
    AltitudeSpace, AltitudeTrack, ApproachSpace, ApproachTrack, Scenario, ScenarioError,
    TrackModule, PLANE_SUPPLY,
};
