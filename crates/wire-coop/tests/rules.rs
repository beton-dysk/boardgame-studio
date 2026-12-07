//! Rules of Wire Co-op on stacked deals: stands, own-wire guesses, cuts,
//! hazards, limits, views and setup.

mod common;

use common::{act, at, bare, guess, guess_at, own, plain, wire};
use engine::{play, Game, RandomAgent};
use wire_coop::{
    stand_count, stand_owners, Action, Config, Event, LossCause, MissionSet, Outcome, SlotState,
    WireCoop, WireError,
};

/// Four numbers, two copies each (no setup marks, no helpers).
fn small() -> Config {
    bare(
        r#"{"number:1": 2, "number:2": 2, "number:3": 2, "number:4": 2}"#,
        "",
    )
}

/// Two players, stands 0 and 2 for seat 0 and stands 1 and 3 for seat 1:
/// each seat holds one wire of every number.
fn deal_small() -> WireCoop {
    WireCoop::new_with_deal(
        &small(),
        2,
        &[
            vec!["number:1", "number:2"],
            vec!["number:3", "number:4"],
            vec!["number:3", "number:4"],
            vec!["number:1", "number:2"],
        ],
    )
    .unwrap()
}

#[test]
fn stands_are_dealt_round_the_table() {
    assert_eq!(stand_owners(2), vec![0, 1, 0, 1]);
    assert_eq!(stand_owners(3), vec![0, 1, 2, 0]);
    assert_eq!(stand_owners(4), vec![0, 1, 2, 3]);
    assert_eq!(stand_owners(5), vec![0, 1, 2, 3, 4]);
    for players in 2..=5 {
        assert_eq!(stand_count(players), stand_owners(players).len());
        let g = WireCoop::new_game(&Config::default(), players, 7).unwrap();
        assert_eq!(g.owners, stand_owners(players));
        assert_eq!(g.stands.len(), if players == 5 { 5 } else { 4 });
        assert_eq!(g.num_players(), players);
        let total: usize = g.stands.iter().map(Vec::len).sum();
        assert_eq!(total, 48);
        // The deck is dealt round the stands: sizes differ by at most one.
        let (min, max) = g.stands.iter().fold((usize::MAX, 0), |(lo, hi), s| {
            (lo.min(s.len()), hi.max(s.len()))
        });
        assert!(max - min <= 1, "{players} players: {min}..{max}");
    }
}

#[test]
fn seats_hold_the_stands_dealt_to_them() {
    let two = WireCoop::new_game(&Config::default(), 2, 3).unwrap();
    assert_eq!(two.stands_of(0), vec![0, 2]);
    assert_eq!(two.stands_of(1), vec![1, 3]);
    let three = WireCoop::new_game(&Config::default(), 3, 3).unwrap();
    assert_eq!(three.stands_of(0), vec![0, 3], "the captain holds two");
    assert_eq!(three.stands_of(1), vec![1]);
    assert_eq!(three.stands_of(2), vec![2]);
    let four = WireCoop::new_game(&Config::default(), 4, 3).unwrap();
    assert!((0..4).all(|p| four.stands_of(p) == vec![p]));
    let five = WireCoop::new_game(&Config::default(), 5, 3).unwrap();
    assert!((0..5).all(|p| five.stands_of(p) == vec![p]));
    assert_eq!(five.stands.len(), 5);
}

#[test]
fn every_stand_is_sorted_on_its_own() {
    for players in 2..=5 {
        for seed in 0..5 {
            let g = WireCoop::new_game(&Config::default(), players, seed).unwrap();
            for (s, stand) in g.stands.iter().enumerate() {
                assert!(
                    stand.windows(2).all(|w| w[0].wire <= w[1].wire),
                    "stand {s} is sorted"
                );
            }
            // A seat with two stands has two sorted rows, not one merged row.
            if players < 4 {
                let held: Vec<usize> = g
                    .stands_of(0)
                    .iter()
                    .flat_map(|&s| g.stands[s].iter().map(|x| x.wire))
                    .collect();
                assert!(
                    held.windows(2).any(|w| w[0] > w[1]),
                    "two independent rows: the concatenation is not sorted"
                );
            }
        }
    }
}

#[test]
fn a_hit_cuts_exactly_the_chosen_own_wire() {
    let cfg = bare(r#"{"number:1": 3, "number:2": 1}"#, r#""failure_limit": 5"#);
    // Seat 0 holds three copies of 1 on two stands; seat 1 holds a 1 and a 2.
    let mut g = WireCoop::new_with_deal(
        &cfg,
        2,
        &[
            vec!["number:1", "number:1"],
            vec!["number:1", "number:2"],
            vec![],
            vec![],
        ],
    )
    .unwrap();
    // Seat 0 names its second copy (stand 0, slot 1), not the first.
    act(
        &mut g,
        0,
        Action::Guess {
            target: at(1, 0),
            own: at(0, 1),
        },
    )
    .unwrap();
    assert_eq!(g.failures, 0);
    assert_eq!(g.stands[1][0].state, SlotState::Cut);
    assert_eq!(g.stands[0][1].state, SlotState::Cut, "the named wire");
    assert_eq!(
        g.stands[0][0].state,
        SlotState::Hidden,
        "the other copy stays"
    );
    assert_eq!(g.active, 1, "the turn passes on");
    assert_eq!(g.turn, 1);
    let one = wire(&g, "number:1");
    assert_eq!(
        g.log,
        vec![Event::Guess {
            actor: 0,
            target: at(1, 0),
            own: Some(at(0, 1)),
            wire: Some(one),
            hit: true,
            no_token: false
        }]
    );
}

#[test]
fn a_wrong_guess_costs_a_failure_and_marks_the_target_only() {
    let mut g = deal_small();
    let (one, three) = (wire(&g, "number:1"), wire(&g, "number:3"));
    // Seat 0 names its 1 (stand 0, slot 0) at the 3 on stand 1.
    guess_at(&mut g, 0, at(1, 0), "number:1").unwrap();
    assert_eq!(g.failures, 1);
    assert_eq!(g.stands[1][0].state, SlotState::Marked);
    assert_eq!(g.stands[1][0].wire, three, "the token shows the true wire");
    assert_eq!(
        g.stands[0][0].state,
        SlotState::Hidden,
        "the actor loses nothing"
    );
    assert_eq!(g.outcome, None);
    assert_eq!(g.active, 1);

    // Everybody sees the token and the named type, but only the actor sees
    // which own wire it was.
    let v = g.view(1);
    assert_eq!(v.stands[1][0].wire, Some(three));
    assert_eq!(v.stands[1][0].state, SlotState::Marked);
    assert_eq!(v.stands[0][1].wire, None, "other hidden wires stay hidden");
    assert_eq!(v.failures, 1);
    assert!(matches!(
        v.log[0],
        Event::Guess {
            own,
            wire: Some(w),
            hit: false,
            no_token: false,
            ..
        } if w == one && own.is_none()
    ));
    assert!(matches!(
        g.view(0).log[0],
        Event::Guess { own, .. } if own == Some(at(0, 0))
    ));
    assert!(matches!(
        g.log[0],
        Event::Guess { own, .. } if own == Some(at(0, 0))
    ));

    // A marked wire can be targeted again and is then a sure hit.
    guess_at(&mut g, 1, at(0, 0), "number:1").unwrap();
    assert_eq!(g.failures, 1);
    assert_eq!(g.stands[0][0].state, SlotState::Cut);
}

#[test]
fn solo_cut_needs_all_remaining_copies_and_spans_stands() {
    let cfg = bare(r#"{"number:1": 2, "number:2": 2}"#, "");
    // Seat 0 holds both 1s on different stands.
    let mut g = WireCoop::new_with_deal(
        &cfg,
        2,
        &[
            vec!["number:1", "number:2"],
            vec!["number:2"],
            vec!["number:1"],
            vec![],
        ],
    )
    .unwrap();
    let one = wire(&g, "number:1");
    let two = wire(&g, "number:2");
    assert!(act(&mut g, 0, Action::SoloCut { wire: two }).is_err());
    act(&mut g, 0, Action::SoloCut { wire: one }).unwrap();
    assert_eq!(g.stands[0][0].state, SlotState::Cut);
    assert_eq!(g.stands[2][0].state, SlotState::Cut);
    assert_eq!(g.stands[0][1].state, SlotState::Hidden);
    assert_eq!(g.active, 1);
    assert!(matches!(g.log[0], Event::SoloCut { count: 2, .. }));
}

#[test]
fn solo_cut_is_refused_when_another_seat_holds_a_copy() {
    let mut g = deal_small();
    let one = wire(&g, "number:1");
    assert!(act(&mut g, 0, Action::SoloCut { wire: one }).is_err());
}

#[test]
fn solo_cut_can_be_switched_off() {
    let cfg = bare(
        r#"{"number:1": 1, "number:2": 1}"#,
        r#""toggles": {"solo_cut": false}"#,
    );
    let mut g = WireCoop::new_with_deal(
        &cfg,
        2,
        &[vec!["number:1"], vec!["number:2"], vec![], vec![]],
    )
    .unwrap();
    let one = wire(&g, "number:1");
    assert!(act(&mut g, 0, Action::SoloCut { wire: one }).is_err());
    assert!(g
        .legal_actions(0)
        .iter()
        .all(|a| !matches!(a, Action::SoloCut { .. })));
}

#[test]
fn revealing_a_hazard_loses_at_once() {
    let cfg = bare(r#"{"number:1": 1, "number:2": 1, "hazard:1.5": 1}"#, "");
    let mut g = WireCoop::new_with_deal(
        &cfg,
        2,
        &[
            vec!["number:1", "number:2"],
            vec!["hazard:1.5"],
            vec![],
            vec![],
        ],
    )
    .unwrap();
    // The hazard cannot be named, so seat 0 never names it itself.
    assert!(g
        .legal_actions(0)
        .iter()
        .all(|a| !matches!(a, Action::Guess { own, .. } if g.stands[own.stand][own.slot].wire == wire(&g, "hazard:1.5"))));
    guess_at(&mut g, 0, at(1, 0), "number:1").unwrap();
    assert_eq!(
        g.outcome,
        Some(Outcome::Lost {
            cause: LossCause::Hazard
        })
    );
    assert_eq!(g.failures, 1);
    assert!(g.to_act().is_empty());
    assert_eq!(
        act(&mut g, 1, Action::SoloCut { wire: 0 }),
        Err(WireError::GameOver)
    );
}

#[test]
fn the_hazard_does_not_have_to_be_cut_to_win() {
    let cfg = bare(r#"{"number:1": 1, "hazard:1.5": 1}"#, "");
    let mut g = WireCoop::new_with_deal(
        &cfg,
        2,
        &[vec!["hazard:1.5"], vec!["number:1"], vec![], vec![]],
    )
    .unwrap();
    let one = wire(&g, "number:1");
    assert_eq!(g.outcome, None);
    // Seat 1 holds the lone 1: a solo cut wins.
    assert_eq!(g.active, 1, "seat 0 holds only the hazard and is skipped");
    act(&mut g, 1, Action::SoloCut { wire: one }).unwrap();
    assert_eq!(g.outcome, Some(Outcome::Won));
}

#[test]
fn failure_limit_loses_and_defaults_to_the_player_count() {
    let cfg = bare(r#"{"number:1": 2, "number:2": 2, "number:3": 2}"#, "");
    for players in 2..=3 {
        let g = WireCoop::new_game(&cfg, players, 1).unwrap();
        assert_eq!(g.failure_limit, players as u32);
    }
    let cfg = bare(r#"{"number:1": 2, "number:2": 2}"#, r#""failure_limit": 1"#);
    let mut g = WireCoop::new_with_deal(
        &cfg,
        2,
        &[
            vec!["number:1", "number:2"],
            vec!["number:1", "number:2"],
            vec![],
            vec![],
        ],
    )
    .unwrap();
    // Seat 0 names its 1 at the 2 of seat 1.
    guess_at(&mut g, 0, at(1, 1), "number:1").unwrap();
    assert_eq!(
        g.outcome,
        Some(Outcome::Lost {
            cause: LossCause::FailureLimit
        })
    );
}

#[test]
fn winning_by_cutting_every_wire() {
    let cfg = bare(r#"{"number:1": 1, "number:2": 1}"#, "");
    let mut g = WireCoop::new_with_deal(
        &cfg,
        2,
        &[vec!["number:1"], vec!["number:1"], vec![], vec![]],
    );
    // One copy of 1 only: the deal must be exact.
    assert!(g.is_err());
    g = WireCoop::new_with_deal(
        &cfg,
        2,
        &[vec!["number:1"], vec!["number:2"], vec![], vec![]],
    );
    let mut g = g.unwrap();
    let (one, two) = (wire(&g, "number:1"), wire(&g, "number:2"));
    act(&mut g, 0, Action::SoloCut { wire: one }).unwrap();
    assert_eq!(g.outcome, None);
    act(&mut g, 1, Action::SoloCut { wire: two }).unwrap();
    assert_eq!(g.outcome, Some(Outcome::Won));
    assert_eq!(g.scores(), vec![1, 1]);
}

#[test]
fn seats_without_a_usable_wire_are_skipped() {
    let cfg = bare(r#"{"number:1": 2, "number:2": 1}"#, "");
    // Seat 1 holds nothing. Seat 0 holds stands 0 and 3, seat 2 stand 2.
    let mut g = WireCoop::new_with_deal(
        &cfg,
        3,
        &[
            vec!["number:1"],
            vec![],
            vec!["number:1", "number:2"],
            vec![],
        ],
    )
    .unwrap();
    assert_eq!(g.active, 0);
    guess_at(&mut g, 0, at(2, 0), "number:1").unwrap();
    assert_eq!(g.active, 2, "seat 1 holds nothing and is skipped");
}

#[test]
fn nobody_able_to_act_is_a_stalemate() {
    let registry = r#"{"kinds": {"locked": {"values": [1], "copies": 2, "nameable": false}}}"#;
    let cfg = plain(
        common::config_with(
            Some(registry),
            r#"{"id": "t", "players": {"min": 2, "max": 2}, "wires": {"locked": 2}}"#,
        ),
        false,
    );
    let g = WireCoop::new_with_deal(
        &cfg,
        2,
        &[vec!["locked:1"], vec!["locked:1"], vec![], vec![]],
    )
    .unwrap();
    assert_eq!(
        g.outcome,
        Some(Outcome::Lost {
            cause: LossCause::Stalemate
        })
    );
    assert!(g.to_act().is_empty());
}

#[test]
fn illegal_actions_are_rejected() {
    let g0 = deal_small();
    let (one, two) = (wire(&g0, "number:1"), wire(&g0, "number:2"));
    let check = |action: Action, player: usize| {
        let mut g = g0.clone();
        act(&mut g, player, action)
    };
    let ok = guess(&g0, 0, at(1, 0), "number:1");
    assert!(check(ok, 0).is_ok());
    // Not the active seat.
    assert_eq!(check(ok, 1), Err(WireError::NotYourTurn));
    // A target on the actor's own stands (0 and 2 belong to seat 0).
    for stand in [0, 2] {
        assert!(matches!(
            check(
                Action::Guess {
                    target: at(stand, 0),
                    own: at(0, 0)
                },
                0
            ),
            Err(WireError::Illegal(_))
        ));
    }
    // The named wire is on another seat's stand.
    assert!(matches!(
        check(
            Action::Guess {
                target: at(1, 0),
                own: at(3, 0)
            },
            0
        ),
        Err(WireError::Illegal(_))
    ));
    // Places that do not exist.
    for (target, own) in [
        (at(9, 0), at(0, 0)),
        (at(1, 9), at(0, 0)),
        (at(1, 0), at(0, 9)),
    ] {
        assert!(matches!(
            check(Action::Guess { target, own }, 0),
            Err(WireError::Illegal(_))
        ));
    }
    // A solo cut of a wire the actor does not hold alone.
    assert!(check(Action::SoloCut { wire: two }, 0).is_err());
    assert!(check(Action::SoloCut { wire: 99 }, 0).is_err());
    // Marks only exist during the setup.
    assert!(matches!(
        check(Action::Mark { own: at(0, 0) }, 0),
        Err(WireError::Illegal(_))
    ));

    // A cut wire can be neither targeted nor named.
    let mut g = g0.clone();
    guess_at(&mut g, 0, at(3, 0), "number:1").unwrap(); // cuts 3/0 and 0/0
    assert_eq!(g.stands[0][0].state, SlotState::Cut);
    assert_eq!(g.stands[3][0].state, SlotState::Cut);
    let cut_target = Action::Guess {
        target: at(0, 0),
        own: at(1, 0),
    };
    assert!(matches!(
        act(&mut g, 1, cut_target),
        Err(WireError::Illegal(_))
    ));
    let cut_own = Action::Guess {
        target: at(2, 0),
        own: at(3, 0),
    };
    assert!(matches!(
        act(&mut g, 1, cut_own),
        Err(WireError::Illegal(_))
    ));
    let _ = (one, two);
}

#[test]
fn every_legal_action_applies_and_nothing_else_does() {
    let g0 = WireCoop::new_game(&Config::default(), 3, 5).unwrap();
    // Play a few random moves, then compare the legal list with brute force.
    let mut g = g0.clone();
    let mut rng = engine::Rng::seed_from_u64(1);
    for _ in 0..12 {
        let Some(&p) = g.to_act().first() else { break };
        let legal = g.legal_actions(p);
        assert!(!legal.is_empty());
        for a in &legal {
            let mut c = g.clone();
            assert!(c.apply(&[(p, *a)]).is_ok(), "{a:?} is legal but fails");
        }
        // Brute force over a superset: every guess and mark shape.
        let mut accepted = 0;
        let mut candidates = Vec::new();
        for ts in 0..g.stands.len() {
            for tslot in 0..g.stands[ts].len() {
                for os in 0..g.stands.len() {
                    for oslot in 0..g.stands[os].len() {
                        candidates.push(Action::Guess {
                            target: at(ts, tslot),
                            own: at(os, oslot),
                        });
                    }
                }
                candidates.push(Action::Mark { own: at(ts, tslot) });
            }
        }
        for a in candidates {
            let mut c = g.clone();
            let ok = c.apply(&[(p, a)]).is_ok();
            assert_eq!(ok, legal.contains(&a), "{a:?}");
            accepted += usize::from(ok);
        }
        assert!(accepted > 0);
        let pick = *rng.choose(&legal).unwrap();
        g.apply(&[(p, pick)]).unwrap();
    }
}

#[test]
fn views_hide_other_hands() {
    let g = WireCoop::new_game(&Config::default(), 3, 9).unwrap();
    for p in 0..3 {
        let v = g.view(p);
        assert_eq!(v.owners, g.owners);
        for (s, stand) in v.stands.iter().enumerate() {
            for (i, sv) in stand.iter().enumerate() {
                let real = g.stands[s][i];
                if g.owners[s] == p || real.state != SlotState::Hidden {
                    assert_eq!(sv.wire, Some(real.wire));
                } else {
                    assert_eq!(sv.wire, None, "seat {p} must not see {s}/{i}");
                }
            }
        }
        // The serialized view has no trace of a hidden wire either.
        let json = serde_json::to_string(&v).unwrap();
        assert!(!json.contains("\"stands\":null"));
    }
}

#[test]
fn public_claims_can_be_hidden() {
    let cfg = bare(
        r#"{"number:1": 2, "number:2": 2}"#,
        r#""toggles": {"public_claims": false}"#,
    );
    let mut g = WireCoop::new_with_deal(
        &cfg,
        2,
        &[
            vec!["number:1", "number:2"],
            vec!["number:1", "number:2"],
            vec![],
            vec![],
        ],
    )
    .unwrap();
    guess_at(&mut g, 0, at(1, 1), "number:1").unwrap();
    assert!(matches!(
        g.log[0],
        Event::Guess {
            wire: None,
            hit: false,
            ..
        }
    ));
}

#[test]
fn actions_and_outcomes_have_a_stable_json_shape() {
    let a = Action::Guess {
        target: at(1, 2),
        own: at(0, 3),
    };
    assert_eq!(
        serde_json::to_value(a).unwrap(),
        serde_json::json!({"type": "guess", "target": {"stand": 1, "slot": 2},
            "own": {"stand": 0, "slot": 3}})
    );
    let back: Action = serde_json::from_value(serde_json::to_value(a).unwrap()).unwrap();
    assert_eq!(back, a);
    assert_eq!(
        serde_json::to_value(Action::SoloCut { wire: 4 }).unwrap(),
        serde_json::json!({"type": "solo_cut", "wire": 4})
    );
    assert_eq!(
        serde_json::to_value(Action::Mark { own: at(0, 1) }).unwrap(),
        serde_json::json!({"type": "mark", "own": {"stand": 0, "slot": 1}})
    );
    assert_eq!(
        serde_json::to_value(Outcome::Won).unwrap(),
        serde_json::json!({"result": "won"})
    );
    assert_eq!(
        serde_json::to_value(Outcome::Lost {
            cause: LossCause::FailureLimit
        })
        .unwrap(),
        serde_json::json!({"result": "lost", "cause": "failure_limit"})
    );
}

#[test]
fn setup_deals_every_wire_and_sorts_the_stands() {
    let cfg = Config::default();
    let g = WireCoop::new_game(&cfg, 4, 11).unwrap();
    let mut counts = vec![0u32; g.wires.len()];
    for s in g.stands.iter().flatten() {
        counts[s.wire] += 1;
        assert_eq!(s.state, SlotState::Hidden);
    }
    assert!(counts
        .iter()
        .zip(g.wires.iter())
        .all(|(&n, t)| n == t.copies));
    assert_eq!(g.failures, 0);
    assert_eq!(g.turn, 0);
}

#[test]
fn setup_is_seeded_and_checks_the_player_count() {
    let cfg = Config::default();
    let a = WireCoop::new_game(&cfg, 4, 5).unwrap();
    let b = WireCoop::new_game(&cfg, 4, 5).unwrap();
    let c = WireCoop::new_game(&cfg, 4, 6).unwrap();
    assert_eq!(a, b);
    assert_ne!(a.stands, c.stands);
    assert!(matches!(
        WireCoop::new_game(&cfg, 1, 5),
        Err(WireError::BadPlayerCount { .. })
    ));
    assert!(matches!(
        WireCoop::new_game(&cfg, 6, 5),
        Err(WireError::BadPlayerCount { .. })
    ));
    // A mission range narrower than 2-5 is enforced.
    let hazard = Config::builtin_mission("example-hazard").unwrap();
    assert!(WireCoop::new_game(&hazard, 2, 1).is_err());
    assert!(WireCoop::new_game(&hazard, 3, 1).is_ok());
}

#[test]
fn deals_are_checked() {
    let cfg = small();
    let n = vec!["number:1", "number:2", "number:3", "number:4"];
    // Wrong number of stands for the player count.
    assert!(matches!(
        WireCoop::new_with_deal(&cfg, 2, &[n.clone(), n.clone()]),
        Err(WireError::BadDeal(_))
    ));
    // A wire missing from the deal.
    assert!(matches!(
        WireCoop::new_with_deal(&cfg, 2, &[n.clone(), vec!["number:1"], vec![], vec![]]),
        Err(WireError::BadDeal(_))
    ));
    // Unknown wire and too many copies.
    assert!(matches!(
        WireCoop::new_with_deal(&cfg, 2, &[n.clone(), vec!["number:9"], vec![], vec![]]),
        Err(WireError::BadDeal(_))
    ));
    let too_many = vec!["number:1", "number:1", "number:1"];
    assert!(matches!(
        WireCoop::new_with_deal(&cfg, 2, &[too_many, n, vec![], vec![]]),
        Err(WireError::BadDeal(_))
    ));
}

#[test]
fn state_round_trips_through_json_mid_game() {
    let mut g = WireCoop::new_game(&Config::default(), 3, 4).unwrap();
    let mut agents: Vec<Box<dyn engine::Agent<WireCoop>>> = (0..3)
        .map(|i| Box::new(RandomAgent::new(i)) as Box<dyn engine::Agent<WireCoop>>)
        .collect();
    for _ in 0..8 {
        let Some(&p) = g.to_act().first() else { break };
        let legal = g.legal_actions(p);
        let a = agents[p].choose(&g.view(p), &legal);
        g.apply(&[(p, a)]).unwrap();
    }
    let json = serde_json::to_string(&g).unwrap();
    let back: WireCoop = serde_json::from_str(&json).unwrap();
    assert_eq!(back, g);
    let v = g.view(1);
    let back: wire_coop::View = serde_json::from_str(&serde_json::to_string(&v).unwrap()).unwrap();
    assert_eq!(back, v);
}

#[test]
fn random_games_finish_for_every_built_in_mission() {
    for m in &MissionSet::builtin().missions {
        for players in m.players.min..=m.players.max {
            for seed in 0..3 {
                let cfg = Config::new(m.clone());
                let mut g = WireCoop::new_game(&cfg, players, seed).unwrap();
                let mut agents: Vec<Box<dyn engine::Agent<WireCoop>>> = (0..players)
                    .map(|i| Box::new(RandomAgent::new(seed * 10 + i as u64)) as _)
                    .collect();
                play(&mut g, &mut agents, 2000).unwrap();
                assert!(g.outcome.is_some(), "{} with {players}", m.id);
            }
        }
    }
}

#[test]
fn own_picks_a_face_down_wire_first() {
    // The test helper mirrors what the bot does: prefer a face-down wire.
    let g = deal_small();
    let o = own(&g, 0, "number:1");
    assert_eq!(g.stands[o.stand][o.slot].state, SlotState::Hidden);
}
