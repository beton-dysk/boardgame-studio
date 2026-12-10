//! Interactive table mission: a pure, I/O-free state machine for the
//! cooperative wire-defusal game ([`engine`]), in-memory sessions with
//! broadcast ([`session`]) and HTTP/WebSocket routes ([`routes`]).
//! See `docs/mission-protocol.md`.

pub mod engine;
pub mod routes;
pub mod session;

pub use engine::{
    instructions, tool_schemas, MissionEngine, MissionState, PendingAction, Phase, Player, Setup,
    ToolOutput,
};
