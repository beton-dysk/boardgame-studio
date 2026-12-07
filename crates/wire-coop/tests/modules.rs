//! Turn rules (`value_die`, `bet`, `fuse`, `bomb_in_hand`) and events.

mod common;

use common::*;
use engine::{Agent, Game};
use wire_coop::knowledge::{Knowledge, SlotKnowledge};
use wire_coop::sim::{simulate, step_bound, to_csv, AgentKind};
use wire_coop::{
    Ability, Action, Config, DeductionAgent, DieRoll, Event, LossCause, Outcome, SlotState,
    Trigger, WireCoop,
};

const WIRES: &str = r#"{"number:1": 2, "number:2": 2, "number:3": 2, "number:4": 2}"#;

fn config(extra: &str) -> Config {
    bare(WIRES, extra)
}

/// Four players with two wires each; seat `p` holds stand `p`.
fn game(extra: &str) -> WireCoop {
    deal(&config(extra))
}

fn deal(config: &Config) -> WireCoop {
    let rows = vec![
        vec!["number:1", "number:3"],
        vec!["number:1", "number:4"],
        vec!["number:2", "number:3"],
        vec!["number:2", "number:4"],
    ];
    WireCoop::new_with_deal(config, 4, &rows).expect("deal")
}

fn set_die(g: &mut WireCoop, value: u32) {
    g.modules.die = Some(DieRoll {
        dice: [value / 2, value - value / 2],
        value,
    });
}

fn drawn(g: &WireCoop) -> Vec<(Trigger, Ability)> {
    g.log
        .iter()
        .filter_map(|e| match *e {
            Event::Ability {
                trigger, ability, ..
            } => Some((trigger, ability)),
            _ => None,
        })
        .collect()
}

// ---- value die ----

#[test]
fn a_die_turn_cuts_only_the_rolled_value() {
    let mut g = game(r#""rules": {"value_die": true, "setup_marks": false, "helpers": false}"#);
    assert!(matches!(g.log[0], Event::Roll { .. }));
    assert_eq!(g.active, 0, "the captain is asked first");
    set_die(&mut g, 3);
    let legal = g.legal_actions(0);
    assert!(legal.contains(&Action::Pass));
    for action in &legal {
        if let Action::Guess { own: o, .. } = action {
            assert_eq!(g.stands[o.stand][o.slot].wire, wire(&g, "number:3"));
        }
    }
    let other = guess(&g, 0, at(1, 0), "number:1");
    assert!(act(&mut g, 0, other).is_err());
}

#[test]
fn a_hit_restores_all_lives_and_rolls_again() {
    let mut g = game(r#""rules": {"value_die": true, "setup_marks": false, "helpers": false}"#);
    set_die(&mut g, 3);
    g.failures = 3;
    guess_at(&mut g, 0, at(2, 1), "number:3").unwrap();
    assert_eq!((g.failures, g.turn, g.active), (0, 1, 0));
    assert!(matches!(g.log.last(), Some(Event::Roll { .. })));
}

#[test]
fn a_miss_costs_a_life_and_leaves_a_not_mark_without_a_token() {
    let mut g = game(r#""rules": {"value_die": true, "setup_marks": false, "helpers": false}"#);
    set_die(&mut g, 3);
    let tokens = g.tokens_left.clone();
    guess_at(&mut g, 0, at(1, 1), "number:3").unwrap();
    assert_eq!(g.failures, 1);
    let slot = g.stands[1][1];
    assert_eq!((slot.state, slot.not_values), (SlotState::Hidden, 1 << 3));
    assert_eq!(g.tokens_left, tokens);
    // Everybody sees the mark and the bots reason with it.
    let view = g.view(2);
    assert_eq!(view.stands[1][1].not_values, 1 << 3);
    let k = Knowledge::new(&view);
    let SlotKnowledge::Unknown(i) = k.slot(1, 1) else {
        panic!("unknown wire")
    };
    assert_eq!(k.domains[i] & (1 << wire(&g, "number:3")), 0);
}

#[test]
fn nobody_taking_the_die_costs_a_life() {
    let mut g = game(r#""rules": {"value_die": true, "setup_marks": false, "helpers": false}"#);
    set_die(&mut g, 3);
    for seat in 0..3 {
        act(&mut g, seat, Action::Pass).unwrap();
        assert_eq!((g.active, g.failures, g.turn), (seat + 1, 0, 0));
    }
    act(&mut g, 3, Action::Pass).unwrap();
    assert_eq!((g.active, g.failures, g.turn), (0, 1, 1));
    assert!(g
        .log
        .iter()
        .any(|e| matches!(e, Event::NoTaker { value: 3 })));
}

#[test]
fn a_missing_value_becomes_the_next_lower_else_the_highest() {
    let mut g = game(r#""rules": {"value_die": true, "setup_marks": false, "helpers": false}"#);
    assert_eq!(g.die_value([6, 6]), Some(4), "next lower");
    assert_eq!(g.die_value([1, 2]), Some(3));
    // No 1 and 2 left: a roll of 2 takes the highest.
    for key in ["number:1", "number:2"] {
        let w = wire(&g, key);
        for slot in g.stands.iter_mut().flatten().filter(|s| s.wire == w) {
            slot.state = SlotState::Cut;
        }
    }
    assert_eq!(g.die_value([1, 1]), Some(4));
}

#[test]
fn the_die_does_not_go_with_the_fuse_or_a_red_hunt() {
    for extra in [
        r#""rules": {"value_die": true, "fuse": true}"#,
        r#""rules": {"value_die": true, "goal": {"type": "red_hunt"}}"#,
    ] {
        assert!(WireCoop::new_game(&config(extra), 4, 1).is_err(), "{extra}");
    }
}

#[test]
fn a_not_mark_follows_its_wire_through_a_swap() {
    let cards = r#"{"equipment": [{"id": "swap", "uses": 1, "effect": {"type": "swap_wires"}}]}"#;
    let rules = r#""rules": {"value_die": true, "setup_marks": false, "helpers": false}"#;
    let mut g = deal(&with_cards(config(rules), cards));
    set_die(&mut g, 3);
    // Seat 1's 4 is marked "not 3", then swapped for seat 2's 3.
    g.stands[1][1].not_values = 1 << 3;
    let swap = Action::SwapWires {
        card: 0,
        a: at(1, 1),
        b: at(2, 1),
    };
    act(&mut g, 0, swap).unwrap();
    let marked: Vec<_> = g
        .stands
        .iter()
        .flatten()
        .filter(|s| s.not_values != 0)
        .collect();
    assert_eq!(marked.len(), 1);
    assert_eq!(marked[0].wire, wire(&g, "number:4"));
    assert!(Knowledge::new(&g.view(0)).consistent);
}

// ---- bet ----

#[test]
fn a_bet_wins_a_life_or_costs_two() {
    let rules =
        r#""rules": {"bet": true, "setup_marks": false, "helpers": false}, "failure_limit": 5"#;
    let mut g = game(rules);
    g.failures = 2;
    let hit = Action::BetGuess {
        target: at(1, 0),
        own: at(0, 0),
    };
    assert!(g.legal_actions(0).contains(&hit));
    act(&mut g, 0, hit).unwrap();
    assert_eq!(g.failures, 1);
    let miss = Action::BetGuess {
        target: at(2, 0),
        own: own(&g, 1, "number:4"),
    };
    act(&mut g, 1, miss).unwrap();
    assert_eq!(g.failures, 3);

    let mut plain = game(r#""rules": {"setup_marks": false, "helpers": false}"#);
    assert!(act(&mut plain, 0, hit).is_err());
    assert!(!plain.legal_actions(0).contains(&hit));
}

// ---- fuse ----

#[test]
fn a_round_without_a_cut_costs_a_life() {
    let mut g = game(
        r#""rules": {"fuse": true, "setup_marks": false, "helpers": false}, "failure_limit": 9"#,
    );
    // Four misses.
    for (seat, target, key) in [
        (0, at(1, 1), "number:1"),
        (1, at(2, 0), "number:1"),
        (2, at(3, 0), "number:3"),
    ] {
        guess_at(&mut g, seat, target, key).unwrap();
    }
    assert_eq!(g.failures, 3);
    guess_at(&mut g, 3, at(0, 0), "number:4").unwrap();
    assert_eq!(g.failures, 5, "the fourth miss and the fuse");
    assert!(g.log.contains(&Event::Fuse));
    // A cut in the round keeps the fuse quiet.
    guess_at(&mut g, 0, at(1, 0), "number:1").unwrap();
    for (seat, target, key) in [
        (1, at(2, 0), "number:4"),
        (2, at(3, 0), "number:3"),
        (3, at(0, 1), "number:4"),
    ] {
        guess_at(&mut g, seat, target, key).unwrap();
    }
    assert_eq!(g.failures, 8);
}

// ---- bomb in hand ----

#[test]
fn the_bomb_holder_may_not_guess_and_the_bomb_moves_on_a_cut() {
    let mut g = game(r#""rules": {"bomb_in_hand": true, "setup_marks": false, "helpers": false}"#);
    assert_eq!(g.modules.bomb, Some(0));
    assert_eq!(g.legal_actions(0), vec![Action::Pass]);
    let attempt = guess(&g, 0, at(1, 0), "number:1");
    assert!(act(&mut g, 0, attempt).is_err());
    act(&mut g, 0, Action::Pass).unwrap();
    assert_eq!((g.turn, g.active, g.modules.bomb), (1, 1, Some(0)));
    guess_at(&mut g, 1, at(0, 0), "number:1").unwrap();
    assert_eq!(g.modules.bomb, Some(1));
    // A miss leaves it where it is.
    guess_at(&mut g, 2, at(1, 1), "number:2").unwrap();
    assert_eq!(g.modules.bomb, Some(1));
}

// ---- events ----

fn events(on_close: &str, on_miss: &str) -> WireCoop {
    game(&format!(
        r#""rules": {{"setup_marks": false, "helpers": false, "events":
            {{"on_value_closed": [{on_close}], "on_miss": [{on_miss}]}}}}, "failure_limit": 6"#
    ))
}

#[test]
fn closing_a_value_and_missing_draw_abilities() {
    let mut g = events(r#""lose_life""#, r#""extra_life""#);
    guess_at(&mut g, 0, at(1, 0), "number:1").unwrap();
    assert_eq!(drawn(&g), [(Trigger::ValueClosed, Ability::LoseLife)]);
    assert_eq!(g.failures, 1);
    // The miss costs a life and the draw gives one back.
    guess_at(&mut g, 1, at(2, 0), "number:4").unwrap();
    assert_eq!(drawn(&g)[1], (Trigger::Miss, Ability::ExtraLife));
    assert_eq!(g.failures, 1);
}

#[test]
fn a_peek_is_for_the_actor_only() {
    let mut g = events("", r#""peek""#);
    guess_at(&mut g, 0, at(1, 1), "number:1").unwrap();
    let Some(Event::Ability {
        target: Some(target),
        ..
    }) = g.log.last().copied()
    else {
        panic!("{:?}", g.log)
    };
    assert!(g.view(0).stands[target.stand][target.slot].wire.is_some());
    for seat in (1..4).filter(|&p| p != g.owners[target.stand]) {
        assert!(g.view(seat).stands[target.stand][target.slot]
            .wire
            .is_none());
    }
}

#[test]
fn a_free_guess_costs_nothing_and_keeps_the_turn() {
    let mut g = events("", r#""free_guess""#);
    guess_at(&mut g, 0, at(1, 1), "number:1").unwrap();
    assert_eq!((g.modules.free_guesses_of(0), g.failures), (1, 1));
    for (seat, target, key) in [
        (1, at(0, 0), "number:1"),
        (2, at(3, 1), "number:3"),
        (3, at(2, 0), "number:2"),
    ] {
        guess_at(&mut g, seat, target, key).unwrap();
    }
    assert_eq!(g.active, 0);
    let failures = g.failures;
    let free = Action::FreeGuess {
        target: at(2, 1),
        own: own(&g, 0, "number:3"),
    };
    // A hit: no turn is used.
    let (turn, free_before) = (g.turn, g.modules.free_guesses_of(0));
    assert!(g.legal_actions(0).contains(&free));
    act(&mut g, 0, free).unwrap();
    assert_eq!((g.turn, g.failures), (turn, failures));
    assert_eq!(g.modules.free_guesses_of(0), free_before - 1);
    assert_eq!(g.stands[2][1].state, SlotState::Cut);

    // A miss costs nothing either.
    let mut g = events("", r#""free_guess""#);
    g.modules.free_guesses = vec![1, 0, 0, 0];
    let miss = Action::FreeGuess {
        target: at(1, 1),
        own: own(&g, 0, "number:3"),
    };
    act(&mut g, 0, miss).unwrap();
    assert_eq!((g.failures, g.active, g.turn), (0, 0, 0));
    assert!(drawn(&g).is_empty());
    assert!(act(&mut g, 0, miss).is_err(), "used up");
}

#[test]
fn a_free_token_marks_an_own_wire() {
    let mut g = events(r#""free_token""#, "");
    guess_at(&mut g, 0, at(1, 0), "number:1").unwrap();
    assert_eq!(g.modules.free_tokens_of(0), 1);
    for (seat, target, key) in [
        (1, at(2, 0), "number:4"),
        (2, at(3, 1), "number:3"),
        (3, at(2, 0), "number:4"),
    ] {
        guess_at(&mut g, seat, target, key).unwrap();
    }
    let token = Action::FreeToken {
        own: own(&g, 0, "number:3"),
    };
    act(&mut g, 0, token).unwrap();
    assert_eq!(g.stands[0][1].state, SlotState::Marked);
    assert_eq!((g.active, g.modules.free_tokens_of(0)), (0, 0));
}

#[test]
fn crossed_wires_keep_the_deductions_sound() {
    let mut g = game(r#""rules": {"setup_marks": false, "helpers": false}"#);
    // Seat 0 cannot tell, but the others know how the row was sorted.
    g.cross(1, 0);
    assert_eq!(g.stands[1][0].wire, wire(&g, "number:4"));
    assert_eq!(g.modules.sorted_slot(1, 0), 1);
    let view = g.view(0);
    let k = Knowledge::new(&view);
    assert!(k.consistent);
    for (stand, row) in g.stands.iter().enumerate() {
        for (slot, s) in row.iter().enumerate() {
            if let SlotKnowledge::Unknown(i) = k.slot(stand, slot) {
                assert_ne!(k.domains[i] & (1 << s.wire), 0, "{stand}:{slot}");
            }
        }
    }
    let mut rng = engine::Rng::seed_from_u64(1);
    let world = WireCoop::determinize(&view, &mut rng);
    let mut sorted: Vec<_> = (0..2)
        .map(|rank| world.stands[1][world.modules.sorted_slot(1, rank)].wire)
        .collect();
    let in_order = sorted.clone();
    sorted.sort_unstable();
    assert_eq!(sorted, in_order);
}

#[test]
fn swapped_stands_are_remembered_by_their_former_owners() {
    let mut g = game(r#""rules": {"setup_marks": false, "helpers": false}"#);
    let before = g.stands.clone();
    g.exchange_stands(0, 1);
    assert_eq!(g.owners, [1, 0, 2, 3]);
    assert_eq!(g.stands, before);
    for (seat, given) in [(0, 0), (1, 1)] {
        let view = g.view(seat);
        assert!(view.stands[given].iter().all(|s| s.wire.is_some()));
        assert!(view.stands[1 - given].iter().all(|s| s.wire.is_some()));
    }
    assert!(g.view(2).stands[0].iter().all(|s| s.wire.is_none()));
}

#[test]
fn a_lost_life_can_lose_the_game() {
    let mut g = events("", r#""lose_life""#);
    g.failures = 4;
    guess_at(&mut g, 0, at(1, 1), "number:1").unwrap();
    assert_eq!(
        g.outcome,
        Some(Outcome::Lost {
            cause: LossCause::FailureLimit
        })
    );
}

// ---- simulator and soundness ----

fn module_configs() -> Vec<(String, Config)> {
    let base = Config::builtin_mission("example-basic").unwrap();
    let with = |name: &str, rules: &[&str], abilities: &[Ability]| {
        let mut config = base.clone();
        for rule in rules {
            assert!(config.mission.rules.enable(rule));
        }
        config.mission.rules.events.on_value_closed = abilities.to_vec();
        config.mission.rules.events.on_miss = abilities.to_vec();
        (name.to_string(), config)
    };
    let mut out = vec![
        with("value_die", &["value_die"], &[]),
        with("bet", &["bet"], &[]),
        with("fuse", &["fuse"], &[]),
        with("bomb_in_hand", &["bomb_in_hand"], &[]),
        with(
            "die and more",
            &["value_die", "bet", "bomb_in_hand"],
            &Ability::ALL,
        ),
        with(
            "all events",
            &["bet", "fuse", "bomb_in_hand"],
            &Ability::ALL,
        ),
    ];
    out.extend(
        Ability::ALL
            .iter()
            .map(|&a| with(a.id(), &[], std::slice::from_ref(&a))),
    );
    out
}

#[test]
fn every_rule_runs_in_the_simulator() {
    for (name, config) in module_configs() {
        for players in [2, 3, 5] {
            for agent in [AgentKind::Deduction, AgentKind::Random] {
                let summary = simulate(&config, players, 6, 7, agent)
                    .unwrap_or_else(|e| panic!("{name} {players} {}: {e}", agent.as_str()));
                assert_eq!(summary.games, 6);
                assert!(!summary.rules.is_empty());
                assert!(to_csv(&[summary])
                    .lines()
                    .next()
                    .unwrap()
                    .ends_with(",rules"));
            }
        }
    }
}

#[test]
fn the_true_wire_stays_possible_and_views_replay() {
    for (name, config) in module_configs() {
        for seed in 0..6 {
            let mut g = WireCoop::new_game(&config, 3, seed).unwrap();
            let mut bots: Vec<DeductionAgent> = (0..3)
                .map(|p| DeductionAgent::with_samples(seed * 7 + p, 16))
                .collect();
            for _ in 0..step_bound(&g, 3) {
                let Some(&p) = g.to_act().first() else { break };
                let legal = g.legal_actions(p);
                let view = g.view(p);
                let k = Knowledge::new(&view);
                assert!(k.consistent, "{name} seed {seed}: {:?}", g.log.last());
                for (stand, row) in g.stands.iter().enumerate() {
                    for (slot, s) in row.iter().enumerate() {
                        let possible = match k.slot(stand, slot) {
                            SlotKnowledge::Known(w) => w == s.wire,
                            SlotKnowledge::Unknown(i) => k.domains[i] & (1 << s.wire) != 0,
                        };
                        assert!(possible, "{name} seed {seed} {stand}:{slot}: {:?}", g.log);
                    }
                }
                let mut rng = engine::Rng::seed_from_u64(seed);
                assert_eq!(
                    WireCoop::determinize(&view, &mut rng).view(p),
                    view,
                    "{name}"
                );
                let action = bots[p].choose(&view, &legal);
                assert!(legal.contains(&action), "{name}: {action:?}");
                g.apply(&[(p, action)]).unwrap();
            }
            assert!(g.outcome.is_some(), "{name} seed {seed} did not end");
        }
    }
}

#[test]
fn every_legal_action_is_accepted() {
    for (name, config) in module_configs() {
        let mut g = WireCoop::new_game(&config, 4, 11).unwrap();
        let mut rng = engine::Rng::seed_from_u64(5);
        for _ in 0..80 {
            let Some(&p) = g.to_act().first() else { break };
            let legal = g.legal_actions(p);
            for &action in legal.iter().step_by(7).chain(legal.last()) {
                let mut copy = g.clone();
                copy.apply(&[(p, action)])
                    .unwrap_or_else(|e| panic!("{name}: {action:?}: {e}"));
            }
            g.apply(&[(p, *rng.choose(&legal).unwrap())]).unwrap();
        }
    }
}

#[test]
fn the_state_survives_serialization() {
    for (name, config) in module_configs() {
        let g = WireCoop::new_game(&config, 4, 3).unwrap();
        let json = serde_json::to_string(&g).unwrap();
        assert_eq!(
            serde_json::from_str::<WireCoop>(&json).unwrap(),
            g,
            "{name}"
        );
    }
}
