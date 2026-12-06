//! `wire-coop` adapter (Polish UI name "Kable"): a cooperative deduction game
//! played turn by turn.
//!
//! Wire types are named by their key (`"number:5"`, `"hazard:6.5"`) and
//! equipment cards by their id, so clients never depend on table positions.
//! Every `state` is built from the engine [`View`] of the receiving seat: the
//! other rows only show what is public (info tokens, cut wires) plus the
//! wires that seat peeked at. Bots move one action at a time, so a bot turn
//! with free actions shows up as several log entries.

use super::{Match, WireSetup, WIRE_COOP};
use crate::protocol::ErrorCode;
use crate::room::RoomError;
use engine::{Agent, Game, PlayerId};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::any::Any;
use wire_coop::data::DEFAULT_MISSION;
use wire_coop::{
    Action, Config, DeductionAgent, Equipment, EquipmentSet, Event, MissionSet, Outcome, SlotRef,
    View, WireCoop, WireError, WireType,
};

/// Log entries sent in a `state` (the newest ones).
const LOG_TAIL: usize = 40;

fn bad<T>(message: impl Into<String>) -> Result<T, RoomError> {
    Err(RoomError::new(ErrorCode::BadRequest, message))
}

/// The `config` object of a create-room request.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ConfigReq {
    #[serde(default)]
    mission: Option<String>,
    #[serde(default)]
    equipment: Vec<String>,
    #[serde(default)]
    seed: Option<u64>,
}

/// Parses and validates the `config` of a wire-coop room: mission id
/// (default [`DEFAULT_MISSION`]), equipment ids and an optional seed.
pub fn parse_setup(config: Option<&Value>) -> Result<WireSetup, RoomError> {
    let req: ConfigReq = match config {
        None | Some(Value::Null) => ConfigReq {
            mission: None,
            equipment: Vec::new(),
            seed: None,
        },
        Some(v) => serde_json::from_value(v.clone())
            .map_err(|e| RoomError::new(ErrorCode::BadRequest, format!("config: {e}")))?,
    };
    let mission = req.mission.unwrap_or_else(|| DEFAULT_MISSION.to_string());
    if MissionSet::builtin().get(&mission).is_none() {
        return bad(format!("unknown mission {mission:?}"));
    }
    let cards = EquipmentSet::builtin();
    for (i, id) in req.equipment.iter().enumerate() {
        if cards.get(id).is_none() {
            return bad(format!("unknown equipment {id:?}"));
        }
        if req.equipment[..i].contains(id) {
            return bad(format!("equipment {id:?} listed twice"));
        }
    }
    Ok(WireSetup {
        mission,
        equipment: req.equipment,
        seed: req.seed,
    })
}

/// Player range `(min, max)` of a built-in mission.
pub fn mission_players(id: &str) -> Result<(usize, usize), RoomError> {
    match MissionSet::builtin().get(id) {
        Some(m) => Ok((m.players.min, m.players.max)),
        None => bad(format!("unknown mission {id:?}")),
    }
}

/// The `GET /api/games` entry of this game.
pub fn describe() -> Value {
    let missions = MissionSet::builtin().missions;
    let min = missions.iter().map(|m| m.players.min).min().unwrap_or(2);
    let max = missions.iter().map(|m| m.players.max).max().unwrap_or(5);
    json!({
        "id": WIRE_COOP,
        "name": "Kable",
        "players": {"min": min, "max": max},
        "options": {
            "default_mission": DEFAULT_MISSION,
            "missions": missions
                .iter()
                .map(|m| json!({
                    "id": m.id,
                    "description": m.description,
                    "players": {"min": m.players.min, "max": m.players.max},
                }))
                .collect::<Vec<_>>(),
            "equipment": EquipmentSet::builtin()
                .equipment
                .iter()
                .map(|c| json!({
                    "id": c.id,
                    "description": c.description,
                    "uses": c.uses,
                    "effect": c.effect,
                }))
                .collect::<Vec<_>>(),
        },
    })
}

/// A place in a row: `{"seat": 1, "slot": 3}`.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
struct Spot {
    seat: PlayerId,
    slot: usize,
}

impl From<SlotRef> for Spot {
    fn from(r: SlotRef) -> Self {
        Spot {
            seat: r.player,
            slot: r.slot,
        }
    }
}

impl From<Spot> for SlotRef {
    fn from(s: Spot) -> Self {
        SlotRef {
            player: s.seat,
            slot: s.slot,
        }
    }
}

/// Client-friendly form of a wire-coop [`Action`]: wires by key, equipment
/// by id.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Move {
    /// Point at a wire of another seat and name a wire type you hold.
    Guess {
        target: PlayerId,
        slot: usize,
        wire: String,
    },
    /// Cut every remaining copy of a wire type that you hold alone.
    SoloCut { wire: String },
    /// Equipment: name two wire types in one guess.
    DoubleGuess {
        equipment: String,
        target: PlayerId,
        slot: usize,
        wire: String,
        other: String,
    },
    /// Mission rule: place a public info token on one of your own wires.
    Announce { slot: usize },
    /// Equipment: odd or even (more generally the residue) of a wire.
    RevealParity {
        equipment: String,
        target: PlayerId,
        slot: usize,
    },
    /// Equipment: is wire `a` below wire `b`?
    Compare { equipment: String, a: Spot, b: Spot },
    /// Equipment: two seats blindly swap one wire each.
    SwapWires { equipment: String, a: Spot, b: Spot },
    /// Equipment: secretly look at a wire of another seat.
    Peek {
        equipment: String,
        target: PlayerId,
        slot: usize,
    },
}

/// Names of the wire types and equipment cards of one game.
struct Names<'a> {
    wires: &'a [WireType],
    equipment: &'a [Equipment],
}

impl Names<'_> {
    fn wire(&self, key: &str) -> Result<usize, RoomError> {
        self.wires
            .iter()
            .position(|t| t.key == key)
            .ok_or_else(|| RoomError::new(ErrorCode::BadRequest, format!("unknown wire {key:?}")))
    }

    fn card(&self, id: &str) -> Result<usize, RoomError> {
        self.equipment
            .iter()
            .position(|c| c.id == id)
            .ok_or_else(|| {
                RoomError::new(ErrorCode::BadRequest, format!("unknown equipment {id:?}"))
            })
    }

    fn key(&self, wire: usize) -> &str {
        &self.wires[wire].key
    }

    fn id(&self, card: usize) -> &str {
        &self.equipment[card].id
    }

    fn action(&self, mv: &Move) -> Result<Action, RoomError> {
        Ok(match mv {
            Move::Guess { target, slot, wire } => Action::Guess {
                target: *target,
                slot: *slot,
                wire: self.wire(wire)?,
            },
            Move::SoloCut { wire } => Action::SoloCut {
                wire: self.wire(wire)?,
            },
            Move::DoubleGuess {
                equipment,
                target,
                slot,
                wire,
                other,
            } => Action::DoubleGuess {
                card: self.card(equipment)?,
                target: *target,
                slot: *slot,
                wire: self.wire(wire)?,
                other: self.wire(other)?,
            },
            Move::Announce { slot } => Action::Announce { slot: *slot },
            Move::RevealParity {
                equipment,
                target,
                slot,
            } => Action::RevealParity {
                card: self.card(equipment)?,
                target: *target,
                slot: *slot,
            },
            Move::Compare { equipment, a, b } => Action::Compare {
                card: self.card(equipment)?,
                a: (*a).into(),
                b: (*b).into(),
            },
            Move::SwapWires { equipment, a, b } => Action::SwapWires {
                card: self.card(equipment)?,
                a: (*a).into(),
                b: (*b).into(),
            },
            Move::Peek {
                equipment,
                target,
                slot,
            } => Action::Peek {
                card: self.card(equipment)?,
                target: *target,
                slot: *slot,
            },
        })
    }

    fn mv(&self, action: Action) -> Move {
        let wire = |w| self.key(w).to_string();
        let card = |c| self.id(c).to_string();
        match action {
            Action::Guess {
                target,
                slot,
                wire: w,
            } => Move::Guess {
                target,
                slot,
                wire: wire(w),
            },
            Action::SoloCut { wire: w } => Move::SoloCut { wire: wire(w) },
            Action::DoubleGuess {
                card: c,
                target,
                slot,
                wire: w,
                other,
            } => Move::DoubleGuess {
                equipment: card(c),
                target,
                slot,
                wire: wire(w),
                other: wire(other),
            },
            Action::Announce { slot } => Move::Announce { slot },
            Action::RevealParity {
                card: c,
                target,
                slot,
            } => Move::RevealParity {
                equipment: card(c),
                target,
                slot,
            },
            Action::Compare { card: c, a, b } => Move::Compare {
                equipment: card(c),
                a: a.into(),
                b: b.into(),
            },
            Action::SwapWires { card: c, a, b } => Move::SwapWires {
                equipment: card(c),
                a: a.into(),
                b: b.into(),
            },
            Action::Peek {
                card: c,
                target,
                slot,
            } => Move::Peek {
                equipment: card(c),
                target,
                slot,
            },
        }
    }

    /// A public log entry. `n` is its position in the whole log.
    fn event(&self, n: usize, event: &Event) -> Value {
        let keys = |w: [usize; 2]| [self.key(w[0]), self.key(w[1])];
        let spot = |r: SlotRef| json!({"seat": r.player, "slot": r.slot});
        let mut v = match *event {
            Event::Guess {
                actor,
                target,
                slot,
                wire,
                hit,
            } => json!({
                "type": "guess", "actor": actor, "target": target, "slot": slot,
                "wire": wire.map(|w| self.key(w)), "hit": hit,
            }),
            Event::SoloCut { actor, wire, count } => json!({
                "type": "solo_cut", "actor": actor, "wire": self.key(wire), "count": count,
            }),
            Event::DoubleGuess {
                actor,
                target,
                slot,
                wires,
                hit,
                cut,
            } => json!({
                "type": "double_guess", "actor": actor, "target": target, "slot": slot,
                "wires": wires.map(keys), "hit": hit, "cut": cut.map(|w| self.key(w)),
            }),
            Event::Announce { actor, slot, wire } => json!({
                "type": "announce", "actor": actor, "slot": slot, "wire": self.key(wire),
            }),
            Event::Parity {
                actor,
                card,
                target,
                slot,
                modulus,
                residue,
            } => json!({
                "type": "parity", "actor": actor, "equipment": self.id(card),
                "target": target, "slot": slot, "modulus": modulus, "residue": residue,
            }),
            Event::Compare {
                actor,
                card,
                a,
                b,
                or_equal,
                holds,
            } => json!({
                "type": "compare", "actor": actor, "equipment": self.id(card),
                "a": spot(a), "b": spot(b), "or_equal": or_equal, "holds": holds,
            }),
            Event::Peek {
                actor,
                card,
                target,
                slot,
            } => json!({
                "type": "peek", "actor": actor, "equipment": self.id(card),
                "target": target, "slot": slot,
            }),
            Event::Swap { actor, card, a, b } => json!({
                "type": "swap", "actor": actor, "equipment": self.id(card),
                "a": spot(a), "b": spot(b),
            }),
            Event::Absorb { card } => json!({"type": "absorb", "equipment": self.id(card)}),
        };
        v["n"] = json!(n);
        v
    }
}

#[derive(Debug)]
pub struct WireMatch {
    game: WireCoop,
    bots: Vec<Option<DeductionAgent>>,
    /// Actions applied so far (free actions included).
    step: u64,
}

impl WireMatch {
    pub fn new(setup: &WireSetup, bots: &[bool], room_seed: u64) -> Result<Self, RoomError> {
        let mut config = Config::builtin_mission(&setup.mission)
            .ok_or_else(|| RoomError::new(ErrorCode::BadRequest, "unknown mission"))?;
        let cards = EquipmentSet::builtin()
            .pick(&setup.equipment)
            .map_err(|e| RoomError::new(ErrorCode::BadRequest, e.to_string()))?;
        config = config.with_equipment(cards);
        let seed = setup.seed.unwrap_or(room_seed);
        let game = WireCoop::new_game(&config, bots.len(), seed)
            .map_err(|e| RoomError::new(ErrorCode::BadRequest, e.to_string()))?;
        let agents = bots
            .iter()
            .enumerate()
            .map(|(i, &is_bot)| {
                is_bot.then(|| DeductionAgent::new(seed.wrapping_add(1 + i as u64)))
            })
            .collect();
        Ok(WireMatch {
            game,
            bots: agents,
            step: 0,
        })
    }

    /// The authoritative game state (tests and tools).
    pub fn game(&self) -> &WireCoop {
        &self.game
    }

    fn names<'a>(&self, view: &'a View) -> Names<'a> {
        Names {
            wires: &view.wires,
            equipment: &view.equipment,
        }
    }

    fn state(&self, seat: PlayerId) -> Value {
        let view = self.game.view(seat);
        let names = self.names(&view);
        let legal: Vec<Move> = self
            .game
            .legal_actions(seat)
            .into_iter()
            .map(|a| names.mv(a))
            .collect();
        let rows: Vec<Vec<Value>> = view
            .rows
            .iter()
            .map(|row| {
                row.iter()
                    .map(|s| json!({"state": s.state, "wire": s.wire.map(|w| names.key(w))}))
                    .collect()
            })
            .collect();
        let first_logged = view.log.len().saturating_sub(LOG_TAIL);
        let log: Vec<Value> = view.log[first_logged..]
            .iter()
            .enumerate()
            .map(|(i, e)| names.event(first_logged + i, e))
            .collect();
        let equipment: Vec<Value> = view
            .equipment
            .iter()
            .zip(&view.uses_left)
            .map(|(c, left)| {
                json!({
                    "id": c.id, "description": c.description, "uses": c.uses,
                    "uses_left": left, "effect": c.effect,
                })
            })
            .collect();
        let wires: Vec<Value> = view
            .wires
            .iter()
            .map(|t| {
                json!({
                    "key": t.key, "kind": t.kind, "value": t.value, "copies": t.copies,
                    "nameable": t.nameable, "ends_game_on_cut": t.ends_game_on_cut,
                })
            })
            .collect();
        let sequence: Vec<Vec<&str>> = view
            .rules
            .sequence
            .iter()
            .map(|g| g.iter().map(|&w| names.key(w)).collect())
            .collect();
        json!({
            "type": "state",
            "step": self.step,
            "view": {
                "player": view.player,
                "mission": view.mission,
                "turn": view.turn,
                "active": view.active,
                "failures": view.failures,
                "failure_limit": view.failure_limit,
                "outcome": view.outcome,
                "toggles": view.toggles,
                "rules": {
                    "hidden_tokens": view.rules.hidden_tokens,
                    "sequence": sequence,
                    "turn_limit": view.rules.turn_limit,
                    "communication": view.rules.communication,
                },
                "wires": wires,
                "equipment": equipment,
                "announced": view.announced,
                "rows": rows,
                "log": log,
                "log_len": view.log.len(),
            },
            "legal": legal,
            "waiting": self.game.to_act(),
            "chosen": null,
        })
    }

    fn game_over(&self) -> Option<Value> {
        let outcome = self.game.outcome?;
        let won = outcome == Outcome::Won;
        let winners: Vec<PlayerId> = if won {
            (0..self.game.rows.len()).collect()
        } else {
            Vec::new()
        };
        Some(json!({
            "type": "game_over",
            "outcome": outcome,
            "won": won,
            "scores": self.game.scores(),
            "winners": winners,
        }))
    }
}

impl Match for WireMatch {
    fn to_act(&self) -> Vec<PlayerId> {
        self.game.to_act()
    }

    /// Applies one action of the active seat. A free action keeps the seat
    /// active, a main action passes the turn.
    fn act(&mut self, seat: PlayerId, mv: &Value) -> Result<(), RoomError> {
        let mv: Move = serde_json::from_value(mv.clone())
            .map_err(|e| RoomError::new(ErrorCode::BadRequest, e.to_string()))?;
        let view = self.game.view(seat);
        let action = self.names(&view).action(&mv)?;
        self.game.apply(&[(seat, action)]).map_err(|e| match e {
            WireError::NotYourTurn => RoomError::new(ErrorCode::NotYourTurn, e.to_string()),
            WireError::GameOver => RoomError::new(ErrorCode::NotRunning, e.to_string()),
            _ => RoomError::new(ErrorCode::IllegalMove, e.to_string()),
        })?;
        self.step += 1;
        Ok(())
    }

    fn has_bot_work(&self) -> bool {
        self.game.outcome.is_none() && self.bots[self.game.active].is_some()
    }

    fn bot_move(&mut self) {
        let seat = self.game.active;
        if self.game.outcome.is_some() {
            return;
        }
        let Some(bot) = self.bots[seat].as_mut() else {
            return;
        };
        let legal = self.game.legal_actions(seat);
        let action = bot.choose(&self.game.view(seat), &legal);
        self.game
            .apply(&[(seat, action)])
            .expect("a bot chooses a legal action");
        self.step += 1;
    }

    fn messages(&self, seat: PlayerId) -> Vec<Value> {
        let mut out = vec![self.state(seat)];
        out.extend(self.game_over());
        out
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}
