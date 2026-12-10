//! Per-game adapters: everything the room needs from a game, behind one
//! trait, so rooms of several games share seats, lobby and transport.
//!
//! - [`GameConfig`]: the parsed room settings of one game, the list of games
//!   (`GET /api/games`) and the factory of running matches,
//! - [`Match`]: one running game with its bots: actions from JSON, per-seat
//!   messages (built from the engine view of that seat only) and bot moves.
//!
//! Adding a game means one module with a `Match` implementation plus a
//! variant of [`GameConfig`].

mod civ;
mod wire;
pub(crate) mod wire_bundle;

use crate::cards::CardSource;
use crate::protocol::{CreateRoom, ErrorCode, Sides};
use crate::room::RoomError;
use engine::PlayerId;
use serde_json::{json, Value};
use std::any::Any;
use std::fmt::Debug;
use wire_coop::MissionSet;

pub use civ::CivMatch;
pub use wire::WireMatch;

/// Game id of the card-drafting civilization game.
pub const CIV_DRAFT: &str = "civ-draft";
/// Game id of the cooperative wire-cutting deduction game.
pub const WIRE_COOP: &str = "wire-coop";

/// A running game of one room, with its bots.
pub trait Match: Send + Debug {
    /// Seats that must choose now; empty once the game is over.
    fn to_act(&self) -> Vec<PlayerId>;

    /// Records and, when the game is ready for it, resolves the move of
    /// `seat` (already known to be in [`Match::to_act`]).
    fn act(&mut self, seat: PlayerId, mv: &Value) -> Result<(), RoomError>;

    /// Whether a bot has to move now and the game has not done so yet. Games
    /// whose bots always answer at once (`civ-draft`) never have bot work
    /// left.
    fn has_bot_work(&self) -> bool;

    /// Plays one bot move; the room calls it after a short delay so humans
    /// can follow.
    fn bot_move(&mut self);

    /// The messages for `seat`: its `state`, plus `game_over` once the game
    /// ended. Built from that seat's engine view only.
    fn messages(&self, seat: PlayerId) -> Vec<Value>;

    fn as_any(&self) -> &dyn Any;
}

/// Wire Co-op settings of a room.
#[derive(Clone, Debug, PartialEq)]
pub struct WireSetup {
    pub mission: wire_coop::data::Mission,
    pub equipment: Vec<String>,
    /// Fixed deal; random when absent.
    pub seed: Option<u64>,
}

/// Parsed, validated game settings of a room.
#[derive(Clone, Debug, PartialEq)]
pub enum GameConfig {
    CivDraft { sides: Sides },
    WireCoop(WireSetup),
}

fn bad<T>(message: impl Into<String>) -> Result<T, RoomError> {
    Err(RoomError::new(ErrorCode::BadRequest, message))
}

impl GameConfig {
    /// Validates a create-room request: game id, seat count, bots and the
    /// game's own settings.
    pub fn parse(req: &CreateRoom) -> Result<GameConfig, RoomError> {
        Self::parse_with_missions(req, &MissionSet::available())
    }

    pub(crate) fn parse_with_missions(
        req: &CreateRoom,
        missions: &MissionSet,
    ) -> Result<GameConfig, RoomError> {
        let game = match (&req.game, &req.ruleset) {
            (Some(g), Some(r)) if g != r => return bad("`game` and `ruleset` differ"),
            (Some(g), _) | (None, Some(g)) => g.as_str(),
            (None, None) => CIV_DRAFT,
        };
        let (config, min, max) = match game {
            CIV_DRAFT => {
                if req.config.is_some() {
                    return bad("civ-draft takes no `config` (use `sides`)");
                }
                let (min, max) = civ::player_range();
                (
                    GameConfig::CivDraft {
                        sides: req.sides.unwrap_or_default(),
                    },
                    min,
                    max,
                )
            }
            WIRE_COOP => {
                if req.sides.is_some() {
                    return bad("wire-coop takes no `sides`");
                }
                let setup = wire::parse_setup(req.config.as_ref(), missions)?;
                let (min, max) = (setup.mission.players.min, setup.mission.players.max);
                (GameConfig::WireCoop(setup), min, max)
            }
            other => return bad(format!("unknown game {other:?}")),
        };
        if !(min..=max).contains(&req.seats) {
            return bad(format!("seats must be {min} to {max}"));
        }
        let mut bots = req.bots.clone();
        bots.sort_unstable();
        bots.dedup();
        if bots.len() != req.bots.len() || bots.iter().any(|&b| b >= req.seats) {
            return bad("bots must be distinct seat indices");
        }
        if bots.len() == req.seats {
            return bad("at least one seat must be human");
        }
        Ok(config)
    }

    /// The game id (`"civ-draft"`, `"wire-coop"`).
    pub fn id(&self) -> &'static str {
        match self {
            GameConfig::CivDraft { .. } => CIV_DRAFT,
            GameConfig::WireCoop(_) => WIRE_COOP,
        }
    }

    /// Wonder sides, for `civ-draft` rooms only.
    pub fn sides(&self) -> Option<Sides> {
        match self {
            GameConfig::CivDraft { sides } => Some(*sides),
            GameConfig::WireCoop(_) => None,
        }
    }

    /// Public game settings for the room info; `None` when the game has no
    /// settings beyond `sides`. The seed is never part of it.
    pub fn public_config(&self) -> Option<Value> {
        match self {
            GameConfig::CivDraft { .. } => None,
            GameConfig::WireCoop(w) => Some(json!({
                "mission": w.mission.id,
                "equipment": w.equipment,
            })),
        }
    }

    /// Starts a game; `bots[seat]` tells which seats a bot plays. `seed` is
    /// the room seed (a wire-coop room may fix its own). A `civ-draft` game
    /// leases its building cards from `cards`.
    pub fn start(
        &self,
        bots: &[bool],
        seed: u64,
        cards: &CardSource,
    ) -> Result<Box<dyn Match>, RoomError> {
        Ok(match self {
            GameConfig::CivDraft { sides } => {
                Box::new(CivMatch::new(*sides, bots, seed, cards.lease())?)
            }
            GameConfig::WireCoop(w) => Box::new(WireMatch::new(w, bots, seed)?),
        })
    }
}

/// `GET /api/games`: the games a room can be created for.
pub fn list() -> Value {
    list_with_missions(&wire_bundle::WireCatalog::builtin())
}

pub(crate) fn list_with_missions(missions: &wire_bundle::WireCatalog) -> Value {
    let (min, max) = civ::player_range();
    json!({
        "games": [
            {
                "id": CIV_DRAFT,
                "name": "9 Twarzy Grupy",
                "players": {"min": min, "max": max},
                "options": {"sides": ["A", "B", "random"]},
            },
            wire::describe(missions),
        ]
    })
}
