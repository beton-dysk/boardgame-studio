//! Adapter that plugs civ-draft into the generic simulation [`lab`]: schema
//! (players, wonder sides, bot profiles, metrics) and `run_game`.
//!
//! Ids and keys are English. Labels and the trace text are Polish; the trace
//! names cards and wonders by numeric id only (names come from the theme
//! layer of the client, see the ids rule in `CLAUDE.md`).

use crate::bot::Preset;
use crate::game::{Action, CivDraft, Config, Payment, Phase, SidePolicy};
use engine::{play_traced, Agent, Game, PlayError, PlayerId};
use lab::{
    Choice, GameLab, GameRecord, MetricDef, OptionField, OptionKind, OutcomeKind, PlayersRange,
    Profile, Scenario, Schema,
};
use std::collections::BTreeMap;

/// Game id in the lab registry.
pub const GAME_ID: &str = "civ-draft";

/// Step limit of one simulated game (a game has about 25 steps).
const MAX_STEPS: usize = 1000;

/// The civ-draft game for the lab.
#[derive(Clone, Copy, Debug, Default)]
pub struct CivDraftLab;

fn side_choices() -> Vec<Choice> {
    let choice = |id: &str, label: &str| Choice {
        id: id.into(),
        label: label.into(),
    };
    vec![
        choice("a", "Strona A"),
        choice("b", "Strona B"),
        choice("random", "Losowa strona"),
    ]
}

fn metric(id: &str, label: &str) -> MetricDef {
    MetricDef {
        id: id.into(),
        label: label.into(),
        unit: "pkt".into(),
        higher_is_better: true,
    }
}

fn parse_sides(options: &serde_json::Value) -> Result<SidePolicy, String> {
    match options.get("sides").and_then(|v| v.as_str()) {
        None | Some("random") => Ok(SidePolicy::Random),
        Some("a") => Ok(SidePolicy::A),
        Some("b") => Ok(SidePolicy::B),
        Some(other) => Err(format!("unknown sides option {other}")),
    }
}

/// Polish description of the joint action at one step, with card and wonder
/// ids only.
fn describe(g: &CivDraft, joint: &[(PlayerId, Action)]) -> String {
    let parts: Vec<String> = joint
        .iter()
        .map(|&(p, a)| {
            let who = format!("Gracz {}", p + 1);
            let what = match a {
                Action::Build { card, payment } => {
                    let how = match payment {
                        Payment::Chain => "łańcuchem".to_string(),
                        Payment::FreeBuild => "za darmo (cud)".to_string(),
                        Payment::Trade { left, right } if left + right > 0 => {
                            format!("handlem (lewy {left}, prawy {right} monet)")
                        }
                        Payment::Trade { .. } => "bez handlu".to_string(),
                    };
                    format!("buduje kartę {card} {how}")
                }
                Action::Wonder { card, left, right } => {
                    let ps = &g.players[p];
                    let stage = ps.stages_built + 1;
                    let trade = if left + right > 0 {
                        format!(" (lewy {left}, prawy {right} monet)")
                    } else {
                        String::new()
                    };
                    format!(
                        "buduje etap {stage} cudu {} kartą {card}{trade}",
                        ps.wonder
                    )
                }
                Action::Discard { card } => format!("odrzuca kartę {card} za monety"),
                Action::BuildFromDiscard { card } => {
                    format!("buduje kartę {card} ze stosu odrzuconych")
                }
            };
            format!("{who} {what}")
        })
        .collect();
    let when = match g.phase {
        Phase::SeventhCard => format!("Epoka {}, siódma karta", g.age),
        Phase::DiscardBuild => format!("Epoka {}, budowa ze stosu odrzuconych", g.age),
        _ => format!("Epoka {}, tura {}", g.age, g.turn),
    };
    format!("{when}: {}", parts.join("; "))
}

impl GameLab for CivDraftLab {
    fn id(&self) -> &'static str {
        GAME_ID
    }

    fn describe(&self) -> Schema {
        Schema {
            game: GAME_ID.into(),
            outcome: OutcomeKind::Competitive,
            players: PlayersRange { min: 3, max: 7 },
            options: vec![OptionField {
                id: "sides".into(),
                label: "Strony cudów świata".into(),
                description: "Którą stronę planszy cudu dostają gracze: zawsze A, zawsze B \
                              albo losowo dla każdego."
                    .into(),
                kind: OptionKind::Enum {
                    choices: side_choices(),
                    default: "random".into(),
                },
            }],
            profiles: Preset::ALL
                .iter()
                .map(|p| Profile {
                    id: p.id().into(),
                    label: p.label().into(),
                    description: p.description().into(),
                })
                .collect(),
            metrics: vec![
                metric("military", "Punkty wojskowe"),
                metric("treasury", "Punkty ze skarbca"),
                metric("wonder", "Punkty z cudu świata"),
                metric("civilian", "Budowle cywilne"),
                metric("commercial", "Budowle handlowe"),
                metric("guilds", "Gildie"),
                metric("science", "Nauka"),
            ],
        }
    }

    fn run_game(&self, scenario: &Scenario, seed: u64, trace: bool) -> GameRecord {
        let fail = |error: String| GameRecord::failed(seed, 0, error, false);
        let sides = match parse_sides(&scenario.options) {
            Ok(s) => s,
            Err(e) => return fail(e),
        };
        if scenario.profiles.len() != scenario.players {
            return fail("need exactly one profile per seat".into());
        }
        let mut agents: Vec<Box<dyn Agent<CivDraft>>> = Vec::with_capacity(scenario.players);
        for (seat, id) in scenario.profiles.iter().enumerate() {
            let Some(preset) = Preset::from_id(id) else {
                return fail(format!("unknown profile {id}"));
            };
            let agent_seed = seed.wrapping_mul(7919).wrapping_add(seat as u64);
            agents.push(preset.agent(agent_seed));
        }
        let mut game = match CivDraft::new_game(&Config { sides }, scenario.players, seed) {
            Ok(g) => g,
            Err(e) => return fail(e.to_string()),
        };
        let describer: engine::Describe<'_, CivDraft> = &describe;
        let (result, recorded) = play_traced(
            &mut game,
            &mut agents,
            MAX_STEPS,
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
        let top = scores.iter().copied().max().unwrap_or(0);
        let winners = (0..scores.len()).filter(|&s| scores[s] == top).collect();
        let metrics = game
            .score_breakdown()
            .iter()
            .map(|b| {
                BTreeMap::from([
                    ("military".to_string(), f64::from(b.military)),
                    ("treasury".to_string(), f64::from(b.treasury)),
                    ("wonder".to_string(), f64::from(b.wonder)),
                    ("civilian".to_string(), f64::from(b.civilian)),
                    ("commercial".to_string(), f64::from(b.commercial)),
                    ("guilds".to_string(), f64::from(b.guilds)),
                    ("science".to_string(), f64::from(b.science)),
                ])
            })
            .collect();
        GameRecord {
            seed,
            index: 0,
            profiles: Vec::new(),
            scores,
            metrics,
            winners,
            outcome: "finished".into(),
            steps,
            error: None,
            step_limit: false,
            trace: trace.then_some(recorded),
            frames: None,
        }
    }
}
