//! `wire-coop` adapter (Polish UI name "Kable"): a cooperative deduction game
//! played turn by turn.
//!
//! Wire types are named by their key (`"number:5"`, `"hazard:6.5"`) and
//! equipment cards by their id, so clients never depend on table positions.
//! Every `state` is built from the engine [`View`] of the receiving seat: the
//! other stands only show what is public (info tokens, cut wires) plus the
//! wires that seat peeked at. Places are `{"stand", "slot"}`; `owners` maps a
//! stand to its seat (there are always four stands, five with five players).
//! Bots move one action at a time, so a bot turn with free actions shows up
//! as several log entries.

use super::{Match, WireSetup, WIRE_COOP};
use crate::protocol::ErrorCode;
use crate::room::RoomError;
use engine::{Agent, Game, PlayerId};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::any::Any;
use wire_coop::data::DEFAULT_MISSION;
use wire_coop::{
    Action, Config, DeductionAgent, Equipment, EquipmentSet, Event, HelperSet, MissionSet, Outcome,
    SlotRef, View, WireCoop, WireError, WireType,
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
pub fn parse_setup(config: Option<&Value>, missions: &MissionSet) -> Result<WireSetup, RoomError> {
    let req: ConfigReq = match config {
        None | Some(Value::Null) => ConfigReq {
            mission: None,
            equipment: Vec::new(),
            seed: None,
        },
        Some(v) => serde_json::from_value(v.clone())
            .map_err(|e| RoomError::new(ErrorCode::BadRequest, format!("config: {e}")))?,
    };
    let id = req.mission.as_deref().unwrap_or(DEFAULT_MISSION);
    let Some(mission) = missions.get(id).cloned() else {
        return bad(format!("unknown mission {id:?}"));
    };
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

/// The `GET /api/games` entry of this game.
pub fn describe(catalog: &super::wire_bundle::WireCatalog) -> Value {
    let missions = &catalog.missions.missions;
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
                .enumerate()
                .map(|(i, m)| json!({
                    "id": m.id,
                    "number": m.number,
                    "title": m.title,
                    "card": m.card,
                    "description": m.description,
                    "players": {"min": m.players.min, "max": m.players.max},
                    "card_forge_deck": (i >= catalog.built_in_count).then_some(catalog.published_deck.as_deref()).flatten(),
                }))
                .collect::<Vec<_>>(),
            "helpers": HelperSet::builtin().helpers.iter().map(|helper| json!({
                "id": helper.id,
                "name": helper.name,
                "description": helper.description,
                "effect": helper.effect,
                "card_forge_deck": catalog.component_decks.get(&helper.id),
            })).collect::<Vec<_>>(),
            "equipment": EquipmentSet::builtin()
                .equipment
                .iter()
                .map(|c| json!({
                    "id": c.id,
                    "number": c.number,
                    "description": c.description,
                    "uses": c.uses,
                    "unlock": c.unlock,
                    "effect": c.effect,
                    "card_forge_deck": catalog.component_decks.get(&c.id),
                }))
                .collect::<Vec<_>>(),
            "card_forge_decks": catalog.published_decks,
        },
    })
}

/// A place on the stands: `{"stand": 1, "slot": 3}`.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
struct Spot {
    stand: usize,
    slot: usize,
}

impl From<SlotRef> for Spot {
    fn from(r: SlotRef) -> Self {
        Spot {
            stand: r.stand,
            slot: r.slot,
        }
    }
}

impl From<Spot> for SlotRef {
    fn from(s: Spot) -> Self {
        SlotRef {
            stand: s.stand,
            slot: s.slot,
        }
    }
}

/// Client-friendly form of a wire-coop [`Action`]: wires by key, equipment
/// by id. `target` and `own` are places on the stands; `own` is always one
/// of the actor's own wires.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Move {
    /// Setup: put a public info token on one of your own wires. It shows the
    /// wire's own value, or, under the mission rule `mark_value: adjacent`,
    /// the value `shows` (a wire key one below or above the wire's value).
    Mark {
        own: Spot,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        shows: Option<String>,
    },
    /// Point at a wire on a stand of another seat and name one of your own
    /// wires (its type is the guess).
    Guess { target: Spot, own: Spot },
    /// Cut every remaining copy of a wire type that you hold alone.
    SoloCut { wire: String },
    /// Equipment: name two own wires of different types in one guess.
    DoubleGuess {
        equipment: String,
        target: Spot,
        own: Spot,
        other: Spot,
    },
    /// Helper: point at two wires on one stand and name one own wire.
    DoubleDetector { a: Spot, b: Spot, own: Spot },
    /// Mission rule: announce one of your own wires (it gets a public info
    /// token when the pool allows).
    Announce { own: Spot },
    /// Equipment: odd or even (more generally the residue) of a wire.
    RevealParity { equipment: String, target: Spot },
    /// Equipment: is wire `a` below wire `b`?
    Compare { equipment: String, a: Spot, b: Spot },
    /// Equipment: two seats blindly swap one wire each.
    SwapWires { equipment: String, a: Spot, b: Spot },
    /// Equipment: secretly look at a wire of another seat.
    Peek { equipment: String, target: Spot },
    /// Goal `red_hunt`: declare that a wire of another seat ends the game.
    Declare { target: Spot },
    /// Rule `bet`: a guess with doubled stakes.
    BetGuess { target: Spot, own: Spot },
    /// Rules `value_die` and `bomb_in_hand`: pass.
    Pass,
    /// Event ability: a guess whose miss costs nothing.
    FreeGuess { target: Spot, own: Spot },
    /// Event ability: an info token on an own wire.
    FreeToken { own: Spot },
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
            Move::Mark { own, shows: None } => Action::Mark { own: (*own).into() },
            Move::Mark {
                own,
                shows: Some(key),
            } => Action::MarkAs {
                own: (*own).into(),
                shown: self.wire(key)?,
            },
            Move::Guess { target, own } => Action::Guess {
                target: (*target).into(),
                own: (*own).into(),
            },
            Move::SoloCut { wire } => Action::SoloCut {
                wire: self.wire(wire)?,
            },
            Move::DoubleGuess {
                equipment,
                target,
                own,
                other,
            } => Action::DoubleGuess {
                card: self.card(equipment)?,
                target: (*target).into(),
                own: (*own).into(),
                other: (*other).into(),
            },
            Move::DoubleDetector { a, b, own } => Action::DoubleDetector {
                a: (*a).into(),
                b: (*b).into(),
                own: (*own).into(),
            },
            Move::Announce { own } => Action::Announce { own: (*own).into() },
            Move::RevealParity { equipment, target } => Action::RevealParity {
                card: self.card(equipment)?,
                target: (*target).into(),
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
            Move::Peek { equipment, target } => Action::Peek {
                card: self.card(equipment)?,
                target: (*target).into(),
            },
            Move::Declare { target } => Action::Declare {
                target: (*target).into(),
            },
            Move::BetGuess { target, own } => Action::BetGuess {
                target: (*target).into(),
                own: (*own).into(),
            },
            Move::Pass => Action::Pass,
            Move::FreeGuess { target, own } => Action::FreeGuess {
                target: (*target).into(),
                own: (*own).into(),
            },
            Move::FreeToken { own } => Action::FreeToken { own: (*own).into() },
        })
    }

    fn mv(&self, action: Action) -> Move {
        let wire = |w| self.key(w).to_string();
        let card = |c| self.id(c).to_string();
        match action {
            Action::Mark { own } => Move::Mark {
                own: own.into(),
                shows: None,
            },
            Action::MarkAs { own, shown } => Move::Mark {
                own: own.into(),
                shows: Some(wire(shown)),
            },
            Action::Guess { target, own } => Move::Guess {
                target: target.into(),
                own: own.into(),
            },
            Action::SoloCut { wire: w } => Move::SoloCut { wire: wire(w) },
            Action::DoubleGuess {
                card: c,
                target,
                own,
                other,
            } => Move::DoubleGuess {
                equipment: card(c),
                target: target.into(),
                own: own.into(),
                other: other.into(),
            },
            Action::DoubleDetector { a, b, own } => Move::DoubleDetector {
                a: a.into(),
                b: b.into(),
                own: own.into(),
            },
            Action::Announce { own } => Move::Announce { own: own.into() },
            Action::RevealParity { card: c, target } => Move::RevealParity {
                equipment: card(c),
                target: target.into(),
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
            Action::Peek { card: c, target } => Move::Peek {
                equipment: card(c),
                target: target.into(),
            },
            Action::Declare { target } => Move::Declare {
                target: target.into(),
            },
            Action::BetGuess { target, own } => Move::BetGuess {
                target: target.into(),
                own: own.into(),
            },
            Action::Pass => Move::Pass,
            Action::FreeGuess { target, own } => Move::FreeGuess {
                target: target.into(),
                own: own.into(),
            },
            Action::FreeToken { own } => Move::FreeToken { own: own.into() },
        }
    }

    /// A log entry as the engine view of the receiving seat has it (own
    /// spots of other seats' misses are already redacted there). `n` is its
    /// position in the whole log.
    fn event(&self, n: usize, event: &Event) -> Value {
        let keys = |w: [usize; 2]| [self.key(w[0]), self.key(w[1])];
        let spot = |r: SlotRef| json!({"stand": r.stand, "slot": r.slot});
        // An own spot the engine view hides from this seat is `null`.
        let maybe = |r: Option<SlotRef>| r.map(spot);
        let mut v = match *event {
            Event::Mark { actor, own, wire } => json!({
                "type": "mark", "actor": actor, "own": spot(own), "wire": self.key(wire),
            }),
            Event::Guess {
                actor,
                target,
                own,
                wire,
                hit,
                no_token,
            } => json!({
                "type": "guess", "actor": actor, "target": spot(target), "own": maybe(own),
                "wire": wire.map(|w| self.key(w)), "hit": hit, "no_token": no_token,
            }),
            Event::SoloCut { actor, wire, count } => json!({
                "type": "solo_cut", "actor": actor, "wire": self.key(wire), "count": count,
            }),
            Event::DoubleGuess {
                actor,
                target,
                own,
                wires,
                hit,
                cut,
                no_token,
            } => json!({
                "type": "double_guess", "actor": actor, "target": spot(target),
                "own": [maybe(own[0]), maybe(own[1])],
                "wires": wires.map(keys), "hit": hit, "cut": cut.map(|w| self.key(w)),
                "no_token": no_token,
            }),
            Event::DoubleDetector {
                actor,
                a,
                b,
                own,
                wire,
                hit,
                cut,
                no_token,
            } => json!({
                "type": "double_detector", "actor": actor, "a": spot(a), "b": spot(b),
                "own": maybe(own), "wire": wire.map(|w| self.key(w)), "hit": hit,
                "cut": cut.map(spot), "no_token": no_token,
            }),
            Event::Announce { actor, own, wire } => json!({
                "type": "announce", "actor": actor, "own": spot(own), "wire": self.key(wire),
            }),
            Event::Parity {
                actor,
                card,
                target,
                modulus,
                residue,
            } => json!({
                "type": "parity", "actor": actor, "equipment": self.id(card),
                "target": spot(target), "modulus": modulus, "residue": residue,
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
            } => json!({
                "type": "peek", "actor": actor, "equipment": self.id(card),
                "target": spot(target),
            }),
            Event::Swap { actor, card, a, b } => json!({
                "type": "swap", "actor": actor, "equipment": self.id(card),
                "a": spot(a), "b": spot(b),
            }),
            Event::Absorb { card } => json!({"type": "absorb", "equipment": self.id(card)}),
            Event::Declare {
                actor,
                target,
                hit,
                no_token,
            } => json!({
                "type": "declare", "actor": actor, "target": spot(target), "hit": hit,
                "no_token": no_token,
            }),
            Event::Mine {
                actor,
                target,
                wire,
            } => json!({
                "type": "mine", "actor": actor, "target": spot(target), "wire": self.key(wire),
            }),
            Event::Roll { dice, value } => json!({"type": "roll", "dice": dice, "value": value}),
            Event::Pass { actor } => json!({"type": "pass", "actor": actor}),
            Event::NoTaker { value } => json!({"type": "no_taker", "value": value}),
            Event::Bet { actor } => json!({"type": "bet", "actor": actor}),
            Event::FreeGuess { actor } => json!({"type": "free_guess", "actor": actor}),
            Event::FreeToken { actor, own, wire } => json!({
                "type": "free_token", "actor": actor, "own": spot(own), "wire": self.key(wire),
            }),
            Event::Fuse => json!({"type": "fuse"}),
            Event::Ability {
                actor,
                trigger,
                ability,
                target,
            } => json!({
                "type": "ability", "actor": actor, "trigger": trigger, "ability": ability,
                "target": target.map(spot),
            }),
            Event::Crossed { a, b } => json!({"type": "crossed", "a": spot(a), "b": spot(b)}),
            Event::StandSwap { a, b } => json!({"type": "stand_swap", "a": a, "b": b}),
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
        let mut config = Config::new(setup.mission.clone());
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
        let stands: Vec<Vec<Value>> = view
            .stands
            .iter()
            .map(|row| {
                row.iter()
                    .map(|s| {
                        json!({
                            "state": s.state,
                            "wire": s.wire.map(|w| names.key(w)),
                            "mark": s.mark.map(|m| json!({
                                "wire": names.key(m.value), "exact": m.exact,
                            })),
                        })
                    })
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
            .zip(&view.equipment_status)
            .map(|((c, left), status)| {
                json!({
                    "id": c.id, "number": c.number, "description": c.description,
                    "uses": c.uses, "uses_left": left, "effect": c.effect,
                    "unlock": c.unlock, "unlocked": status.unlocked,
                    "progress": status.progress.map(|p| json!({"have": p.have, "need": p.need})),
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
        let helpers: Vec<Value> = view
            .helper_of
            .iter()
            .zip(&view.helper_cards)
            .map(|(&card, c)| {
                let h = &view.helpers[card];
                json!({
                    "seat": c.seat, "id": h.id, "name": h.name, "description": h.description,
                    "effect": h.effect, "uses": 1, "uses_left": u32::from(!c.used),
                    "used": c.used, "side": c.side,
                })
            })
            .collect();
        // Who has made a setup mark already (the log is complete in a view).
        let mut marked = vec![false; view.players];
        for e in &view.log {
            if let Event::Mark { actor, .. } = e {
                marked[*actor] = true;
            }
        }
        let tokens_left: serde_json::Map<String, Value> = view
            .wires
            .iter()
            .zip(&view.tokens_left)
            .filter(|(t, _)| t.value.is_some())
            .map(|(t, &n)| (t.key.clone(), json!(n)))
            .collect();
        let track = json!({
            "numbers": view.track.numbers,
            "specials": view
                .track
                .specials
                .iter()
                .map(|s| json!({
                    "wire": s.key, "kind": s.kind, "pos": s.pos, "total": s.total,
                    "cut": s.cut, "revealed": s.revealed,
                    "ends_game_on_cut": s.ends_game_on_cut,
                }))
                .collect::<Vec<_>>(),
        });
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
                    "setup_marks": view.rules.setup_marks,
                    "helpers": view.rules.helpers,
                    "mark_value": view.rules.mark_value,
                },
                "wires": wires,
                "equipment": equipment,
                "helpers": helpers,
                "announced": view.announced,
                "marking": view.marking,
                "marked": marked,
                "tokens_left": tokens_left,
                "track": track,
                "owners": view.owners,
                "stands": stands,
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
            (0..self.game.players).collect()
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
        let mut action = self.names(&view).action(&mv)?;
        // Showing the wire's own value is the plain mark.
        if let Action::MarkAs { own, shown } = action {
            let own_wire = self
                .game
                .stands
                .get(own.stand)
                .and_then(|row| row.get(own.slot))
                .map(|s| s.wire);
            if own_wire == Some(shown) {
                action = Action::Mark { own };
            }
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    /// The log entries of `seat`'s `state`.
    fn log_of(m: &WireMatch, seat: PlayerId) -> Vec<Value> {
        let state = &m.messages(seat)[0];
        state["view"]["log"].as_array().expect("log").clone()
    }

    /// Plays setup marks until the first turn, then a guess that misses.
    /// Returns the actor.
    fn play_a_miss(m: &mut WireMatch) -> PlayerId {
        loop {
            let seat = m.game().active;
            let legal = m.game().legal_actions(seat);
            if m.game().marking {
                let mark = legal
                    .iter()
                    .find(|a| matches!(a, Action::Mark { .. }))
                    .expect("a mark");
                let mv = m.names(&m.game().view(seat)).mv(*mark);
                m.act(seat, &serde_json::to_value(mv).unwrap()).unwrap();
                continue;
            }
            let wire_at = |r: SlotRef| m.game().stands[r.stand][r.slot].wire;
            let miss = legal.iter().find(
                |a| matches!(a, Action::Guess { target, own } if wire_at(*target) != wire_at(*own)),
            );
            let miss = *miss.expect("a missing guess exists");
            let mv = m.names(&m.game().view(seat)).mv(miss);
            m.act(seat, &serde_json::to_value(mv).unwrap()).unwrap();
            return seat;
        }
    }

    #[test]
    fn a_missed_guess_hides_the_own_wire_spot_from_other_seats() {
        let setup = parse_setup(None, &MissionSet::builtin()).unwrap();
        let mut m = WireMatch::new(&setup, &[false, false, false], 7).unwrap();
        let actor = play_a_miss(&mut m);
        let miss = |log: Vec<Value>| {
            log.into_iter()
                .find(|e| e["type"] == "guess")
                .expect("a guess event")
        };
        // The actor still sees the spot; everybody else gets `null` but the
        // named value stays.
        let own = miss(log_of(&m, actor));
        assert_eq!(own["hit"], json!(false));
        assert!(own["own"]["stand"].is_number(), "the actor sees it: {own}");
        for seat in (0..3).filter(|&s| s != actor) {
            let e = miss(log_of(&m, seat));
            assert!(e["own"].is_null(), "seat {seat} must not get the spot: {e}");
            assert_eq!(e["wire"], own["wire"], "the named value stays public");
        }
    }
}
