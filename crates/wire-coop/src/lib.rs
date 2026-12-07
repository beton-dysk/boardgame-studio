//! Wire Co-op: an original engine for the generic mechanics of a cooperative
//! wire-cutting deduction game for 2-5 players.
//!
//! The wires sit on four sorted stands dealt round the table (two stands per
//! player with two players, the captain holds two with three); players name
//! own wires to cut the wires of the others; the team shares a failure
//! counter. The crate has no I/O (it also builds for WebAssembly):
//!
//! - [`data`]: the wire registry, mission, equipment and helper formats
//!   (JSON, string keys; missions, equipment and helpers are data, no Rust
//!   changes needed),
//! - [`game`]: the rules, as an [`engine::Game`],
//! - [`knowledge`]: deduction from a view (domains, sampling, determinize),
//! - [`bot`]: [`DeductionAgent`] and the random baseline,
//! - [`sim`]: batch simulation; the `wire-sim` binary prints the statistics.

pub mod bot;
pub mod data;
pub mod game;
pub mod knowledge;
pub mod lab;
pub mod sim;

pub use bot::{DeductionAgent, RandomAgent};
pub use data::{
    Ability, CutCondition, DataError, Effect, Equipment, EquipmentSet, EventsDef, GoalDef, Helper,
    HelperEffect, HelperSet, MarkValue, Mission, MissionCard, MissionSet, Registry, RulesDef,
    SetupDef, Toggles, Unlock, WireType,
};
pub use game::{
    stand_count, stand_owners, Action, CardSide, Config, DieRoll, EquipmentStatus, Event, Goal,
    HelperCard, LossCause, Mark, ModuleState, Outcome, Peek, Rules, Slot, SlotRef, SlotState,
    SlotView, StandId, StreakState, Track, TrackNumber, TrackSpecial, Trigger, UnlockProgress,
    View, WireCoop, WireError, WireId, TOKENS_PER_VALUE, TRACK_VALUES,
};
pub use lab::{Risk, WireCoopLab, GAME_ID};
