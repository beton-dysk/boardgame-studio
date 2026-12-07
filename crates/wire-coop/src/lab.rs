//! Adapter that plugs Wire Co-op into the generic simulation [`lab`]: schema
//! (mission, equipment, risk profiles, metrics) and `run_game`, reusing the
//! bots and the step bound of [`crate::sim`].
//!
//! Ids and keys are English. Labels and the trace text are Polish; the trace
//! names wires by numeric registry id only (names come from the theme layer).
//!
//! A traced game also carries [`Frames`]: the omniscient table (every wire of
//! every stand) at the start and the changes of each step.

use crate::bot::{DeductionAgent, RandomAgent, DEFAULT_SAMPLES, DEFAULT_USE_THRESHOLD};
use crate::data::{EquipmentSet, GoalDef, MissionSet, WireType, DEFAULT_MISSION};
use crate::game::{
    Action, Config, Event, Goal, LossCause, Mark, Outcome, Slot, SlotRef, SlotState, StreakState,
    WireCoop, WireId,
};
use crate::sim::step_bound;
use engine::{play_traced, Agent, Game, PlayError, PlayerId, Trace};
use lab::{
    Choice, GameLab, GameRecord, MetricDef, OptionField, OptionKind, OutcomeKind, PlayersRange,
    Profile, Scenario, Schema,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Game id in the lab registry.
pub const GAME_ID: &str = "wire-coop";

/// The Wire Co-op game for the lab.
#[derive(Clone, Copy, Debug, Default)]
pub struct WireCoopLab;

/// A risk profile: how readily a seat spends equipment and how hard it thinks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Risk {
    Cautious,
    Balanced,
    Bold,
    Random,
}

impl Risk {
    pub const ALL: [Risk; 4] = [Risk::Cautious, Risk::Balanced, Risk::Bold, Risk::Random];

    pub fn id(self) -> &'static str {
        match self {
            Risk::Cautious => "ostrozny",
            Risk::Balanced => "zbalansowany",
            Risk::Bold => "odwazny",
            Risk::Random => "losowy",
        }
    }

    pub fn from_id(id: &str) -> Option<Risk> {
        Risk::ALL.into_iter().find(|r| r.id() == id)
    }

    fn label(self) -> &'static str {
        match self {
            Risk::Cautious => "Ostrożny",
            Risk::Balanced => "Zbalansowany",
            Risk::Bold => "Odważny",
            Risk::Random => "Losowy",
        }
    }

    fn description(self) -> &'static str {
        match self {
            Risk::Cautious => {
                "Sięga po sprzęt i pomocników już przy niepewnym typie, a przed ruchem \
                 sprawdza wiele możliwych układów."
            }
            Risk::Balanced => {
                "Domyślny styl: sprzęt tylko wtedy, gdy trafienie jest wyraźnie wątpliwe."
            }
            Risk::Bold => {
                "Oszczędza sprzęt, strzela nawet przy niewielkiej pewności i rzadziej \
                 analizuje układy."
            }
            Risk::Random => "Wybiera dowolny dozwolony ruch. Punkt odniesienia dla pozostałych.",
        }
    }

    /// The bot of this profile for one seat.
    fn agent(self, seed: u64) -> Box<dyn Agent<WireCoop>> {
        match self {
            Risk::Cautious => Box::new(DeductionAgent::with_samples(seed, 128).with_threshold(0.8)),
            Risk::Balanced => Box::new(
                DeductionAgent::with_samples(seed, DEFAULT_SAMPLES)
                    .with_threshold(DEFAULT_USE_THRESHOLD),
            ),
            Risk::Bold => Box::new(DeductionAgent::with_samples(seed, 24).with_threshold(0.2)),
            Risk::Random => Box::new(RandomAgent::new(seed)),
        }
    }
}

fn metric(id: &str, label: &str, unit: &str) -> MetricDef {
    MetricDef {
        id: id.into(),
        label: label.into(),
        unit: unit.into(),
        higher_is_better: false,
    }
}

fn cause_text(cause: LossCause) -> &'static str {
    match cause {
        LossCause::FailureLimit => "limit porażek",
        LossCause::Hazard => "drut kończący grę",
        LossCause::TurnLimit => "limit tur",
        LossCause::Stalemate => "impas",
        LossCause::WrongDeclaration => "błędna deklaracja",
        LossCause::GoalImpossible => "celu nie da się już osiągnąć",
    }
}

/// The value of the `goal` option that keeps the mission as written.
const NO_GOAL: &str = "none";

fn goal_label(id: &str) -> &'static str {
    match id {
        "red_hunt" => "Polowanie na czerwone (błąd = przegrana)",
        "red_hunt_forgiving" => "Polowanie na czerwone (błąd = 2 porażki)",
        "streak" => "Seria 6 kolejnych wartości",
        "streak_forgiving" => "Seria 6 kolejnych wartości (łagodna)",
        "vip" => "VIP: opróżnijcie stojaki wybranego gracza",
        "core" => "Rdzeń: ostatni kabel VIP-a na końcu",
        "minefields" => "Pola minowe (2 zaminowane wartości)",
        "collector" => "Kolekcjoner: pary 8 różnych wartości",
        _ => "Zgodnie z misją",
    }
}

fn place(r: SlotRef) -> String {
    format!("stanowisko {}, miejsce {}", r.stand + 1, r.slot + 1)
}

/// Type id of an own wire.
fn own_id(g: &WireCoop, r: SlotRef) -> String {
    g.stands
        .get(r.stand)
        .and_then(|s| s.get(r.slot))
        .map_or_else(|| "?".to_string(), |s| s.wire.to_string())
}

/// Polish description of the joint action at one step, with wire ids only.
fn describe(g: &WireCoop, joint: &[(PlayerId, Action)]) -> String {
    let parts: Vec<String> = joint
        .iter()
        .map(|&(p, a)| {
            let what = match a {
                Action::Mark { own } => format!("oznacza własny drut ({})", place(own)),
                Action::MarkAs { own, shown } => {
                    format!("oznacza własny drut ({}) jako typ {shown}", place(own))
                }
                Action::Guess { target, own } => format!(
                    "wskazuje drut ({}) i nazywa typ {}",
                    place(target),
                    own_id(g, own)
                ),
                Action::SoloCut { wire } => format!("tnie samotnie wszystkie druty typu {wire}"),
                Action::DoubleGuess {
                    card,
                    target,
                    own,
                    other,
                } => format!(
                    "używa karty sprzętu {card}: wskazuje drut ({}) i nazywa typ {} lub {}",
                    place(target),
                    own_id(g, own),
                    own_id(g, other)
                ),
                Action::DoubleDetector { a, b, own } => format!(
                    "używa podwójnego detektora: wskazuje druty ({}) i ({}), nazywa typ {}",
                    place(a),
                    place(b),
                    own_id(g, own)
                ),
                Action::Announce { own } => {
                    format!("ogłasza typ {} własnego drutu", own_id(g, own))
                }
                Action::RevealParity { card, target } => format!(
                    "używa karty sprzętu {card}: pyta o parzystość drutu ({})",
                    place(target)
                ),
                Action::Compare { card, a, b } => format!(
                    "używa karty sprzętu {card}: porównuje druty ({}) i ({})",
                    place(a),
                    place(b)
                ),
                Action::SwapWires { card, a, b } => format!(
                    "używa karty sprzętu {card}: zamienia druty ({}) i ({})",
                    place(a),
                    place(b)
                ),
                Action::Peek { card, target } => format!(
                    "używa karty sprzętu {card}: zagląda w drut ({})",
                    place(target)
                ),
                Action::Declare { target } => {
                    format!("deklaruje, że drut ({}) kończy grę", place(target))
                }
            };
            format!("Gracz {} {what}", p + 1)
        })
        .collect();
    format!("Tura {}: {}", g.turn, parts.join("; "))
}

/// Version of the [`Frames`] format.
pub const FRAMES_VERSION: u32 = 1;

/// What a viewer needs to draw a game step by step. It is an omniscient
/// spectator view: no wire is hidden.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Frames {
    pub version: u32,
    pub setup: FrameSetup,
    /// The table before the first step.
    pub initial: FrameTable,
    /// One frame per decision step, in the order of the trace.
    pub steps: Vec<Frame>,
}

/// What never changes during a game.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FrameSetup {
    pub mission: String,
    pub players: usize,
    pub failure_limit: u32,
    /// Wire types in play; a wire id indexes this list.
    pub wires: Vec<WireType>,
    /// Equipment card ids; the `card` of actions and events indexes this list.
    pub equipment: Vec<String>,
    /// Helper card ids in play (empty without helpers).
    pub helpers: Vec<String>,
    /// The helper card of each seat (an index into `helpers`).
    pub helper_of: Vec<usize>,
    /// The seat that holds each stand.
    pub owners: Vec<PlayerId>,
    /// The seat that takes the first turn after the setup marks.
    pub start: PlayerId,
    /// The goal of the game, if it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goal: Option<Goal>,
}

/// The counters of the table.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FrameStatus {
    pub failures: u32,
    pub turn: u32,
    /// The seat to act next.
    pub active: PlayerId,
    pub marking: bool,
    pub uses_left: Vec<u32>,
    pub helper_used: Vec<bool>,
    pub outcome: Option<Outcome>,
    /// The running streak (goal `streak` only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub streak: Option<StreakState>,
}

/// The whole table at one moment.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FrameTable {
    pub stands: Vec<Vec<Slot>>,
    #[serde(flatten)]
    pub status: FrameStatus,
}

/// The new content of one place on the stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlotChange {
    pub stand: usize,
    pub slot: usize,
    pub wire: WireId,
    pub state: SlotState,
    pub mark: Option<Mark>,
}

/// One step: who did what and what it changed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Frame {
    pub actor: PlayerId,
    pub action: Action,
    /// Log entries added by the step (unredacted).
    pub events: Vec<Event>,
    /// Places whose content differs from the previous frame.
    pub changes: Vec<SlotChange>,
    /// The counters after the step.
    #[serde(flatten)]
    pub status: FrameStatus,
}

fn status(g: &WireCoop) -> FrameStatus {
    FrameStatus {
        failures: g.failures,
        turn: g.turn,
        active: g.active,
        marking: g.marking,
        uses_left: g.uses_left.clone(),
        helper_used: g.helper_used.clone(),
        outcome: g.outcome,
        streak: g.streak,
    }
}

/// Places that differ. Rows keep their length: a swap exchanges one wire for
/// one wire.
fn changes(before: &[Vec<Slot>], after: &[Vec<Slot>]) -> Vec<SlotChange> {
    let mut out = Vec::new();
    for (stand, (old, new)) in before.iter().zip(after).enumerate() {
        for (slot, (a, b)) in old.iter().zip(new).enumerate() {
            if a != b {
                out.push(SlotChange {
                    stand,
                    slot,
                    wire: b.wire,
                    state: b.state,
                    mark: b.mark,
                });
            }
        }
    }
    out
}

/// Rebuilds the frames by applying the traced actions to the starting state.
/// The number of frames is bounded by the step limit of the game.
fn frames(mut game: WireCoop, trace: &Trace) -> Result<serde_json::Value, String> {
    let setup = FrameSetup {
        mission: game.mission.clone(),
        players: game.players,
        failure_limit: game.failure_limit,
        wires: game.wires.to_vec(),
        equipment: game.equipment.iter().map(|c| c.id.clone()).collect(),
        helpers: game.helpers.iter().map(|c| c.id.clone()).collect(),
        helper_of: game.helper_of.clone(),
        owners: game.owners.clone(),
        start: game.start,
        goal: game.rules.goal.clone(),
    };
    let initial = FrameTable {
        stands: game.stands.clone(),
        status: status(&game),
    };
    let mut steps = Vec::with_capacity(trace.steps.len());
    for step in &trace.steps {
        let (Some(&actor), Some(value)) = (step.seats.first(), step.actions.first()) else {
            return Err("empty trace step".into());
        };
        let action: Action = serde_json::from_value(value.clone()).map_err(|e| e.to_string())?;
        let stands = game.stands.clone();
        let logged = game.log.len();
        game.apply(&[(actor, action)]).map_err(|e| e.to_string())?;
        steps.push(Frame {
            actor,
            action,
            events: game.log[logged..].to_vec(),
            changes: changes(&stands, &game.stands),
            status: status(&game),
        });
    }
    serde_json::to_value(Frames {
        version: FRAMES_VERSION,
        setup,
        initial,
        steps,
    })
    .map_err(|e| e.to_string())
}

fn selected_equipment(options: &serde_json::Value) -> Result<Vec<String>, String> {
    match options.get("equipment") {
        None | Some(serde_json::Value::Null) => Ok(Vec::new()),
        Some(serde_json::Value::Array(a)) => a
            .iter()
            .map(|v| {
                v.as_str()
                    .map(str::to_string)
                    .ok_or_else(|| "equipment must be a list of ids".to_string())
            })
            .collect(),
        Some(_) => Err("equipment must be a list of ids".into()),
    }
}

/// Builds the game config from the scenario options (built-in data).
pub fn config_from_options(options: &serde_json::Value, players: usize) -> Result<Config, String> {
    let missions = MissionSet::builtin();
    let id = options
        .get("mission")
        .and_then(|v| v.as_str())
        .unwrap_or(DEFAULT_MISSION);
    let mut mission = missions
        .get(id)
        .ok_or_else(|| format!("unknown mission {id}"))?
        .clone();
    match options.get("goal") {
        None | Some(serde_json::Value::Null) => {}
        Some(v) => match v.as_str() {
            Some(NO_GOAL) => {}
            Some(goal) => {
                mission.rules.goal =
                    Some(GoalDef::preset(goal).ok_or_else(|| format!("unknown goal {goal}"))?);
            }
            None => return Err("goal must be an id".into()),
        },
    }
    if players < mission.players.min || players > mission.players.max {
        return Err(format!(
            "mission {id} needs {}..={} players",
            mission.players.min, mission.players.max
        ));
    }
    let set = EquipmentSet::builtin();
    let cards = selected_equipment(options)?
        .iter()
        .map(|c| {
            set.get(c)
                .cloned()
                .ok_or_else(|| format!("unknown equipment {c}"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Config::new(mission).with_equipment(cards))
}

impl GameLab for WireCoopLab {
    fn id(&self) -> &'static str {
        GAME_ID
    }

    fn describe(&self) -> Schema {
        let missions = MissionSet::builtin();
        let equipment = EquipmentSet::builtin();
        Schema {
            game: GAME_ID.into(),
            outcome: OutcomeKind::Coop,
            players: PlayersRange { min: 2, max: 5 },
            options: vec![
                OptionField {
                    id: "mission".into(),
                    label: "Misja".into(),
                    description: "Misja do rozegrania; liczba graczy musi mieścić się w jej \
                                  zakresie."
                        .into(),
                    kind: OptionKind::Enum {
                        choices: missions
                            .missions
                            .iter()
                            .map(|m| Choice {
                                id: m.id.clone(),
                                label: m.title.clone().unwrap_or_else(|| m.id.clone()),
                            })
                            .collect(),
                        default: DEFAULT_MISSION.into(),
                    },
                },
                OptionField {
                    id: "equipment".into(),
                    label: "Sprzęt zespołu".into(),
                    description: "Karty sprzętu dostępne drużynie w tej grze.".into(),
                    kind: OptionKind::Multi {
                        choices: equipment
                            .equipment
                            .iter()
                            .map(|c| Choice {
                                id: c.id.clone(),
                                label: c.id.clone(),
                            })
                            .collect(),
                        default: Vec::new(),
                    },
                },
                OptionField {
                    id: "goal".into(),
                    label: "Cel misji".into(),
                    description: "Dodatkowy cel, który zastępuje zwykły warunek wygranej. \
                                  Domyślnie wyłączony."
                        .into(),
                    kind: OptionKind::Enum {
                        choices: std::iter::once(NO_GOAL)
                            .chain(GoalDef::PRESETS)
                            .map(|id| Choice {
                                id: id.into(),
                                label: goal_label(id).into(),
                            })
                            .collect(),
                        default: NO_GOAL.into(),
                    },
                },
            ],
            profiles: Risk::ALL
                .iter()
                .map(|r| Profile {
                    id: r.id().into(),
                    label: r.label().into(),
                    description: r.description().into(),
                })
                .collect(),
            metrics: vec![
                metric("failures", "Porażki drużyny", "szt."),
                metric("turns", "Liczba tur", "tur"),
            ],
        }
    }

    fn run_game(&self, scenario: &Scenario, seed: u64, trace: bool) -> GameRecord {
        let fail = |error: String| GameRecord::failed(seed, 0, error, false);
        if scenario.profiles.len() != scenario.players {
            return fail("need exactly one profile per seat".into());
        }
        let config = match config_from_options(&scenario.options, scenario.players) {
            Ok(c) => c,
            Err(e) => return fail(e),
        };
        let mut agents: Vec<Box<dyn Agent<WireCoop>>> = Vec::with_capacity(scenario.players);
        for (seat, id) in scenario.profiles.iter().enumerate() {
            let Some(risk) = Risk::from_id(id) else {
                return fail(format!("unknown profile {id}"));
            };
            // Same per-seat seeds as `sim::agents`.
            let agent_seed = seed.wrapping_mul(1_000_003).wrapping_add(seat as u64 + 1);
            agents.push(risk.agent(agent_seed));
        }
        let mut game = match WireCoop::new_game(&config, scenario.players, seed) {
            Ok(g) => g,
            Err(e) => return fail(e.to_string()),
        };
        let max_steps = step_bound(&game, scenario.players);
        let start = trace.then(|| game.clone());
        let describer: engine::Describe<'_, WireCoop> = &describe;
        let (result, recorded) = play_traced(
            &mut game,
            &mut agents,
            max_steps,
            trace.then_some(describer),
        );
        let steps = recorded.steps.len();
        let scores = match result {
            Ok(scores) => scores,
            Err(PlayError::TooLong) => {
                return GameRecord::failed(seed, steps, "step limit".into(), true)
            }
            Err(e) => return GameRecord::failed(seed, steps, e.to_string(), false),
        };
        let (winners, outcome) = match game.outcome {
            Some(Outcome::Won) => ((0..scenario.players).collect(), "won".to_string()),
            Some(Outcome::Lost { cause }) => (Vec::new(), cause.as_str().to_string()),
            None => {
                return GameRecord::failed(seed, steps, "game ended without an outcome".into(), false)
            }
        };
        let metrics = (0..scenario.players)
            .map(|_| {
                BTreeMap::from([
                    ("failures".to_string(), f64::from(game.failures)),
                    ("turns".to_string(), f64::from(game.turn)),
                ])
            })
            .collect();
        let mut recorded = recorded;
        let frames = match start.map(|g| frames(g, &recorded)).transpose() {
            Ok(f) => f,
            Err(e) => return GameRecord::failed(seed, steps, e, false),
        };
        if let (true, Some(Outcome::Lost { cause })) = (trace, game.outcome) {
            if let Some(last) = recorded.steps.last_mut() {
                let t = last.text.get_or_insert_with(String::new);
                t.push_str(&format!(" | Porażka: {}", cause_text(cause)));
            }
        }
        GameRecord {
            seed,
            index: 0,
            profiles: Vec::new(),
            scores,
            metrics,
            winners,
            outcome,
            steps,
            error: None,
            step_limit: false,
            trace: trace.then_some(recorded),
            frames,
        }
    }
}
