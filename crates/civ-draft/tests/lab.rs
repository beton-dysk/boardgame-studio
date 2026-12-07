//! Bot personalities and the lab adapter of civ-draft.

use civ_draft::{CivDraft, CivDraftLab, Config, HeuristicAgent, Personality, Preset, SidePolicy};
use engine::{play, Agent, Game};
use lab::{run_batch, run_one, GameLab, Scenario};

const MAX_STEPS: usize = 1000;

/// Final scores of all-heuristic games recorded with the bot before it was
/// parameterised by `Personality`: `(players, seed, scores)`. Game `seed` uses
/// sides `[A, B, Random][seed % 3]` and agent seeds `seed * 31 + seat`.
const GOLDEN: &[(usize, u64, &[i32])] = &[
    (3, 0, &[49, 28, 29]),
    (3, 1, &[42, 38, 35]),
    (3, 2, &[30, 34, 27]),
    (3, 3, &[40, 26, 37]),
    (3, 4, &[28, 34, 44]),
    (3, 5, &[30, 27, 51]),
    (4, 0, &[31, 24, 31, 42]),
    (4, 1, &[36, 32, 35, 35]),
    (4, 2, &[23, 27, 28, 32]),
    (4, 3, &[35, 15, 35, 30]),
    (4, 4, &[29, 46, 21, 43]),
    (4, 5, &[32, 18, 34, 41]),
    (5, 0, &[30, 25, 16, 29, 31]),
    (5, 1, &[23, 47, 38, 37, 47]),
    (5, 2, &[41, 17, 40, 28, 19]),
    (5, 3, &[34, 38, 27, 30, 21]),
    (5, 4, &[32, 46, 18, 20, 28]),
    (5, 5, &[30, 36, 34, 33, 51]),
    (6, 0, &[44, 31, 43, 37, 39, 24]),
    (6, 1, &[17, 49, 31, 33, 35, 29]),
    (6, 2, &[26, 29, 23, 38, 31, 38]),
    (6, 3, &[33, 34, 28, 29, 31, 41]),
    (6, 4, &[37, 25, 46, 34, 24, 37]),
    (6, 5, &[27, 35, 46, 40, 30, 39]),
    (7, 0, &[47, 25, 24, 32, 27, 33, 42]),
    (7, 1, &[34, 33, 34, 22, 26, 16, 38]),
    (7, 2, &[19, 25, 34, 31, 30, 14, 56]),
    (7, 3, &[59, 16, 30, 38, 21, 21, 34]),
    (7, 4, &[16, 44, 20, 38, 22, 37, 48]),
    (7, 5, &[34, 25, 37, 29, 36, 20, 34]),
];

fn play_with(n: usize, seed: u64, make: impl Fn(u64) -> Box<dyn Agent<CivDraft>>) -> Vec<i32> {
    let config = Config {
        sides: [SidePolicy::A, SidePolicy::B, SidePolicy::Random][seed as usize % 3],
    };
    let mut g = CivDraft::new_game(&config, n, seed).unwrap();
    let mut agents: Vec<Box<dyn Agent<CivDraft>>> =
        (0..n).map(|p| make(seed * 31 + p as u64)).collect();
    play(&mut g, &mut agents, MAX_STEPS).unwrap()
}

#[test]
fn default_personality_reproduces_recorded_scores_exactly() {
    for &(n, seed, expected) in GOLDEN {
        let plain = play_with(n, seed, |s| Box::new(HeuristicAgent::new(s)));
        assert_eq!(plain, expected, "{n} players, seed {seed}");
        let explicit = play_with(n, seed, |s| {
            Box::new(HeuristicAgent::with_personality(s, Personality::default()))
        });
        assert_eq!(explicit, expected, "{n} players, seed {seed} (explicit)");
        let preset = play_with(n, seed, |s| Preset::Balanced.agent(s));
        assert_eq!(preset, expected, "{n} players, seed {seed} (preset)");
    }
}

#[test]
fn personalities_change_play() {
    for preset in Preset::ALL {
        if preset == Preset::Balanced {
            continue;
        }
        let differs = (0..4u64).any(|seed| {
            play_with(5, seed, |s| preset.agent(s))
                != play_with(5, seed, |s| Preset::Balanced.agent(s))
        });
        assert!(differs, "{} must play differently from the default", preset.id());
    }
}

#[test]
fn every_preset_plays_complete_games_for_every_player_count() {
    for preset in Preset::ALL {
        for n in 3..=7 {
            for seed in 0..3 {
                let scores = play_with(n, seed, |s| preset.agent(s));
                assert_eq!(scores.len(), n, "{} {n} {seed}", preset.id());
            }
        }
    }
}

#[test]
fn preset_ids_round_trip() {
    for p in Preset::ALL {
        assert_eq!(Preset::from_id(p.id()), Some(p));
        assert!(!p.label().is_empty() && !p.description().is_empty());
    }
    assert_eq!(Preset::Random.personality(), None);
    assert_eq!(Preset::Balanced.personality(), Some(Personality::default()));
    assert_eq!(Preset::from_id("nope"), None);
}

fn scenario(players: usize, profile: &str, games: u64) -> Scenario {
    Scenario {
        game: "civ-draft".into(),
        players,
        options: serde_json::json!({ "sides": "random" }),
        profiles: vec![profile.to_string(); players],
        seat_rotation: false,
        games,
        seed: 11,
    }
}

#[test]
fn schema_describes_players_profiles_and_metrics() {
    let schema = CivDraftLab.describe();
    assert_eq!(schema.game, "civ-draft");
    assert_eq!((schema.players.min, schema.players.max), (3, 7));
    assert_eq!(schema.profiles.len(), Preset::ALL.len());
    assert_eq!(schema.profile_label("warrior"), "Wojownik");
    let metrics: Vec<&str> = schema.metrics.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(
        metrics,
        ["military", "treasury", "wonder", "civilian", "commercial", "guilds", "science"]
    );
    scenario(4, "builder", 1).validate(&schema).unwrap();
}

#[test]
fn adapter_returns_scores_breakdown_metrics_and_trace() {
    for n in 3..=7 {
        for preset in Preset::ALL {
            let sc = scenario(n, preset.id(), 1);
            let rec = run_one(&CivDraftLab, &sc, 0, true);
            assert!(rec.completed(), "{} {n}: {:?}", preset.id(), rec.error);
            assert_eq!(rec.scores.len(), n);
            assert_eq!(rec.metrics.len(), n);
            for (score, m) in rec.scores.iter().zip(&rec.metrics) {
                assert_eq!(m.len(), 7);
                let sum: f64 = m.values().sum();
                assert_eq!(sum as i32, *score, "breakdown sums to the score");
            }
            let top = *rec.scores.iter().max().unwrap();
            assert!(!rec.winners.is_empty());
            assert!(rec.winners.iter().all(|&w| rec.scores[w] == top));
            let trace = rec.trace.as_ref().expect("trace requested");
            assert_eq!(trace.steps.len(), rec.steps);
            assert!(rec.steps >= 18);
            let text = trace.steps[0].text.as_deref().unwrap();
            assert!(text.starts_with("Epoka 1, tura 1: Gracz 1 "), "{text}");
            assert_eq!(trace.steps[0].seats.len(), n);
        }
    }
}

#[test]
fn adapter_is_deterministic_and_trace_is_optional() {
    let sc = scenario(5, "scientist", 3);
    let a = run_batch(&CivDraftLab, &sc);
    let b = run_batch(&CivDraftLab, &sc);
    assert_eq!(a, b);
    assert!(a.iter().all(|r| r.trace.is_none() && r.steps > 0));
}

#[test]
fn adapter_reports_bad_input_as_error_records() {
    let mut sc = scenario(4, "balanced", 1);
    sc.profiles[2] = "nope".into();
    assert!(!CivDraftLab.run_game(&sc, 1, false).completed());
    let mut sc = scenario(4, "balanced", 1);
    sc.options = serde_json::json!({ "sides": "x" });
    assert!(!CivDraftLab.run_game(&sc, 1, false).completed());
    let sc = scenario(2, "balanced", 1);
    assert!(!CivDraftLab.run_game(&sc, 1, false).completed());
    let mut sc = scenario(4, "balanced", 1);
    sc.profiles.pop();
    assert!(!CivDraftLab.run_game(&sc, 1, false).completed());
}

#[test]
fn sides_option_is_honoured() {
    for sides in ["a", "b"] {
        let mut sc = scenario(4, "balanced", 1);
        sc.options = serde_json::json!({ "sides": sides });
        assert!(CivDraftLab.run_game(&sc, 3, false).completed());
    }
}
