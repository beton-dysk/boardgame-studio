//! Adapter that plugs Crew Landing into the generic simulation [`lab`]: schema
//! (scenario, bot profiles, metrics) and `run_game`, reusing [`crate::sim`].
//!
//! Ids and keys are English or the lab's Polish profile ids; labels are Polish.
//! Besides the built-in `scenario` choices, a run may carry a track generator
//! `link` (and `track`, the approach code) or a full `custom` scenario object in
//! its options.

use crate::bot::{BotKind, Effort, Team};
use crate::game::{Action, CrewLanding, PILOT, SEATS};
use crate::link::scenario_from_link;
use crate::scenario::Scenario;
use crate::sim::{builtin, play, slot_name};
use engine::{Game, PlayerId};
use lab::{
    Choice, GameLab, GameRecord, MetricDef, OptionField, OptionKind, OutcomeKind, PlayersRange,
    Profile, Schema, TraceStep,
};
use std::collections::BTreeMap;

/// Game id in the lab registry.
pub const GAME_ID: &str = "crew-landing";

/// Profile id, label, description and bot.
const PROFILES: [(&str, &str, &str, BotKind); 3] = [
    (
        "zaloga",
        "Załoga",
        "Widzi tylko własne kości i planszę, a ruchy sprawdza na wylosowanych układach \
         kości partnera. Realistyczna ocena trudności.",
        BotKind::Crew,
    ),
    (
        "wyrocznia",
        "Wyrocznia",
        "Widzi kości obu pilotów, jakby mogli swobodnie rozmawiać. Górna granica szans.",
        BotKind::Oracle,
    ),
    (
        "losowy",
        "Losowy",
        "Wybiera dowolny dozwolony ruch. Punkt odniesienia dla pozostałych.",
        BotKind::Random,
    ),
];

/// Slots counted per seat in the metrics.
const SPENT: [(&str, &str); 7] = [
    ("radio", "Kości w radiu"),
    ("gear", "Kości w podwoziu"),
    ("flaps", "Kości w klapach"),
    ("brakes", "Kości w hamulcach"),
    ("concentration", "Kości w koncentracji"),
    ("axis", "Kości na osi"),
    ("engines", "Kości w silnikach"),
];

/// The Crew Landing game for the lab.
#[derive(Clone, Copy, Debug, Default)]
pub struct CrewLandingLab;

/// The scenario of the options: `custom`, else `link`, else the built-in
/// `scenario`.
pub fn scenario_from_options(options: &serde_json::Value) -> Result<Scenario, String> {
    let given = |key: &str| options.get(key).filter(|v| !v.is_null());
    let text = |key: &str| match given(key) {
        None => Ok(None),
        Some(v) => v
            .as_str()
            .map(|s| Some(s).filter(|s| !s.is_empty()))
            .ok_or_else(|| format!("{key} must be a text")),
    };
    if let Some(custom) = given("custom") {
        return Scenario::from_json(&custom.to_string()).map_err(|e| e.to_string());
    }
    if let Some(link) = text("link")? {
        return scenario_from_link(link, text("track")?).map_err(|e| e.to_string());
    }
    let name = text("scenario")?.unwrap_or("training");
    builtin(name).ok_or_else(|| format!("unknown scenario {name}"))
}

/// Rounds with a "position after round" metric (`pos1` ... `pos8`).
pub const POSITION_ROUNDS: usize = 8;

/// What the panel shows about a pasted generator link before a run.
#[derive(Clone, Debug, serde::Serialize)]
pub struct LinkInspection {
    /// Codes of the approach tracks of the link.
    pub tracks: Vec<String>,
    /// The track chosen (the only one, or the requested code).
    pub track: Option<String>,
    /// Position of the airport (0 = airport, start = airport spaces).
    pub airport: Option<usize>,
    pub rounds: Option<usize>,
    /// Features the engine ignores (plain English ids).
    pub unsupported: Vec<String>,
    /// Why the chosen track cannot be played, if so.
    pub error: Option<String>,
}

/// Reads a generator link for the panel: its tracks, the unsupported
/// features of the chosen one and whether it can be played.
pub fn inspect_link(link: &str, track: Option<&str>) -> Result<LinkInspection, String> {
    let tracks = crate::link::parse_link(link).map_err(|e| e.to_string())?;
    let codes: Vec<String> = tracks.approach.iter().map(|t| t.code.clone()).collect();
    let mut out = LinkInspection {
        track: match (track, codes.as_slice()) {
            (Some(code), _) => Some(code.to_string()),
            (None, [only]) => Some(only.clone()),
            _ => None,
        },
        tracks: codes,
        airport: None,
        rounds: None,
        unsupported: Vec::new(),
        error: None,
    };
    if out.track.is_none() {
        return Ok(out);
    }
    match scenario_from_link(link, track).and_then(|s| {
        let game = CrewLanding::new_game(&s, SEATS, 0).map_err(|e| {
            crate::scenario::ScenarioError(e.to_string())
        })?;
        out.airport = Some(s.airport());
        out.rounds = Some(s.rounds());
        out.unsupported = game
            .board()
            .unsupported
            .iter()
            .map(|u| u.to_string().replace("unsupported module: ", ""))
            .collect();
        Ok(())
    }) {
        Ok(()) => {}
        Err(e) => out.error = Some(e.to_string()),
    }
    Ok(out)
}

fn metric(id: &str, label: &str, unit: &str) -> MetricDef {
    MetricDef {
        id: id.into(),
        label: label.into(),
        unit: unit.into(),
        higher_is_better: false,
    }
}

fn trace_text(game: &CrewLanding, joint: &[(PlayerId, Action)]) -> String {
    let parts: Vec<String> = joint
        .iter()
        .map(|(seat, action)| {
            let who = if *seat == PILOT {
                "Pilot"
            } else {
                "Drugi pilot"
            };
            let what = match action {
                Action::Place { die, value, slot } => {
                    let coffee = if die == value {
                        String::new()
                    } else {
                        format!(" (kość {die}, kawa)")
                    };
                    format!("kładzie {value}{coffee} na: {}", slot_name(*slot))
                }
                Action::SpendReroll => "wydaje żeton przerzutu".into(),
                Action::Reroll { dice } => format!("przerzuca {dice:?}"),
                #[allow(unreachable_patterns)]
                other => format!("{other:?}"),
            };
            format!("{who} {what}")
        })
        .collect();
    let board = game.board();
    format!(
        "Runda {}, pozycja {}, oś {}: {}",
        board.round + 1,
        board.position,
        board.axis,
        parts.join("; ")
    )
}

impl GameLab for CrewLandingLab {
    fn id(&self) -> &'static str {
        GAME_ID
    }

    fn describe(&self) -> Schema {
        let mut metrics = vec![
            metric("round", "Runda rozstrzygnięcia", "rund"),
            metric("position", "Pozycja na podejściu", "pól"),
            metric("coffee", "Wydana kawa", "szt."),
            metric("rerolls", "Wydane przerzuty", "szt."),
        ];
        for k in 1..=POSITION_ROUNDS {
            metrics.push(metric(
                &format!("pos{k}"),
                &format!("Pozycja po rundzie {k}"),
                "pól",
            ));
        }
        metrics.extend(SPENT.iter().map(|(id, label)| metric(id, label, "szt.")));
        Schema {
            game: GAME_ID.into(),
            outcome: OutcomeKind::Coop,
            players: PlayersRange {
                min: SEATS,
                max: SEATS,
            },
            options: vec![
                OptionField {
                    id: "scenario".into(),
                    label: "Scenariusz".into(),
                    description: "Podejście do lądowania. Własny tor z generatora można podać \
                              w opcji `link` (API)."
                        .into(),
                    kind: OptionKind::Enum {
                        choices: [
                            ("training", "Treningowy"),
                            ("poz", "Poznań-Ławica (POZ)"),
                            ("baseline", "Bazowy (same samoloty)"),
                        ]
                        .map(|(id, label)| Choice {
                            id: id.into(),
                            label: label.into(),
                        })
                        .to_vec(),
                        default: "training".into(),
                    },
                },
                OptionField {
                    id: "effort".into(),
                    label: "Wysiłek botów".into(),
                    description: "Jak długo boty myślą: szybko (przybliżone wyniki), normalnie \
                              albo dokładnie (wielokrotnie wolniej)."
                        .into(),
                    kind: OptionKind::Enum {
                        choices: [
                            ("fast", "Szybko"),
                            ("normal", "Normalnie"),
                            ("deep", "Dokładnie"),
                        ]
                        .map(|(id, label)| Choice {
                            id: id.into(),
                            label: label.into(),
                        })
                        .to_vec(),
                        default: "fast".into(),
                    },
                },
            ],
            profiles: PROFILES
                .iter()
                .map(|&(id, label, description, _)| Profile {
                    id: id.into(),
                    label: label.into(),
                    description: description.into(),
                })
                .collect(),
            metrics,
        }
    }

    fn run_game(&self, scenario: &lab::Scenario, seed: u64, trace: bool) -> GameRecord {
        let fail = |error: String| GameRecord::failed(seed, 0, error, false);
        if scenario.players != SEATS || scenario.profiles.len() != SEATS {
            return fail("the game needs 2 players with one profile each".into());
        }
        let flight = match scenario_from_options(&scenario.options) {
            Ok(s) => s,
            Err(e) => return fail(e),
        };
        let mut kinds = [BotKind::Random; SEATS];
        for (kind, id) in kinds.iter_mut().zip(&scenario.profiles) {
            match PROFILES.iter().find(|p| p.0 == id) {
                Some(p) => *kind = p.3,
                None => return fail(format!("unknown profile {id}")),
            }
        }
        let effort = match scenario.options.get("effort").filter(|v| !v.is_null()) {
            None => Effort::Fast,
            Some(v) => match v.as_str().map(str::parse::<Effort>) {
                Some(Ok(effort)) => effort,
                Some(Err(e)) => return fail(e),
                None => return fail("effort must be a text".into()),
            },
        };
        let game = match CrewLanding::new_game(&flight, SEATS, seed) {
            Ok(g) => g,
            Err(e) => return fail(e.to_string()),
        };
        let mut recorded = lab::Trace::default();
        let observe = |game: &CrewLanding, joint: &[(PlayerId, Action)]| {
            if trace {
                recorded.steps.push(TraceStep {
                    seats: joint.iter().map(|(seat, _)| *seat).collect(),
                    actions: joint
                        .iter()
                        .map(|(_, a)| serde_json::to_value(a).unwrap_or_default())
                        .collect(),
                    text: Some(trace_text(game, joint)),
                });
            }
        };
        let played = match play(game, &mut Team::with_effort(kinds, seed, effort), observe) {
            Ok(p) => p,
            Err(e) => return fail(e),
        };
        let metrics = (0..SEATS)
            .map(|seat| {
                let mut values = BTreeMap::from([
                    ("round".to_string(), f64::from(played.round)),
                    (
                        "position".to_string(),
                        played.positions.last().copied().unwrap_or(0) as f64,
                    ),
                    ("coffee".to_string(), f64::from(played.coffee_spent)),
                    ("rerolls".to_string(), f64::from(played.rerolls_spent)),
                ]);
                for k in 1..=POSITION_ROUNDS {
                    // After the game ended the last position stays.
                    let at = played
                        .positions
                        .get(k)
                        .or(played.positions.last())
                        .copied()
                        .unwrap_or(0);
                    values.insert(format!("pos{k}"), at as f64);
                }
                for (slot, _) in SPENT {
                    let n = played.dice[seat].get(slot).copied().unwrap_or(0);
                    values.insert(slot.to_string(), f64::from(n));
                }
                values
            })
            .collect();
        GameRecord {
            seed,
            index: 0,
            profiles: Vec::new(),
            scores: vec![i32::from(played.won); SEATS],
            metrics,
            winners: if played.won {
                (0..SEATS).collect()
            } else {
                Vec::new()
            },
            outcome: played.cause.unwrap_or_else(|| "won".into()),
            steps: played.steps,
            error: None,
            step_limit: false,
            trace: trace.then_some(recorded),
            frames: None,
        }
    }
}
