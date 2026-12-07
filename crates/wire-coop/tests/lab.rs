//! The lab adapter of Wire Co-op: schema, risk profiles and trace replay.

use engine::Game;
use lab::{run_one, GameLab, OutcomeKind, Scenario};
use wire_coop::data::{EquipmentSet, GoalDef};
use wire_coop::game::Slot;
use wire_coop::lab::{config_from_options, Frames, FRAMES_VERSION};
use wire_coop::{Action, Outcome, WireCoop, WireCoopLab, GAME_ID};

fn scenario(profile: &str, players: usize, games: u64) -> Scenario {
    Scenario {
        game: GAME_ID.into(),
        players,
        options: serde_json::json!({}),
        profiles: vec![profile.to_string(); players],
        seat_rotation: false,
        games,
        seed: 7,
    }
}

fn win_rate_and_failures(profile: &str) -> (f64, f64, Vec<String>) {
    let sc = scenario(profile, 4, 40);
    let lab = WireCoopLab;
    let records: Vec<_> = (0..sc.games)
        .map(|i| run_one(&lab, &sc, i, false))
        .collect();
    assert!(
        records.iter().all(|r| r.completed()),
        "{profile}: a game failed"
    );
    let n = records.len() as f64;
    let wins = records.iter().filter(|r| !r.winners.is_empty()).count() as f64;
    let failures = records
        .iter()
        .map(|r| r.metrics[0]["failures"])
        .sum::<f64>();
    let outcomes = records.iter().map(|r| r.outcome.clone()).collect();
    (wins / n, failures / n, outcomes)
}

#[test]
fn schema_is_coop_with_four_profiles() {
    let schema = WireCoopLab.describe();
    assert_eq!(schema.outcome, OutcomeKind::Coop);
    assert_eq!((schema.players.min, schema.players.max), (2, 5));
    let ids: Vec<_> = schema.profiles.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(ids, ["ostrozny", "zbalansowany", "odwazny", "losowy"]);
    let options: Vec<_> = schema.options.iter().map(|o| o.id.as_str()).collect();
    assert_eq!(
        options,
        [
            "mission",
            "equipment",
            "goal",
            "rules",
            "on_value_closed",
            "on_miss"
        ]
    );
    let metrics: Vec<_> = schema.metrics.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(metrics, ["failures", "turns"]);
}

#[test]
fn invalid_scenarios_fail_in_the_record() {
    let lab = WireCoopLab;
    let mut sc = scenario("zbalansowany", 4, 1);
    sc.options = serde_json::json!({"mission": "nope"});
    assert!(lab.run_game(&sc, 1, false).error.is_some());
    let sc = scenario("nieznany", 4, 1);
    assert!(lab.run_game(&sc, 1, false).error.is_some());
    let sc = scenario("zbalansowany", 9, 1);
    assert!(lab.run_game(&sc, 1, false).error.is_some());
}

#[test]
fn the_goal_option_is_off_by_default_and_selects_every_goal() {
    let lab = WireCoopLab;
    let off = config_from_options(&serde_json::json!({}), 4).unwrap();
    assert_eq!(off.mission.rules.goal, None);
    let off = config_from_options(&serde_json::json!({"goal": "none"}), 4).unwrap();
    assert_eq!(off.mission.rules.goal, None);
    for id in GoalDef::PRESETS {
        let mut sc = scenario("zbalansowany", 3, 1);
        sc.options = serde_json::json!({ "goal": id });
        for i in 0..3 {
            let record = run_one(&lab, &sc, i, true);
            assert!(record.completed(), "{id}: {:?}", record.error);
            let frames: Frames = serde_json::from_value(record.frames.unwrap()).unwrap();
            assert!(frames.setup.goal.is_some());
            let last = &frames.steps.last().unwrap().status;
            assert_eq!(
                last.outcome == Some(Outcome::Won),
                !record.winners.is_empty()
            );
        }
    }
    let mut sc = scenario("zbalansowany", 3, 1);
    sc.options = serde_json::json!({"goal": "nope"});
    assert!(lab.run_game(&sc, 1, false).error.is_some());
}

#[test]
fn turn_rules_and_events_are_options_with_replays() {
    let lab = WireCoopLab;
    let off = config_from_options(&serde_json::json!({}), 4).unwrap();
    assert!(off.mission.rules.modules().is_empty());
    let all = [
        "peek",
        "free_guess",
        "extra_life",
        "free_token",
        "lose_life",
        "swap_adjacent",
        "swap_stands",
    ];
    for options in [
        serde_json::json!({"rules": ["value_die"]}),
        serde_json::json!({"rules": ["bet", "fuse", "bomb_in_hand"]}),
        serde_json::json!({"on_value_closed": all, "on_miss": all}),
    ] {
        let mut sc = scenario("zbalansowany", 3, 1);
        sc.options = options.clone();
        for i in 0..4 {
            let record = run_one(&lab, &sc, i, true);
            assert!(record.completed(), "{options}: {:?}", record.error);
            let frames: Frames = serde_json::from_value(record.frames.unwrap()).unwrap();
            let config = config_from_options(&sc.options, sc.players).unwrap();
            let mut game = WireCoop::new_game(&config, sc.players, sc.game_seed(i)).unwrap();
            for frame in &frames.steps {
                game.apply(&[(frame.actor, frame.action)]).unwrap();
                assert_eq!(frame.status.die, game.modules.die);
                assert_eq!(frame.status.bomb, game.modules.bomb);
                let owners = frame.status.owners.as_ref();
                assert_eq!(owners.unwrap_or(&frames.setup.owners), &game.owners);
            }
            assert_eq!(game.outcome, frames.steps.last().unwrap().status.outcome);
        }
    }
    for bad in [
        serde_json::json!({"rules": ["nope"]}),
        serde_json::json!({"on_miss": ["nope"]}),
        serde_json::json!({"rules": ["value_die", "fuse"]}),
    ] {
        let mut sc = scenario("zbalansowany", 3, 1);
        sc.options = bad.clone();
        assert!(lab.run_game(&sc, 1, false).error.is_some(), "{bad}");
    }
}

#[test]
fn profiles_differ_measurably() {
    let balanced = win_rate_and_failures("zbalansowany");
    let random = win_rate_and_failures("losowy");
    let cautious = win_rate_and_failures("ostrozny");
    let bold = win_rate_and_failures("odwazny");
    // Random play is far worse than deduction.
    assert!(
        random.0 < balanced.0,
        "random {} vs balanced {}",
        random.0,
        balanced.0
    );
    assert!(random.1 > balanced.1);
    // The risk profiles play differently from the default.
    assert_ne!(cautious.2, balanced.2, "cautious equals balanced");
    assert_ne!(bold.2, balanced.2, "bold equals balanced");
    assert_ne!(cautious.2, bold.2);
}

#[test]
fn frames_reproduce_the_final_result() {
    let lab = WireCoopLab;
    let mut sc = scenario("zbalansowany", 3, 1);
    let equipment: Vec<String> = EquipmentSet::builtin()
        .equipment
        .iter()
        .map(|c| c.id.clone())
        .collect();
    sc.options = serde_json::json!({ "equipment": equipment });
    for i in 0..6 {
        assert!(run_one(&lab, &sc, i, false).frames.is_none());
        let record = run_one(&lab, &sc, i, true);
        assert!(record.completed(), "{:?}", record.error);
        assert_eq!(record, run_one(&lab, &sc, i, true), "deterministic");
        let value = record.frames.clone().expect("frames with a trace");
        let size = value.to_string().len();
        assert!(size < 512 * 1024, "{size} bytes");
        let frames: Frames = serde_json::from_value(value).unwrap();
        assert_eq!(frames.version, FRAMES_VERSION);
        assert_eq!(frames.steps.len(), record.steps);

        // Redraw the table from the initial state and the changes only.
        let config = config_from_options(&sc.options, sc.players).unwrap();
        let mut game = WireCoop::new_game(&config, sc.players, sc.game_seed(i)).unwrap();
        assert_eq!(frames.initial.stands, game.stands);
        let mut stands = frames.initial.stands.clone();
        for frame in &frames.steps {
            for c in &frame.changes {
                stands[c.stand][c.slot] = Slot {
                    wire: c.wire,
                    state: c.state,
                    mark: c.mark,
                    not_values: c.not_values,
                };
            }
            game.apply(&[(frame.actor, frame.action)]).unwrap();
            assert_eq!(stands, game.stands);
        }
        let last = &frames.steps.last().unwrap().status;
        assert_eq!(last.outcome, game.outcome);
        assert_eq!(
            matches!(last.outcome, Some(Outcome::Won)),
            !record.winners.is_empty()
        );
        assert_eq!(f64::from(last.failures), record.metrics[0]["failures"]);
        assert_eq!(f64::from(last.turn), record.metrics[0]["turns"]);
        let events: usize = frames.steps.iter().map(|f| f.events.len()).sum();
        assert_eq!(events, game.log.len());
    }
}

#[test]
fn trace_replays_to_the_same_outcome() {
    let lab = WireCoopLab;
    let sc = scenario("zbalansowany", 3, 1);
    for i in 0..6 {
        let record = run_one(&lab, &sc, i, true);
        assert!(record.completed(), "{:?}", record.error);
        let trace = record.trace.as_ref().expect("trace requested");
        assert_eq!(trace.steps.len(), record.steps);
        assert!(trace
            .steps
            .iter()
            .all(|s| s.text.as_ref().is_some_and(|t| t.starts_with("Tura "))));

        let config = config_from_options(&sc.options, sc.players).unwrap();
        let mut game = WireCoop::new_game(&config, sc.players, sc.game_seed(i)).unwrap();
        for step in &trace.steps {
            let joint: Vec<(usize, Action)> = step
                .seats
                .iter()
                .zip(&step.actions)
                .map(|(&p, a)| (p, serde_json::from_value(a.clone()).unwrap()))
                .collect();
            game.apply(&joint).unwrap();
        }
        assert!(game.to_act().is_empty());
        let won = matches!(game.outcome, Some(Outcome::Won));
        assert_eq!(won, !record.winners.is_empty());
        assert_eq!(f64::from(game.failures), record.metrics[0]["failures"]);
        assert_eq!(f64::from(game.turn), record.metrics[0]["turns"]);
        if let Some(Outcome::Lost { cause }) = game.outcome {
            assert_eq!(cause.as_str(), record.outcome);
        } else {
            assert_eq!(record.outcome, "won");
        }
    }
}
