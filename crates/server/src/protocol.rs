//! Wire format: JSON messages over the WebSocket and the REST bodies.
//! Documented in `docs/protocol.md`; keep both in sync.

use civ_draft::data::CardId;
use civ_draft::{Action, CivDraft, Payment, ScoreBreakdown, View};
use engine::PlayerId;
use serde::{Deserialize, Serialize};

/// Game id of `civ-draft` (the default game of a room).
pub const RULESET_CIV_DRAFT: &str = crate::games::CIV_DRAFT;

/// How a build is paid, in a [`Move`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Pay {
    /// The card's coin cost plus `left`/`right` coins to the neighbours.
    Trade,
    /// Free through a chain.
    Chain,
    /// Free through the once-per-age wonder power.
    Free,
}

/// Client-friendly form of a civ-draft action. Maps 1:1 to
/// [`civ_draft::Action`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Move {
    Build {
        card: CardId,
        pay: Pay,
        #[serde(default)]
        left: u8,
        #[serde(default)]
        right: u8,
    },
    Wonder {
        card: CardId,
        #[serde(default)]
        left: u8,
        #[serde(default)]
        right: u8,
    },
    Discard {
        card: CardId,
    },
    BuildDiscard {
        card: CardId,
    },
}

impl From<Action> for Move {
    fn from(a: Action) -> Self {
        match a {
            Action::Build { card, payment } => match payment {
                Payment::Trade { left, right } => Move::Build {
                    card,
                    pay: Pay::Trade,
                    left,
                    right,
                },
                Payment::Chain => Move::Build {
                    card,
                    pay: Pay::Chain,
                    left: 0,
                    right: 0,
                },
                Payment::FreeBuild => Move::Build {
                    card,
                    pay: Pay::Free,
                    left: 0,
                    right: 0,
                },
            },
            Action::Wonder { card, left, right } => Move::Wonder { card, left, right },
            Action::Discard { card } => Move::Discard { card },
            Action::BuildFromDiscard { card } => Move::BuildDiscard { card },
        }
    }
}

impl From<Move> for Action {
    fn from(m: Move) -> Self {
        match m {
            Move::Build {
                card,
                pay,
                left,
                right,
            } => Action::Build {
                card,
                payment: match pay {
                    Pay::Trade => Payment::Trade { left, right },
                    Pay::Chain => Payment::Chain,
                    Pay::Free => Payment::FreeBuild,
                },
            },
            Move::Wonder { card, left, right } => Action::Wonder { card, left, right },
            Move::Discard { card } => Action::Discard { card },
            Move::BuildDiscard { card } => Action::BuildFromDiscard { card },
        }
    }
}

/// A legal move plus the total coins it costs (card or stage coin cost
/// plus the coins paid to the neighbours).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct LegalMove {
    #[serde(flatten)]
    pub mv: Move,
    pub coins: u16,
}

impl LegalMove {
    pub fn new(game: &CivDraft, player: PlayerId, action: Action) -> Self {
        let coins = match action {
            Action::Build {
                card,
                payment: Payment::Trade { left, right },
            } => civ_draft::data::card(card).cost.coins as u16 + left as u16 + right as u16,
            Action::Wonder { left, right, .. } => {
                game.next_stage(player).map_or(0, |s| s.cost.coins as u16)
                    + left as u16
                    + right as u16
            }
            _ => 0,
        };
        LegalMove {
            mv: action.into(),
            coins,
        }
    }
}

/// Wonder side setting of a room.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Sides {
    #[serde(rename = "A")]
    A,
    #[serde(rename = "B")]
    B,
    #[default]
    #[serde(rename = "random")]
    Random,
}

impl From<Sides> for civ_draft::SidePolicy {
    fn from(s: Sides) -> Self {
        match s {
            Sides::A => civ_draft::SidePolicy::A,
            Sides::B => civ_draft::SidePolicy::B,
            Sides::Random => civ_draft::SidePolicy::Random,
        }
    }
}

/// `POST /api/rooms` body.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreateRoom {
    /// Game id: `civ-draft` (default) or `wire-coop`.
    #[serde(default)]
    pub game: Option<String>,
    /// Older name of `game`; accepted for existing clients.
    #[serde(default)]
    pub ruleset: Option<String>,
    /// Number of seats; the range depends on the game (and mission).
    pub seats: usize,
    /// Seat indices played by bots.
    #[serde(default)]
    pub bots: Vec<usize>,
    /// Wonder board sides (`civ-draft` only).
    #[serde(default)]
    pub sides: Option<Sides>,
    /// Game settings (`wire-coop`: `mission`, `equipment`, `seed`).
    #[serde(default)]
    pub config: Option<serde_json::Value>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SeatKind {
    Human,
    Bot,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RoomStatus {
    Lobby,
    Playing,
    Over,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SeatInfo {
    pub seat: usize,
    pub kind: SeatKind,
    /// A human has claimed the seat (always true for bots).
    pub taken: bool,
    /// A client is connected to the seat (always false for bots).
    pub connected: bool,
    pub name: Option<String>,
}

/// Public room information (`GET /api/rooms/{code}` and the `room` message).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RoomInfo {
    pub room: String,
    /// Game id. `ruleset` repeats it for older clients.
    pub game: String,
    pub ruleset: String,
    /// Wonder board sides (`civ-draft` rooms only).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sides: Option<Sides>,
    /// Public game settings (`wire-coop` rooms: mission and equipment ids).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub config: Option<serde_json::Value>,
    pub status: RoomStatus,
    /// Seat allowed to start the game.
    pub host: Option<usize>,
    pub seats: Vec<SeatInfo>,
}

/// Client → server messages.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientMsg {
    Join {
        room: String,
        #[serde(default)]
        token: Option<String>,
        #[serde(default)]
        name: Option<String>,
    },
    Start,
    Act {
        /// The move; its shape depends on the game of the room.
        #[serde(rename = "move")]
        mv: serde_json::Value,
    },
}

/// Per-player game state, sent after every change.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct StateMsg {
    /// Number of resolved steps (joint actions) so far.
    pub step: u64,
    /// The engine view of the receiving seat only.
    pub view: View,
    /// Legal moves of the receiving seat; empty when it does not act.
    pub legal: Vec<LegalMove>,
    /// Seats that still have to choose in the current step.
    pub waiting: Vec<PlayerId>,
    /// The receiving seat's current choice, which it may still change.
    pub chosen: Option<Move>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    BadRequest,
    NotFound,
    RoomNotFound,
    RoomFull,
    GameStarted,
    NotJoined,
    AlreadyJoined,
    NotHost,
    NotRunning,
    NotYourTurn,
    IllegalMove,
    Replaced,
    TooManyRooms,
}

/// Server → client messages.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerMsg {
    Joined {
        room: String,
        seat: PlayerId,
        token: String,
    },
    Room(RoomInfo),
    State(StateMsg),
    GameOver {
        scores: Vec<ScoreBreakdown>,
        winners: Vec<PlayerId>,
    },
    Error {
        code: ErrorCode,
        message: String,
    },
}

impl ServerMsg {
    pub fn error(code: ErrorCode, message: impl Into<String>) -> Self {
        ServerMsg::Error {
            code,
            message: message.into(),
        }
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("serializable message")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moves_round_trip_through_actions() {
        let actions = [
            Action::Build {
                card: 3,
                payment: Payment::Trade { left: 1, right: 2 },
            },
            Action::Build {
                card: 4,
                payment: Payment::Chain,
            },
            Action::Build {
                card: 5,
                payment: Payment::FreeBuild,
            },
            Action::Wonder {
                card: 6,
                left: 0,
                right: 2,
            },
            Action::Discard { card: 7 },
            Action::BuildFromDiscard { card: 8 },
        ];
        for a in actions {
            let m: Move = a.into();
            let json = serde_json::to_string(&m).unwrap();
            let back: Move = serde_json::from_str(&json).unwrap();
            assert_eq!(Action::from(back), a, "{json}");
        }
    }

    #[test]
    fn client_messages_parse() {
        let m: ClientMsg = serde_json::from_str(
            r#"{"type":"act","move":{"kind":"build","card":12,"pay":"trade","left":0,"right":2}}"#,
        )
        .unwrap();
        assert_eq!(
            m,
            ClientMsg::Act {
                mv: serde_json::json!({
                    "kind": "build", "card": 12, "pay": "trade", "left": 0, "right": 2
                })
            }
        );
        let m: ClientMsg = serde_json::from_str(r#"{"type":"join","room":"abcde"}"#).unwrap();
        assert!(matches!(m, ClientMsg::Join { token: None, .. }));
        assert!(serde_json::from_str::<ClientMsg>(r#"{"type":"start"}"#).is_ok());
    }

    #[test]
    fn legal_moves_serialize_flat() {
        let lm = LegalMove {
            mv: Move::Discard { card: 9 },
            coins: 0,
        };
        assert_eq!(
            serde_json::to_string(&lm).unwrap(),
            r#"{"kind":"discard","card":9,"coins":0}"#
        );
    }
}
