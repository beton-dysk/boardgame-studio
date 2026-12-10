//! Interactive table mission: a pure, I/O-free state machine for the
//! cooperative wire-defusal game. See `docs/mission-protocol.md`.

pub mod engine;

pub use engine::{
    instructions, tool_schemas, MissionEngine, MissionState, PendingAction, Phase, Player, Setup,
    ToolOutput,
};
