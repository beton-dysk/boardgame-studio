//! Mission goals (`rules.goal`): rules of every goal, and the bots playing
//! them to the end.

mod common;

use common::*;
use engine::{Agent, Game, Rng};
use wire_coop::knowledge::Knowledge;
use wire_coop::sim::{run_batch, simulate, to_csv, AgentKind};
use wire_coop::{
    Action, Config, DeductionAgent, Event, Goal, GoalDef, LossCause, Outcome, SlotState,
    StreakState, WireCoop,
};

/// A bare mission with this goal and these extra mission fields.
fn goal_config(wires: &str, goal: &str, extra: &str) -> Config {
    let extra = if extra.is_empty() {
        String::new()
    } else {
        format!(", {extra}")
    };
    bare(wires, &format!("\"rules\": {{\"goal\": {goal}}}{extra}"))
}

fn lost(cause: LossCause) -> Option<Outcome> {
    Some(Outcome::Lost { cause })
}

fn preset(id: &str) -> Config {
    let mut config = Config::default();
    config.mission.rules.goal = Some(GoalDef::preset(id).expect("preset"));
    config
}

const HUNT_WIRES: &str = r#"{"number:1": 2, "number:2": 2,
    "hazard:1.5": 1, "hazard:2.5": 1, "hazard:3.5": 1}"#;

fn hunt(goal: &str) -> WireCoop {
    let config = goal_config(HUNT_WIRES, goal, "\"failure_limit\": 5");
    WireCoop::new_with_deal(
        &config,
        2,
        &[
            vec!["number:1", "hazard:3.5"],
            vec!["number:1", "hazard:1.5"],
            vec!["number:2"],
            vec!["number:2", "hazard:2.5"],
        ],
    )
    .unwrap()
}

fn declare(stand: usize, slot: usize) -> Action {
    Action::Declare {
        target: at(stand, slot),
    }
}

#[test]
fn red_hunt_wins_by_declaring_players_plus_one_hazards() {
    let mut g = hunt(r#"{"type": "red_hunt"}"#);
    assert_eq!(
        g.rules.goal,
        Some(Goal::RedHunt {
            target: 3,
            forgiving: false
        })
    );
    act(&mut g, 0, declare(1, 1)).unwrap();
    assert_eq!(g.stands[1][1].state, SlotState::Cut);
    act(&mut g, 1, declare(0, 1)).unwrap();
    assert_eq!(g.outcome, None);
    act(&mut g, 0, declare(3, 1)).unwrap();
    assert_eq!(g.outcome, Some(Outcome::Won), "numbers are still uncut");
    assert_eq!(g.failures, 0);
}

#[test]
fn red_hunt_wrong_declaration_loses_or_costs_two_failures() {
    let mut strict = hunt(r#"{"type": "red_hunt"}"#);
    act(&mut strict, 0, declare(1, 0)).unwrap();
    assert_eq!(strict.outcome, lost(LossCause::WrongDeclaration));

    let mut soft = hunt(r#"{"type": "red_hunt", "forgiving": true}"#);
    act(&mut soft, 0, declare(1, 0)).unwrap();
    assert_eq!((soft.outcome, soft.failures), (None, 2));
    assert_eq!(soft.stands[1][0].state, SlotState::Marked);
}

#[test]
fn red_hunt_adds_missing_hazards_and_other_missions_have_no_declarations() {
    for players in 2..=5 {
        let g = WireCoop::new_game(&preset("red_hunt"), players, 7).unwrap();
        let hazards: u32 = g
            .wires
            .iter()
            .filter(|t| t.ends_game_on_cut)
            .map(|t| t.copies)
            .sum();
        assert_eq!(hazards, players as u32 + 1);
    }
    let plain = bare(r#"{"number": 2}"#, "");
    let mut g = WireCoop::new_game(&plain, 2, 1).unwrap();
    let active = g.active;
    let target = g.stands.len() - 1 - active;
    assert!(!g
        .legal_actions(active)
        .iter()
        .any(|a| matches!(a, Action::Declare { .. })));
    assert!(act(&mut g, active, declare(target, 0)).is_err());
}

const STREAK_DEAL: [[&str; 2]; 4] = [
    ["number:1", "number:3"],
    ["number:1", "number:3"],
    ["number:2", "number:4"],
    ["number:2", "number:4"],
];

fn streak(forgiving: bool) -> WireCoop {
    let goal = format!(r#"{{"type": "streak", "length": 3, "forgiving": {forgiving}}}"#);
    let config = goal_config(
        r#"{"number:1": 2, "number:2": 2, "number:3": 2, "number:4": 2}"#,
        &goal,
        "\"failure_limit\": 5",
    );
    let deal: Vec<Vec<&str>> = STREAK_DEAL.iter().map(|s| s.to_vec()).collect();
    WireCoop::new_with_deal(&config, 2, &deal).unwrap()
}

#[test]
fn streak_wins_with_consecutive_ascending_cuts() {
    let mut g = streak(false);
    guess_at(&mut g, 0, at(1, 0), "number:1").unwrap();
    guess_at(&mut g, 1, at(2, 0), "number:2").unwrap();
    assert_eq!(
        g.streak,
        Some(StreakState {
            value: 2,
            length: 2
        })
    );
    guess_at(&mut g, 0, at(1, 1), "number:3").unwrap();
    assert_eq!(g.outcome, Some(Outcome::Won));
}

/// Four copies of 1-4, one of each on every stand (slot = value - 1).
fn long_streak(forgiving: bool) -> WireCoop {
    let goal = format!(r#"{{"type": "streak", "length": 3, "forgiving": {forgiving}}}"#);
    let config = goal_config(
        r#"{"number:1": 4, "number:2": 4, "number:3": 4, "number:4": 4}"#,
        &goal,
        "\"failure_limit\": 5",
    );
    let stand = vec!["number:1", "number:2", "number:3", "number:4"];
    WireCoop::new_with_deal(&config, 2, &vec![stand; 4]).unwrap()
}

#[test]
fn streak_resets_or_steps_back() {
    let one = StreakState {
        value: 1,
        length: 1,
    };
    for forgiving in [false, true] {
        let mut g = long_streak(forgiving);
        guess_at(&mut g, 0, at(1, 0), "number:1").unwrap();
        guess_at(&mut g, 1, at(0, 1), "number:2").unwrap();
        // A miss.
        guess_at(&mut g, 0, at(1, 2), "number:4").unwrap();
        assert_eq!(g.streak, forgiving.then_some(one));
    }
    // Another cut: strict starts again (from 4 no run of 3 fits), forgiving
    // keeps the streak.
    for forgiving in [false, true] {
        let mut g = long_streak(forgiving);
        guess_at(&mut g, 0, at(1, 0), "number:1").unwrap();
        guess_at(&mut g, 1, at(0, 3), "number:4").unwrap();
        assert_eq!(g.streak, forgiving.then_some(one));
    }
}

#[test]
fn streak_that_cannot_happen_any_more_loses() {
    let mut g = streak(false);
    // All 4s are cut: 1-3 is still possible.
    guess_at(&mut g, 0, at(3, 1), "number:4").unwrap();
    assert_eq!(g.outcome, None);
    // All 3s too: no run of three values is left.
    guess_at(&mut g, 1, at(0, 1), "number:3").unwrap();
    assert_eq!(g.outcome, lost(LossCause::GoalImpossible));
}

fn vip(goal: &str) -> WireCoop {
    let config = goal_config(r#"{"number:1": 2, "number:2": 2, "number:3": 2}"#, goal, "");
    WireCoop::new_with_deal(
        &config,
        2,
        &[
            vec!["number:1"],
            vec!["number:1"],
            vec!["number:3", "number:3"],
            vec!["number:2", "number:2"],
        ],
    )
    .unwrap()
}

#[test]
fn vip_wins_when_the_stands_of_the_seat_are_empty() {
    let mut g = vip(r#"{"type": "vip", "seat": 1}"#);
    guess_at(&mut g, 0, at(1, 0), "number:1").unwrap();
    act(
        &mut g,
        1,
        Action::SoloCut {
            wire: 1, // number:2
        },
    )
    .unwrap();
    assert_eq!(g.outcome, Some(Outcome::Won), "the 3s are still uncut");
}

#[test]
fn core_keeps_the_last_wire_of_the_seat_for_the_end() {
    let mut g = vip(r#"{"type": "core", "seat": 1}"#);
    let two = wire(&g, "number:2");
    guess_at(&mut g, 0, at(1, 0), "number:1").unwrap();
    // Seat 1 holds only its pair, seat 0 still holds wires.
    let solo = Action::SoloCut { wire: two };
    assert!(!g.legal_actions(1).contains(&solo));
    assert!(act(&mut g, 1, solo).is_err());

    let mut g = vip(r#"{"type": "core", "seat": 1}"#);
    let three = wire(&g, "number:3");
    act(&mut g, 0, Action::SoloCut { wire: three }).unwrap();
    // This cuts the last wire of seat 0; seat 1 keeps its pair.
    guess_at(&mut g, 1, at(0, 0), "number:1").unwrap();
    assert_eq!(g.active, 1, "seat 0 has nothing left");
    act(&mut g, 1, Action::SoloCut { wire: two }).unwrap();
    assert_eq!(g.outcome, Some(Outcome::Won));
}

#[test]
fn core_and_vip_pick_a_seat() {
    let mut seats = std::collections::BTreeSet::new();
    for seed in 0..40 {
        let g = WireCoop::new_game(&preset("core"), 4, seed).unwrap();
        let Some(Goal::Core { seat }) = g.rules.goal else {
            panic!("no core goal")
        };
        assert!((0..g.wires.len()).any(|w| g.held(seat, w) >= 2));
        seats.insert(seat);
    }
    assert!(seats.len() > 1, "the seat is random");
    let hazards = goal_config(
        r#"{"number": 2, "hazard:3.5": 1}"#,
        r#"{"type": "core"}"#,
        "",
    );
    assert!(WireCoop::new_game(&hazards, 2, 1).is_err());
    let missing = goal_config(r#"{"number": 2}"#, r#"{"type": "vip", "seat": 3}"#, "");
    assert!(WireCoop::new_game(&missing, 2, 1).is_err());
}

fn mines(limit: u32, helpers: bool) -> WireCoop {
    let mut config = goal_config(
        r#"{"number:1": 2, "number:2": 2, "number:3": 2}"#,
        r#"{"type": "minefields", "values": [3]}"#,
        &format!("\"failure_limit\": {limit}"),
    );
    config.mission.rules.helpers = helpers;
    WireCoop::new_with_deal(
        &config,
        2,
        &[
            vec!["number:1", "number:3"],
            vec!["number:1", "number:3"],
            vec!["number:2"],
            vec!["number:2"],
        ],
    )
    .unwrap()
}

#[test]
fn mined_wires_cost_two_failures_and_are_removed() {
    let mut g = mines(5, false);
    let three = wire(&g, "number:3");
    // A mined value cannot be named.
    assert!(guess_at(&mut g, 0, at(1, 0), "number:3").is_err());
    guess_at(&mut g, 0, at(1, 1), "number:1").unwrap();
    assert_eq!((g.failures, g.outcome), (2, None));
    assert_eq!(g.stands[1][1].state, SlotState::Cut);
    assert!(g.log.contains(&Event::Mine {
        actor: 0,
        target: at(1, 1),
        wire: three
    }));
    guess_at(&mut g, 1, at(0, 0), "number:1").unwrap();
    guess_at(&mut g, 0, at(3, 0), "number:2").unwrap();
    assert_eq!(g.outcome, Some(Outcome::Won), "a mined wire is still uncut");

    let mut g = mines(2, false);
    guess_at(&mut g, 0, at(1, 1), "number:1").unwrap();
    assert_eq!(g.outcome, lost(LossCause::FailureLimit));
}

#[test]
fn the_detector_sets_off_a_mine_it_points_at() {
    let mut g = mines(5, true);
    let action = Action::DoubleDetector {
        a: at(1, 0),
        b: at(1, 1),
        own: own(&g, 0, "number:1"),
    };
    act(&mut g, 0, action).unwrap();
    assert_eq!(g.failures, 2);
    assert_eq!(g.stands[1][1].state, SlotState::Cut);
    assert_eq!(g.stands[1][0].state, SlotState::Hidden, "nothing else");
    assert!(g.helper_used[0]);
}

#[test]
fn minefields_draws_two_values() {
    let g = WireCoop::new_game(&preset("minefields"), 4, 3).unwrap();
    let Some(Goal::Minefields { values }) = &g.rules.goal else {
        panic!("no minefields")
    };
    assert_eq!(values.len(), 2);
}

#[test]
fn collector_wins_with_pairs_of_different_values() {
    let config = goal_config(
        r#"{"number:1": 2, "number:2": 2, "number:3": 2}"#,
        r#"{"type": "collector", "values": 2}"#,
        "",
    );
    let deal = [
        vec!["number:1", "number:3"],
        vec!["number:1", "number:3"],
        vec!["number:2"],
        vec!["number:2"],
    ];
    let mut g = WireCoop::new_with_deal(&config, 2, &deal).unwrap();
    guess_at(&mut g, 0, at(1, 0), "number:1").unwrap();
    assert_eq!(g.outcome, None);
    guess_at(&mut g, 1, at(2, 0), "number:2").unwrap();
    assert_eq!(g.outcome, Some(Outcome::Won));

    // Eight different values need eight values in play.
    let few = goal_config(r#"{"number:1": 2}"#, r#"{"type": "collector"}"#, "");
    assert!(WireCoop::new_game(&few, 2, 1).is_err());
}

#[test]
fn determinize_keeps_the_goal() {
    let mut g = streak(false);
    guess_at(&mut g, 0, at(1, 0), "number:1").unwrap();
    let copy = WireCoop::determinize(&g.view(1), &mut Rng::seed_from_u64(1));
    assert_eq!(copy.rules.goal, g.rules.goal);
    assert_eq!(copy.streak, g.streak);
}

#[test]
fn a_mined_value_does_not_block_the_sequence() {
    let mut config = bare(
        r#"{"number:1": 2, "number:2": 2, "number:3": 2}"#,
        r#""rules": {"sequence": [[1], [2], [3]],
            "goal": {"type": "minefields", "values": [1]}}"#,
    );
    config.mission.failure_limit = Some(5);
    for seed in 0..20 {
        let g = WireCoop::new_game(&config, 2, seed).unwrap();
        let two = wire(&g, "number:2");
        let names_two = g.legal_actions(g.active).iter().any(|a| match *a {
            Action::Guess { own, .. } => g.stands[own.stand][own.slot].wire == two,
            Action::SoloCut { wire } => wire == two,
            _ => false,
        });
        assert_eq!(names_two, g.held(g.active, two) > 0);
    }
}

/// Plays games of every goal and checks at every step that the deductions of
/// every seat allow the true wire, and that every legal action applies.
#[test]
fn deductions_stay_sound_with_every_goal() {
    for id in GoalDef::PRESETS {
        let mut config = preset(id);
        config.mission.failure_limit = Some(20);
        for seed in 0..6 {
            let players = 2 + seed as usize % 4;
            let mut g = WireCoop::new_game(&config, players, seed).unwrap();
            let mut bots: Vec<DeductionAgent> = (0..players)
                .map(|p| DeductionAgent::with_samples(seed + p as u64, 16))
                .collect();
            let mut rng = Rng::seed_from_u64(seed);
            let mut steps = 0;
            while g.outcome.is_none() {
                for seat in 0..players {
                    let view = g.view(seat);
                    let k = Knowledge::new(&view);
                    assert!(k.consistent, "{id} seed {seed} step {steps}");
                    for (var, domain) in k.vars.iter().zip(&k.domains) {
                        let actual = g.stands[var.stand][var.slot].wire;
                        assert!(domain & (1 << actual) != 0, "{id} seed {seed}");
                    }
                }
                let seat = g.active;
                let legal = g.legal_actions(seat);
                assert!(legal.iter().any(|a| !a.is_free()), "{id} seed {seed}");
                if steps % 5 == 0 {
                    for &action in &legal {
                        g.clone().apply(&[(seat, action)]).unwrap();
                    }
                }
                // Mostly the bot, sometimes any move that does not end a hunt.
                let mut action = bots[seat].choose(&g.view(seat), &legal);
                if rng.below(4) == 0 {
                    let any = *rng.choose(&legal).unwrap();
                    let fatal = matches!(any, Action::Declare { .. }) && id == "red_hunt";
                    if !fatal {
                        action = any;
                    }
                }
                g.apply(&[(seat, action)]).unwrap();
                steps += 1;
                assert!(steps < 400, "{id} seed {seed} does not end");
            }
        }
    }
}

#[test]
fn every_goal_runs_in_the_simulator() {
    for id in GoalDef::PRESETS {
        let config = preset(id);
        for players in 2..=5 {
            for agent in [AgentKind::Deduction, AgentKind::Random] {
                let games = run_batch(&config, players, 8, 11, agent)
                    .unwrap_or_else(|e| panic!("{id} with {players} players: {e}"));
                assert_eq!(games.len(), 8);
            }
        }
        let summary = simulate(&config, 4, 4, 1, AgentKind::Deduction).unwrap();
        assert_eq!(summary.goal.as_deref(), Some(id));
        assert!(to_csv(&[summary])
            .lines()
            .next()
            .unwrap()
            .ends_with(",goal"));
    }
}

/// The bot plays toward every goal: it wins far more often than chance.
#[test]
fn the_deduction_bot_plays_toward_the_goals() {
    for id in GoalDef::PRESETS {
        let config = preset(id);
        let smart = simulate(&config, 4, 60, 5, AgentKind::Deduction).unwrap();
        let random = simulate(&config, 4, 60, 5, AgentKind::Random).unwrap();
        println!(
            "{id}: deduction {:.2} random {:.2} {:?}",
            smart.win_rate, random.win_rate, smart.losses
        );
        assert!(smart.wins >= random.wins, "{id}");
    }
}
