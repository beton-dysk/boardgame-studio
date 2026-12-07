//! Setup marks, the shared token pool and the helper cards.

mod common;

use common::{act, at, guess_at, mission, plain, wire};
use engine::{Agent, Game, Rng};
use wire_coop::knowledge::{Knowledge, SlotKnowledge};
use wire_coop::{
    Action, Config, DeductionAgent, Event, HelperSet, SlotState, WireCoop, WireError,
    TOKENS_PER_VALUE,
};

fn marks_without_helpers(wires: &str, extra: &str) -> Config {
    let mut cfg = mission(wires, extra);
    cfg.mission.rules.helpers = false;
    cfg
}

fn marked_count(g: &WireCoop) -> usize {
    g.stands
        .iter()
        .flatten()
        .filter(|s| s.state == SlotState::Marked)
        .count()
}

#[test]
fn marks_go_in_seat_order_one_per_player() {
    for players in 2..=5 {
        let mut g = WireCoop::new_game(&Config::default(), players, 3).unwrap();
        assert!(g.marking, "the setup marks come first");
        assert_eq!(g.active, 0, "the captain marks first");
        assert_eq!(g.turn, 0);
        for expected in 0..players {
            assert!(g.marking);
            assert_eq!(g.active, expected, "seat order");
            assert_eq!(g.to_act(), vec![expected]);
            let legal = g.legal_actions(expected);
            assert!(!legal.is_empty());
            for a in &legal {
                let Action::Mark { own } = a else {
                    panic!("only marks are legal during the setup: {a:?}")
                };
                assert_eq!(g.owners[own.stand], expected, "own wires only");
            }
            // Nobody else may act.
            assert!(g.legal_actions((expected + 1) % players).is_empty());
            act(&mut g, expected, legal[0]).unwrap();
        }
        assert!(!g.marking);
        assert_eq!(g.active, g.start);
        let actors: Vec<usize> = g
            .log
            .iter()
            .map(|e| match e {
                Event::Mark { actor, .. } => *actor,
                other => panic!("unexpected {other:?}"),
            })
            .collect();
        assert_eq!(
            actors,
            (0..players).collect::<Vec<_>>(),
            "one mark per player"
        );
        assert_eq!(marked_count(&g), players);
        // Two stands do not give a second mark (2 and 3 players).
        let seat0_marks = g
            .stands_of(0)
            .iter()
            .flat_map(|&s| g.stands[s].iter())
            .filter(|s| s.state == SlotState::Marked)
            .count();
        assert_eq!(seat0_marks, 1);
    }
}

#[test]
fn a_mark_shows_its_value_to_everybody() {
    let mut g = WireCoop::new_game(&Config::default(), 3, 8).unwrap();
    let mark = g.legal_actions(0)[0];
    let Action::Mark { own } = mark else { panic!() };
    act(&mut g, 0, mark).unwrap();
    let real = g.stands[own.stand][own.slot];
    assert_eq!(real.state, SlotState::Marked);
    for p in 0..3 {
        let v = g.view(p);
        assert_eq!(v.stands[own.stand][own.slot].wire, Some(real.wire));
        assert_eq!(v.stands[own.stand][own.slot].state, SlotState::Marked);
    }
    assert_eq!(g.tokens_left[real.wire], TOKENS_PER_VALUE - 1);
    assert!(matches!(
        g.log[0],
        Event::Mark { actor: 0, wire: w, .. } if w == real.wire
    ));
}

#[test]
fn marks_need_a_value_and_a_free_token() {
    // Seat 0 holds only a neutral wire (no value): it cannot mark.
    let cfg = marks_without_helpers(r#"{"number:1": 1, "number:2": 1, "neutral:1.25": 1}"#, "");
    let mut g = WireCoop::new_with_deal(
        &cfg,
        2,
        &[
            vec!["neutral:1.25"],
            vec!["number:1", "number:2"],
            vec![],
            vec![],
        ],
    )
    .unwrap();
    assert!(g.marking);
    assert_eq!(g.active, 1, "seat 0 has nothing to mark and is skipped");
    assert!(g
        .legal_actions(1)
        .iter()
        .all(|a| matches!(a, Action::Mark { own } if own.stand == 1)));
    // Not an own wire, not during the marks: illegal.
    assert!(matches!(
        act(&mut g, 1, Action::Mark { own: at(0, 0) }),
        Err(WireError::Illegal(_))
    ));
    assert!(matches!(
        act(
            &mut g,
            1,
            Action::Guess {
                target: at(0, 0),
                own: at(1, 0)
            }
        ),
        Err(WireError::Illegal(_))
    ));
    act(&mut g, 1, Action::Mark { own: at(1, 1) }).unwrap();
    assert!(!g.marking);
    assert_eq!(g.active, 0, "the game goes on with the first turn");
    // The neutral wire never took a token.
    assert_eq!(g.stands[0][0].state, SlotState::Hidden);
}

#[test]
fn a_value_marked_twice_cannot_be_marked_again() {
    // Three seats each hold a 1: the pool has 2 tokens per value.
    let cfg = marks_without_helpers(r#"{"number:1": 3}"#, "");
    let mut g = WireCoop::new_with_deal(
        &cfg,
        3,
        &[vec!["number:1"], vec!["number:1"], vec!["number:1"], vec![]],
    )
    .unwrap();
    let one = wire(&g, "number:1");
    assert_eq!(g.tokens_left[one], 2);
    act(&mut g, 0, Action::Mark { own: at(0, 0) }).unwrap();
    assert_eq!(g.active, 1);
    act(&mut g, 1, Action::Mark { own: at(1, 0) }).unwrap();
    assert_eq!(g.tokens_left[one], 0);
    // Seat 2 has no value it may mark: skipped, the first turn starts.
    assert!(!g.marking);
    assert_eq!(g.stands[2][0].state, SlotState::Hidden);
    assert_eq!(g.log.len(), 2);
}

#[test]
fn marks_can_be_switched_off() {
    let cfg = plain(Config::default(), true);
    let g = WireCoop::new_game(&cfg, 4, 1).unwrap();
    assert!(!g.marking);
    assert!(g.log.is_empty());
    assert_eq!(marked_count(&g), 0);
    assert!(g
        .legal_actions(g.active)
        .iter()
        .all(|a| !matches!(a, Action::Mark { .. })));
    let mission = Config::builtin_mission("example-basic").unwrap().mission;
    assert!(mission.rules.setup_marks, "on by default");
}

#[test]
fn the_pool_is_two_tokens_per_value_for_the_whole_game() {
    // Face-up wires, setup marks and later tokens all draw from it.
    let cfg = Config::builtin_mission("example-ordered").unwrap();
    for players in 2..=5 {
        for seed in 0..10 {
            let mut g = WireCoop::new_game(&cfg, players, seed).unwrap();
            while g.marking {
                let a = g.legal_actions(g.active)[0];
                let p = g.active;
                act(&mut g, p, a).unwrap();
            }
            for (w, t) in g.wires.iter().enumerate() {
                let marked = g
                    .stands
                    .iter()
                    .flatten()
                    .filter(|s| s.wire == w && s.state == SlotState::Marked)
                    .count() as u32;
                assert_eq!(
                    marked + g.tokens_left[w],
                    TOKENS_PER_VALUE,
                    "{} with {players} players, seed {seed}",
                    t.key
                );
            }
        }
    }
}

/// Two players; seat 0 holds stands 0 and 2, seat 1 stands 1 and 3. The 1s
/// sit on stands 0, 1 and 3, so two marks of 1 empty their pool.
fn pool_game() -> WireCoop {
    let cfg = marks_without_helpers(r#"{"number:1": 3, "number:2": 3}"#, r#""failure_limit": 9"#);
    let mut g = WireCoop::new_with_deal(
        &cfg,
        2,
        &[
            vec!["number:1", "number:2"],
            vec!["number:1", "number:2"],
            vec!["number:2"],
            vec!["number:1"],
        ],
    )
    .unwrap();
    act(&mut g, 0, Action::Mark { own: at(0, 0) }).unwrap(); // a 1
    act(&mut g, 1, Action::Mark { own: at(1, 0) }).unwrap(); // a 1
    assert!(!g.marking);
    g
}

#[test]
fn marks_and_failed_guesses_share_one_pool() {
    let mut g = pool_game();
    let (one, two) = (wire(&g, "number:1"), wire(&g, "number:2"));
    assert_eq!(g.tokens_left[one], 0, "both tokens of 1 are placed");
    assert_eq!(g.tokens_left[two], 2);
    assert_eq!(g.active, 0);
    let miss = |target, own| Action::Guess { target, own };

    // Failed guesses at 2s take the tokens of 2 from the same pool.
    act(&mut g, 0, miss(at(1, 1), at(0, 0))).unwrap();
    assert_eq!(g.stands[1][1].state, SlotState::Marked);
    assert_eq!(g.tokens_left[two], 1);
    act(&mut g, 1, miss(at(0, 1), at(1, 0))).unwrap();
    assert_eq!(g.stands[0][1].state, SlotState::Marked);
    assert_eq!(g.tokens_left[two], 0);

    // Both pools are empty now: a failed guess at a hidden 1 or a hidden 2
    // places nothing.
    act(&mut g, 0, miss(at(3, 0), at(2, 0))).unwrap();
    assert_eq!(g.stands[3][0].state, SlotState::Hidden);
    act(&mut g, 1, miss(at(2, 0), at(1, 0))).unwrap();
    assert_eq!(g.stands[2][0].state, SlotState::Hidden);
    assert_eq!(g.failures, 4);
    let no_token: Vec<bool> = g
        .log
        .iter()
        .filter_map(|e| match e {
            Event::Guess { no_token, .. } => Some(*no_token),
            _ => None,
        })
        .collect();
    assert_eq!(no_token, vec![false, false, true, true]);
}

#[test]
fn no_token_is_placed_when_the_pool_of_the_value_is_empty() {
    let mut g = pool_game();
    let (one, two) = (wire(&g, "number:1"), wire(&g, "number:2"));
    let before = g.tokens_left.clone();
    // Seat 0 names its 2 (stand 2) at the hidden 1 on stand 3: a miss, but
    // the pool of 1 is empty, so the wire stays face down.
    let named = Action::Guess {
        target: at(3, 0),
        own: at(2, 0),
    };
    act(&mut g, 0, named).unwrap();
    assert_eq!(g.failures, 1);
    assert_eq!(g.stands[3][0].state, SlotState::Hidden, "no token placed");
    assert_eq!(g.tokens_left[one], 0);
    assert!(matches!(
        g.log.last().unwrap(),
        Event::Guess {
            hit: false,
            no_token: true,
            wire: Some(w),
            ..
        } if *w == two
    ));
    assert_eq!(g.tokens_left, before, "the pool is untouched");
    // The view shows no value for it.
    assert_eq!(g.view(0).stands[3][0].wire, None);
    // A failed guess at a 2 does get a token (seat 1 names its marked 1).
    let a = Action::Guess {
        target: at(0, 1),
        own: at(1, 0),
    };
    act(&mut g, 1, a).unwrap();
    assert_eq!(g.stands[0][1].state, SlotState::Marked);
    assert_eq!(g.tokens_left[two], before[two] - 1);
}

#[test]
fn a_missing_token_narrows_the_candidates() {
    let mut g = pool_game();
    let (one, two) = (wire(&g, "number:1"), wire(&g, "number:2"));
    act(
        &mut g,
        0,
        Action::Guess {
            target: at(3, 0),
            own: at(2, 0),
        },
    )
    .unwrap();
    assert_eq!(g.stands[3][0].state, SlotState::Hidden);
    // Seat 0 saw no token: the wire must be of a value with an empty pool,
    // that is a 1. (The pool of 2 is full, and the guess named a 2.)
    let view = g.view(0);
    let k = Knowledge::new(&view);
    assert!(k.consistent);
    // Only the 1 fits (the named 2 is excluded, the pool of 2 is not empty):
    // the slot is pinned to a 1 although it is still face down.
    assert!(matches!(k.slot(3, 0), SlotKnowledge::Known(w) if w == one));
    // Determinization honours it.
    let mut rng = Rng::seed_from_u64(5);
    for _ in 0..20 {
        let d = WireCoop::determinize(&view, &mut rng);
        assert_eq!(d.stands[3][0].wire, one);
        assert_ne!(d.stands[3][0].wire, two);
    }
    // And so does the view of the other seat, who knows the stand: nothing
    // to infer there, the wire is just known.
    assert_eq!(g.view(1).stands[3][0].wire, Some(one));
}

#[test]
fn a_missing_token_leaves_exactly_the_values_with_an_empty_pool() {
    // Four seats: the marks empty the pools of 1 and 2 (two tokens each).
    let cfg = marks_without_helpers(
        r#"{"number:1": 3, "number:2": 3, "number:3": 3}"#,
        r#""failure_limit": 9"#,
    );
    let mut g = WireCoop::new_with_deal(
        &cfg,
        4,
        &[
            vec!["number:1", "number:3"],
            vec!["number:1", "number:3"],
            vec!["number:2", "number:2"],
            vec!["number:1", "number:2", "number:3"],
        ],
    )
    .unwrap();
    let (one, two, three) = (
        wire(&g, "number:1"),
        wire(&g, "number:2"),
        wire(&g, "number:3"),
    );
    act(&mut g, 0, Action::Mark { own: at(0, 0) }).unwrap(); // 1
    act(&mut g, 1, Action::Mark { own: at(1, 0) }).unwrap(); // 1
    act(&mut g, 2, Action::Mark { own: at(2, 0) }).unwrap(); // 2
    act(&mut g, 3, Action::Mark { own: at(3, 1) }).unwrap(); // 2
    assert_eq!(
        (g.tokens_left[one], g.tokens_left[two], g.tokens_left[three]),
        (0, 0, 2)
    );
    // Seat 0 names its 3 at the hidden 1 on stand 3: a miss without a token.
    act(
        &mut g,
        0,
        Action::Guess {
            target: at(3, 0),
            own: at(0, 1),
        },
    )
    .unwrap();
    assert!(matches!(
        g.log.last().unwrap(),
        Event::Guess { no_token: true, .. }
    ));
    let view = g.view(0);
    let k = Knowledge::new(&view);
    let SlotKnowledge::Unknown(i) = k.slot(3, 0) else {
        panic!("the wire is still unknown")
    };
    // Not a 3 (named, and the pool of 3 has tokens): a 1 or a 2.
    assert_eq!(k.domains[i], (1u128 << one) | (1u128 << two));
    // A miss at a wire of a value with tokens left does leave one.
    let mut rng = Rng::seed_from_u64(2);
    for _ in 0..20 {
        let d = WireCoop::determinize(&view, &mut rng);
        assert_ne!(d.stands[3][0].wire, three);
    }
}

#[test]
fn announcements_draw_from_the_pool_too() {
    let cfg = marks_without_helpers(
        r#"{"number:1": 3, "number:2": 3}"#,
        r#""rules": {"communication": true}"#,
    );
    let mut g = WireCoop::new_with_deal(
        &cfg,
        2,
        &[
            vec!["number:1", "number:2"],
            vec!["number:1", "number:2"],
            vec!["number:2"],
            vec!["number:1"],
        ],
    )
    .unwrap();
    let one = wire(&g, "number:1");
    act(&mut g, 0, Action::Mark { own: at(0, 0) }).unwrap();
    act(&mut g, 1, Action::Mark { own: at(1, 0) }).unwrap();
    assert_eq!(g.tokens_left[one], 0);
    // Seat 0 announces nothing of value 1 any more; seat 1's last 1 is on
    // stand 3. Seat 0 announces its 2 on stand 2: the pool of 2 is full.
    act(&mut g, 0, Action::Announce { own: at(2, 0) }).unwrap();
    assert_eq!(g.stands[2][0].state, SlotState::Marked);
    // Seat 0 has no more 1s; seat 1 announces its 1 on stand 3 after
    // seat 0 ends the turn.
    guess_at(&mut g, 0, at(1, 1), "number:2").unwrap();
    act(&mut g, 1, Action::Announce { own: at(3, 0) }).unwrap();
    assert_eq!(
        g.stands[3][0].state,
        SlotState::Hidden,
        "the pool of 1 is empty: said aloud, but no token"
    );
    // Everybody knows the value from the announcement anyway.
    let view = g.view(0);
    let k = Knowledge::new(&view);
    assert!(matches!(k.slot(3, 0), SlotKnowledge::Known(w) if w == one));
}

#[test]
fn the_bot_marks_a_value_its_teammates_can_pair() {
    let cfg = Config::default();
    for players in 2..=5 {
        for seed in 0..6 {
            let g = WireCoop::new_game(&cfg, players, seed).unwrap();
            let p = g.active;
            let view = g.view(p);
            let legal = g.legal_actions(p);
            let mut bot = DeductionAgent::new(seed);
            let Action::Mark { own } = bot.choose(&view, &legal) else {
                panic!("the bot marks first")
            };
            let unseen = |w: usize| {
                let held = g
                    .stands_of(p)
                    .iter()
                    .flat_map(|&s| g.stands[s].iter())
                    .filter(|s| s.wire == w)
                    .count() as u32;
                g.wires[w].copies - held
            };
            let chosen = unseen(g.stands[own.stand][own.slot].wire);
            let best = legal
                .iter()
                .map(|a| match a {
                    Action::Mark { own } => unseen(g.stands[own.stand][own.slot].wire),
                    _ => 0,
                })
                .max()
                .unwrap();
            assert_eq!(chosen, best, "{players} players, seed {seed}");
        }
    }
}

// ---------------------------------------------------------------- helpers

fn helper_cfg() -> Config {
    plain(
        mission(
            r#"{"number:1": 2, "number:2": 2, "number:3": 2}"#,
            r#""failure_limit": 9"#,
        ),
        true,
    )
}

/// Seat 0 holds stands 0 and 2: 1 2 | 3. Seat 1 holds stands 1 and 3:
/// 3 2 | 1. Both seats hold every value once.
fn helper_game() -> WireCoop {
    WireCoop::new_with_deal(
        &helper_cfg(),
        2,
        &[
            vec!["number:1", "number:2"],
            vec!["number:2", "number:3"],
            vec!["number:3"],
            vec!["number:1"],
        ],
    )
    .unwrap()
}

#[test]
fn every_player_gets_one_helper_card() {
    for players in 2..=5 {
        let g = WireCoop::new_game(&Config::default(), players, 2).unwrap();
        assert_eq!(g.helper_of.len(), players);
        assert_eq!(g.helper_used, vec![false; players]);
        assert!(g.helper_of.iter().all(|&c| c < g.helpers.len()));
        let mut cards = g.helper_of.clone();
        cards.sort_unstable();
        cards.dedup();
        assert_eq!(
            cards.len(),
            players,
            "different cards while there are enough"
        );
        for p in 0..players {
            assert!(g.helper_ready(p).is_some());
        }
        // Everybody sees every helper (public information).
        assert_eq!(g.view(1).helper_of, g.helper_of);
    }
    let cfg = plain(Config::default(), false);
    let g = WireCoop::new_game(&cfg, 3, 2).unwrap();
    assert!(g.helper_of.is_empty() && g.helpers.is_empty());
    assert!(!g.rules.helpers);
    assert!(g.helper_ready(0).is_none());
}

#[test]
fn built_in_helpers_are_polish_double_detectors() {
    let set = HelperSet::builtin();
    assert!(
        set.helpers.len() >= 5,
        "one card per seat of the biggest table"
    );
    for h in &set.helpers {
        assert_eq!(
            serde_json::to_value(h.effect).unwrap(),
            serde_json::json!({"type": "double_detector"})
        );
        assert!(h.name.len() > 3 && h.description.len() > 40);
        // User-facing texts are Polish: they use Polish letters.
        assert!(
            h.description.chars().any(|c| "ąćęłńóśźż".contains(c)),
            "{}",
            h.id
        );
    }
    assert!(set.get("helper-sapper").is_some());
}

#[test]
fn the_double_detector_cuts_the_matching_target_and_the_chosen_own_wire() {
    // Seat 0 names its 2 (stand 0, slot 1) at stand 1: slot 0 is a 2, slot 1 a 3.
    let mut g = helper_game();
    act(
        &mut g,
        0,
        Action::DoubleDetector {
            a: at(1, 1),
            b: at(1, 0),
            own: at(0, 1),
        },
    )
    .unwrap();
    assert_eq!(g.failures, 0);
    assert_eq!(g.stands[1][0].state, SlotState::Cut, "the 2 matches");
    assert_eq!(g.stands[1][1].state, SlotState::Hidden);
    assert_eq!(g.stands[0][1].state, SlotState::Cut, "the named own wire");
    assert_eq!(g.stands[0][0].state, SlotState::Hidden);
    assert_eq!(g.helper_used, vec![true, false]);
    assert_eq!(g.active, 1, "a main action: the turn passes");
    assert_eq!(g.turn, 1);
    let two = wire(&g, "number:2");
    assert!(matches!(
        g.log[0],
        Event::DoubleDetector {
            actor: 0,
            hit: true,
            wire: Some(w),
            cut: Some(c),
            no_token: false,
            ..
        } if w == two && c == at(1, 0)
    ));
}

#[test]
fn when_both_targets_match_the_lower_index_is_cut() {
    let cfg = plain(
        mission(r#"{"number:1": 1, "number:2": 3}"#, r#""failure_limit": 9"#),
        true,
    );
    let mut g = WireCoop::new_with_deal(
        &cfg,
        2,
        &[
            vec!["number:1"],
            vec!["number:2", "number:2"],
            vec!["number:2"],
            vec![],
        ],
    )
    .unwrap();
    // Pointing the higher index first does not change which one is cut.
    act(
        &mut g,
        0,
        Action::DoubleDetector {
            a: at(1, 1),
            b: at(1, 0),
            own: at(2, 0),
        },
    )
    .unwrap();
    assert_eq!(g.stands[1][0].state, SlotState::Cut);
    assert_eq!(g.stands[1][1].state, SlotState::Hidden);
    assert_eq!(g.stands[2][0].state, SlotState::Cut);
}

#[test]
fn a_missed_detector_costs_what_a_failed_guess_costs_on_the_first_target() {
    let mut g = helper_game();
    let (one, two, three) = (
        wire(&g, "number:1"),
        wire(&g, "number:2"),
        wire(&g, "number:3"),
    );
    // Seat 0 names a 1; the targets on stand 1 are a 2 and a 3.
    act(
        &mut g,
        0,
        Action::DoubleDetector {
            a: at(1, 1),
            b: at(1, 0),
            own: at(0, 0),
        },
    )
    .unwrap();
    assert_eq!(g.failures, 1);
    assert_eq!(
        g.stands[1][1].state,
        SlotState::Marked,
        "the first pointed wire"
    );
    assert_eq!(g.stands[1][1].wire, three);
    assert_eq!(
        g.stands[1][0].state,
        SlotState::Hidden,
        "the second is untouched"
    );
    assert_eq!(
        g.stands[0][0].state,
        SlotState::Hidden,
        "the own wire stays"
    );
    assert_eq!(g.tokens_left[three], TOKENS_PER_VALUE - 1);
    assert!(g.helper_used[0], "a miss uses the card too");
    assert!(matches!(
        g.log[0],
        Event::DoubleDetector {
            hit: false,
            wire: Some(w),
            cut: None,
            ..
        } if w == one
    ));
    // The detector's own wire is hidden from other seats on a miss.
    assert!(matches!(
        g.view(1).log[0],
        Event::DoubleDetector {
            own: None,
            wire: Some(_),
            ..
        }
    ));
    assert!(matches!(
        g.view(0).log[0],
        Event::DoubleDetector { own: Some(_), .. }
    ));
    // The public facts: the second target is not a 1 either.
    let k_view = g.view(1);
    let k = Knowledge::new(&k_view);
    // Seat 1 owns stand 1, so ask about seat 0's view instead.
    let v0 = g.view(0);
    let k0 = Knowledge::new(&v0);
    assert!(k0.consistent && k.consistent);
    let SlotKnowledge::Unknown(i) = k0.slot(1, 0) else {
        panic!("unknown")
    };
    assert_eq!(k0.domains[i] & (1u128 << one), 0, "not a 1");
    assert_ne!(k0.domains[i] & (1u128 << two), 0);
}

#[test]
fn a_helper_can_be_used_once() {
    let mut g = helper_game();
    act(
        &mut g,
        0,
        Action::DoubleDetector {
            a: at(1, 1),
            b: at(1, 0),
            own: at(0, 0),
        },
    )
    .unwrap();
    // Seat 1 has its own card; it plays a plain guess to pass the turn back.
    assert!(g.helper_ready(1).is_some());
    assert!(g.helper_ready(0).is_none());
    guess_at(&mut g, 1, at(2, 0), "number:3").unwrap();
    assert_eq!(g.active, 0);
    let again = Action::DoubleDetector {
        a: at(1, 0),
        b: at(1, 1),
        own: at(0, 1),
    };
    assert!(matches!(act(&mut g, 0, again), Err(WireError::Illegal(_))));
    assert!(g
        .legal_actions(0)
        .iter()
        .all(|a| !matches!(a, Action::DoubleDetector { .. })));
    // Seat 1 still has its use.
    assert!(g.helper_ready(1).is_some());
    assert_eq!(g.helper_used, vec![true, false]);
}

#[test]
fn the_double_detector_checks_its_targets() {
    let g0 = helper_game();
    let check = |action: Action| {
        let mut g = g0.clone();
        act(&mut g, 0, action)
    };
    let ok = Action::DoubleDetector {
        a: at(1, 0),
        b: at(1, 1),
        own: at(0, 0),
    };
    assert!(check(ok).is_ok());
    for bad in [
        // Two wires on different stands.
        Action::DoubleDetector {
            a: at(1, 0),
            b: at(3, 0),
            own: at(0, 0),
        },
        // The same wire twice.
        Action::DoubleDetector {
            a: at(1, 0),
            b: at(1, 0),
            own: at(0, 0),
        },
        // Pointing at the actor's own stand.
        Action::DoubleDetector {
            a: at(0, 0),
            b: at(0, 1),
            own: at(2, 0),
        },
        // The named wire belongs to the other seat.
        Action::DoubleDetector {
            a: at(1, 0),
            b: at(1, 1),
            own: at(3, 0),
        },
        // A place that does not exist.
        Action::DoubleDetector {
            a: at(1, 0),
            b: at(1, 7),
            own: at(0, 0),
        },
    ] {
        assert!(matches!(check(bad), Err(WireError::Illegal(_))), "{bad:?}");
    }
    // A cut wire cannot be pointed at.
    let mut g = g0.clone();
    let cut = Action::Guess {
        target: at(3, 0),
        own: at(0, 0),
    };
    act(&mut g, 0, cut).unwrap(); // seat 0 names a 1 at the 1 on stand 3: cut
    guess_at(&mut g, 1, at(2, 0), "number:3").unwrap();
    let at_cut = Action::DoubleDetector {
        a: at(1, 0),
        b: at(1, 1),
        own: at(0, 1),
    };
    // Stand 1, slot 1 was cut by seat 1's guess.
    assert_eq!(g.stands[1][1].state, SlotState::Cut);
    assert!(matches!(act(&mut g, 0, at_cut), Err(WireError::Illegal(_))));
}

#[test]
fn helpers_can_be_switched_off_by_the_mission() {
    let cfg = plain(helper_cfg(), false);
    let mut g = WireCoop::new_with_deal(
        &cfg,
        2,
        &[
            vec!["number:1", "number:2"],
            vec!["number:2", "number:3"],
            vec!["number:3"],
            vec!["number:1"],
        ],
    )
    .unwrap();
    assert!(g
        .legal_actions(0)
        .iter()
        .all(|a| !matches!(a, Action::DoubleDetector { .. })));
    let a = Action::DoubleDetector {
        a: at(1, 0),
        b: at(1, 1),
        own: at(0, 0),
    };
    assert!(matches!(act(&mut g, 0, a), Err(WireError::Illegal(_))));
}

#[test]
fn views_never_leak_hidden_wires_in_games_with_helpers_and_marks() {
    let mut cfg = Config::builtin_mission("example-blind-tokens").unwrap();
    cfg.equipment = wire_coop::EquipmentSet::builtin().equipment;
    for seed in 0..12 {
        let players = 3 + (seed % 3) as usize;
        let mut g = WireCoop::new_game(&cfg, players, seed).unwrap();
        let mut bots: Vec<DeductionAgent> = (0..players)
            .map(|p| DeductionAgent::new(seed + p as u64))
            .collect();
        for _ in 0..400 {
            let Some(&p) = g.to_act().first() else { break };
            for q in 0..players {
                let v = g.view(q);
                for (s, stand) in v.stands.iter().enumerate() {
                    for (i, sv) in stand.iter().enumerate() {
                        let real = g.stands[s][i];
                        let allowed = g.owners[s] == q
                            || real.state != SlotState::Hidden
                            || g.peeked(q, at(s, i));
                        assert_eq!(sv.wire.is_some(), allowed, "seat {q}, stand {s}/{i}");
                        if let Some(w) = sv.wire {
                            assert_eq!(w, real.wire);
                        }
                    }
                }
            }
            let legal = g.legal_actions(p);
            let a = bots[p].choose(&g.view(p), &legal);
            g.apply(&[(p, a)]).unwrap();
        }
    }
}
