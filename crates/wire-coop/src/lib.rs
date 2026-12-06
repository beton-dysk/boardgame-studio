//! Wire Co-op: an original engine for the generic mechanics of a cooperative
//! wire-cutting deduction game for 2-5 players.
//!
//! Everybody holds a sorted row of face-down wires and names values they hold
//! to cut the wires of the others; the team shares a failure counter. The
//! crate has no I/O (it also builds for WebAssembly):
//!
//! - [`data`]: the wire registry and mission formats (JSON, string keys),
//! - [`game`]: the rules, as an [`engine::Game`],
//! - [`knowledge`]: deduction from a view (domains, sampling, determinize),
//! - [`bot`]: [`DeductionAgent`] and the random baseline,
//! - [`sim`]: batch simulation; the `wire-sim` binary prints the statistics.

pub mod bot;
pub mod data;
pub mod game;
pub mod knowledge;
pub mod sim;

pub use bot::{DeductionAgent, RandomAgent};
pub use data::{DataError, Mission, MissionSet, Registry, Toggles, WireType};
pub use game::{
    Action, Config, Event, LossCause, Outcome, Slot, SlotState, SlotView, View, WireCoop,
    WireError, WireId,
};
