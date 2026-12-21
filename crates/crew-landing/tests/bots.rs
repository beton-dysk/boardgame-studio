//! Bots, batch statistics and the lab adapter.

use crew_landing::bot::{BotKind, Effort, Team};
use crew_landing::lab::{scenario_from_options, CrewLandingLab, GAME_ID};
use crew_landing::sim::{builtin, format_report, play, run_game, summarize, to_csv, BUILTIN};
use crew_landing::{CrewLanding, SEATS};
use engine::Game;
use lab::GameLab;
use serde_json::json;

// Altitude spaces are ground-first in a link: reroll rounds 0 and 3 (round-first)
// are generator indices 6 and 3.
const POZ_LINK: &str = "https://skyteam.fly.dev/#(app:((n:Pozna%C5%84-%C5%81awica,c:POZ,s:((),(pc:1),(pc:1,trn:(f,t,t,t,f)),(pc:2,td:1),(pc:1,trn:(t,t,t,f,f)),(td:1),()),clr:auto)),alt:((c:POZ,s:((),(),(),(fg:(reroll)),(),(),(fg:(reroll))))),v:1)";

fn win_rate(name: &str, kind: BotKind, games: u64) -> f64 {
    let scenario = builtin(name).unwrap();
    let wins = (0..games)
        .filter(|&seed| run_game(&scenario, kind, Effort::Fast, seed).unwrap().won)
        .count();
    wins as f64 / games as f64
}

#[test]
fn every_builtin_scenario_is_valid_and_played_to_the_end() {
    for name in BUILTIN {
        let scenario = builtin(name).unwrap();
        scenario.validate().unwrap();
        for kind in BotKind::ALL {
            let record = run_game(&scenario, kind, Effort::Fast, 3).unwrap();
            assert_eq!(record.won, record.cause.is_none(), "{name} {kind:?}");
            assert!(record.round >= 1 && usize::from(record.round) <= scenario.rounds());
        }
    }
    assert!(builtin("nope").is_none());
}

#[test]
fn the_poz_builtin_is_the_link_scenario() {
    let mut from_link = crew_landing::link::scenario_from_link(POZ_LINK, None).unwrap();
    from_link.approach.color = None;
    assert_eq!(builtin("poz").unwrap(), from_link);
}

#[test]
fn games_are_deterministic_per_seed() {
    let scenario = builtin("baseline").unwrap();
    for kind in BotKind::ALL {
        let a = run_game(&scenario, kind, Effort::Fast, 11).unwrap();
        let b = run_game(&scenario, kind, Effort::Fast, 11).unwrap();
        assert_eq!(a.positions, b.positions);
        assert_eq!(a.cause, b.cause);
        assert_eq!(a.steps, b.steps);
    }
}

#[test]
fn bots_see_only_what_a_seat_may_see() {
    // The crew bot works from the view of its seat; the oracle is the only one
    // that gets the whole game. Both play legal moves for a whole game.
    let scenario = builtin("baseline").unwrap();
    let mut game = CrewLanding::new_game(&scenario, SEATS, 5).unwrap();
    let mut team = Team::with_effort([BotKind::Crew, BotKind::Crew], 5, Effort::Fast);
    while !game.is_over() {
        let joint = team.joint(&game);
        assert!(!joint.is_empty());
        for (seat, action) in &joint {
            assert!(game.legal_actions(*seat).contains(action));
        }
        game.apply(&joint).unwrap();
    }
}

#[test]
fn oracle_beats_crew_beats_random_on_the_baseline() {
    let random = win_rate("baseline", BotKind::Random, 60);
    let crew = win_rate("baseline", BotKind::Crew, 60);
    let oracle = win_rate("baseline", BotKind::Oracle, 60);
    assert!(oracle >= crew, "oracle {oracle} < crew {crew}");
    assert!(crew > random, "crew {crew} <= random {random}");
    assert!(
        oracle > 0.3,
        "the oracle should win the baseline often: {oracle}"
    );
}

#[test]
fn summary_report_and_csv_describe_the_batch() {
    let scenario = builtin("baseline").unwrap();
    let records: Vec<_> = (0..20)
        .map(|seed| run_game(&scenario, BotKind::Random, Effort::Fast, seed).unwrap())
        .collect();
    let summary = summarize(&scenario, BotKind::Random, Effort::Fast, 0, &records);
    assert_eq!(summary.games, 20);
    assert_eq!(summary.positions.len(), scenario.rounds());
    // Everyone starts the first round at the start of the approach.
    assert_eq!(summary.positions[0].values().sum::<u64>(), 20);
    let lost: u64 = summary.losses.values().flat_map(|r| r.values()).sum();
    assert_eq!(lost + summary.wins, 20);
    assert!(summary.ci95_low <= summary.win_rate && summary.win_rate <= summary.ci95_high);

    let report = format_report(&summary, scenario.airport());
    assert!(report.contains("win rate"), "{report}");
    assert!(report.contains("dice per game"), "{report}");
    assert!(
        report.contains("position at the start of each round"),
        "{report}"
    );
    let csv = to_csv(&summary);
    assert!(csv.lines().count() > 5);
    assert!(
        csv.lines()
            .skip(1)
            .all(|l| l.starts_with("BASE,random,20,0,")),
        "{csv}"
    );
}

#[test]
fn play_reports_every_joint_action() {
    let scenario = builtin("training").unwrap();
    let game = CrewLanding::new_game(&scenario, SEATS, 2).unwrap();
    let mut seen = 0;
    let record = play(
        game,
        &mut Team::with_effort([BotKind::Random; SEATS], 2, Effort::Fast),
        |_, joint| {
            assert!(!joint.is_empty());
            seen += 1;
        },
    )
    .unwrap();
    assert_eq!(seen, record.steps);
}

fn lab_scenario(profiles: [&str; 2], options: serde_json::Value) -> lab::Scenario {
    lab::Scenario {
        game: GAME_ID.into(),
        players: SEATS,
        options,
        profiles: profiles.map(String::from).to_vec(),
        seat_rotation: false,
        games: 1,
        seed: 1,
    }
}

#[test]
fn lab_schema_is_valid_for_a_scenario_with_every_profile() {
    let lab = CrewLandingLab;
    let schema = lab.describe();
    assert_eq!(schema.game, GAME_ID);
    assert_eq!(schema.profiles.len(), 3);
    for profile in &schema.profiles {
        let s = lab_scenario([&profile.id, &profile.id], json!({}));
        s.validate(&schema).unwrap();
    }
}

#[test]
fn lab_runs_a_game_with_a_link_and_a_trace() {
    let options = json!({"link": POZ_LINK, "effort": "fast"});
    let record =
        CrewLandingLab.run_game(&lab_scenario(["wyrocznia", "wyrocznia"], options), 4, true);
    assert_eq!(record.error, None);
    assert_eq!(record.scores.len(), SEATS);
    assert_eq!(record.metrics.len(), SEATS);
    assert!(record.metrics[0].contains_key("round"));
    let trace = record.trace.unwrap();
    assert_eq!(trace.steps.len(), record.steps);
    assert!(trace.steps[0]
        .text
        .as_deref()
        .unwrap()
        .starts_with("Runda 1"));
}

#[test]
fn lab_reports_bad_input_as_failed_games() {
    let run = |profiles: [&str; 2], options| {
        CrewLandingLab.run_game(&lab_scenario(profiles, options), 1, false)
    };
    assert!(run(["zaloga", "nie-ma"], json!({})).error.is_some());
    assert!(run(["losowy", "losowy"], json!({"scenario": "nope"}))
        .error
        .is_some());
    assert!(run(["losowy", "losowy"], json!({"effort": "max"}))
        .error
        .is_some());
    assert!(run(["losowy", "losowy"], json!({"link": "(app:("}))
        .error
        .is_some());
    assert!(run(["losowy", "losowy"], json!({"custom": {"bogus": 1}}))
        .error
        .is_some());
    assert!(run(["losowy", "losowy"], json!({"scenario": "baseline"}))
        .error
        .is_none());
}

#[test]
fn scenario_options_prefer_custom_then_link_then_name() {
    assert_eq!(
        scenario_from_options(&json!({})).unwrap(),
        builtin("training").unwrap()
    );
    assert_eq!(
        scenario_from_options(&json!({"scenario": "poz", "link": null})).unwrap(),
        builtin("poz").unwrap()
    );
    let linked = scenario_from_options(&json!({"scenario": "baseline", "link": POZ_LINK})).unwrap();
    assert_eq!(linked.approach.code, "POZ");
    let custom = serde_json::to_value(builtin("baseline").unwrap()).unwrap();
    let c = scenario_from_options(&json!({"link": POZ_LINK, "custom": custom})).unwrap();
    assert_eq!(c.approach.code, "BASE");
    assert!(scenario_from_options(&json!({"link": 3})).is_err());
}
