//! Rules of Wire Co-op on stacked deals.

mod common;

use common::{config_with, mission};
use engine::{play, Game, RandomAgent};
use wire_coop::{
    Action, Config, Event, LossCause, Outcome, SlotState, WireCoop, WireError, WireId,
};

/// Four numbers, two copies each, for two players.
fn small() -> Config {
    mission(
        r#"{"number:1": 2, "number:2": 2, "number:3": 2, "number:4": 2}"#,
        "",
    )
}

fn wire(g: &WireCoop, key: &str) -> WireId {
    g.wires
        .iter()
        .position(|t| t.key == key)
        .expect("wire in play")
}

fn deal_small() -> WireCoop {
    let n = vec!["number:1", "number:2", "number:3", "number:4"];
    WireCoop::new_with_deal(&small(), &[n.clone(), n]).unwrap()
}

fn act(g: &mut WireCoop, action: Action) -> Result<(), WireError> {
    let p = g.active;
    g.apply(&[(p, action)])
}

#[test]
fn correct_guess_cuts_both_wires() {
    let mut g = deal_small();
    let two = wire(&g, "number:2");
    act(
        &mut g,
        Action::Guess {
            target: 1,
            slot: 1,
            wire: two,
        },
    )
    .unwrap();
    assert_eq!(g.failures, 0);
    assert_eq!(g.rows[1][1].state, SlotState::Cut);
    assert_eq!(g.rows[0][1].state, SlotState::Cut);
    assert_eq!(g.rows[0][0].state, SlotState::Hidden);
    assert_eq!(g.active, 1, "the turn passes on");
    assert_eq!(g.turn, 1);
    assert_eq!(
        g.log,
        vec![Event::Guess {
            actor: 0,
            target: 1,
            slot: 1,
            wire: Some(two),
            hit: true
        }]
    );
}

#[test]
fn wrong_guess_costs_a_failure_and_marks_the_wire() {
    let mut g = deal_small();
    let one = wire(&g, "number:1");
    let two = wire(&g, "number:2");
    act(
        &mut g,
        Action::Guess {
            target: 1,
            slot: 1,
            wire: one,
        },
    )
    .unwrap();
    assert_eq!(g.failures, 1);
    assert_eq!(g.rows[1][1].state, SlotState::Marked);
    assert_eq!(g.rows[1][1].wire, two, "the token shows the true wire");
    assert_eq!(
        g.rows[0][0].state,
        SlotState::Hidden,
        "the actor loses nothing"
    );
    assert_eq!(g.outcome, None);
    assert_eq!(g.active, 1);

    // Everybody sees the token and the claim.
    let v = g.view(0);
    assert_eq!(v.rows[1][1].wire, Some(two));
    assert_eq!(v.rows[1][1].state, SlotState::Marked);
    assert_eq!(v.rows[1][0].wire, None);
    assert_eq!(v.failures, 1);
    assert!(matches!(
        v.log[0],
        Event::Guess {
            wire: Some(w),
            hit: false,
            ..
        } if w == one
    ));

    // A marked wire can be targeted again and is then a sure hit.
    act(
        &mut g,
        Action::Guess {
            target: 0,
            slot: 0,
            wire: one,
        },
    )
    .unwrap();
    assert_eq!(g.failures, 1);
    assert_eq!(g.rows[0][0].state, SlotState::Cut);
}

#[test]
fn a_hit_cuts_a_face_down_copy_before_a_marked_one() {
    let cfg = mission(r#"{"number:1": 3, "number:2": 1}"#, r#""failure_limit": 5"#);
    let mut g = WireCoop::new_with_deal(
        &cfg,
        &[vec!["number:1", "number:1"], vec!["number:1", "number:2"]],
    )
    .unwrap();
    let one = wire(&g, "number:1");
    let two = wire(&g, "number:2");
    // p0 names 1 at p1's 2: wrong, the 2 gets a token.
    act(
        &mut g,
        Action::Guess {
            target: 1,
            slot: 1,
            wire: one,
        },
    )
    .unwrap();
    // p1 names 2 at p0's first 1: wrong, that 1 gets a token.
    act(
        &mut g,
        Action::Guess {
            target: 0,
            slot: 0,
            wire: two,
        },
    )
    .unwrap();
    assert_eq!(g.rows[0][0].state, SlotState::Marked);
    // p0 names 1 at p1's face-down 1: right. The cut copy is the face-down
    // one at slot 1; the marked copy stays.
    act(
        &mut g,
        Action::Guess {
            target: 1,
            slot: 0,
            wire: one,
        },
    )
    .unwrap();
    assert_eq!(g.rows[0][1].state, SlotState::Cut);
    assert_eq!(g.rows[0][0].state, SlotState::Marked);
    assert_eq!(g.rows[1][0].state, SlotState::Cut);
}

#[test]
fn solo_cut_needs_all_remaining_copies() {
    let cfg = mission(r#"{"number:1": 2, "number:2": 2}"#, "");
    // p0 holds both 1s: it may solo-cut 1 but not 2.
    let mut g = WireCoop::new_with_deal(
        &cfg,
        &[vec!["number:1", "number:1"], vec!["number:2", "number:2"]],
    )
    .unwrap();
    let one = wire(&g, "number:1");
    let two = wire(&g, "number:2");
    let legal = g.legal_actions(0);
    assert!(legal.contains(&Action::SoloCut { wire: one }));
    assert!(!legal.contains(&Action::SoloCut { wire: two }));
    act(&mut g, Action::SoloCut { wire: one }).unwrap();
    assert!(g.rows[0].iter().all(|s| s.state == SlotState::Cut));
    assert_eq!(g.failures, 0);
    assert_eq!(g.outcome, None);
    assert_eq!(
        g.log,
        vec![Event::SoloCut {
            actor: 0,
            wire: one,
            count: 2
        }]
    );
    // p1 now holds all the remaining 2s; its solo cut wins the game.
    assert_eq!(g.active, 1);
    assert_eq!(g.legal_actions(1), vec![Action::SoloCut { wire: two }]);
    act(&mut g, Action::SoloCut { wire: two }).unwrap();
    assert_eq!(g.outcome, Some(Outcome::Won));
    assert_eq!(g.scores(), vec![1, 1]);
    assert!(g.is_over());
    assert!(g.to_act().is_empty());
}

#[test]
fn solo_cut_is_refused_when_another_seat_holds_a_copy() {
    let mut g = deal_small();
    let one = wire(&g, "number:1");
    assert!(act(&mut g, Action::SoloCut { wire: one }).is_err());
    // Marked copies of the actor count as held.
    let cfg = mission(r#"{"number:1": 2, "number:2": 2}"#, "");
    let mut g = WireCoop::new_with_deal(
        &cfg,
        &[vec!["number:1", "number:2"], vec!["number:1", "number:2"]],
    )
    .unwrap();
    let two = wire(&g, "number:2");
    let one = wire(&g, "number:1");
    // p0 hits p1's 1: afterwards nobody holds both copies of anything.
    act(
        &mut g,
        Action::Guess {
            target: 1,
            slot: 0,
            wire: one,
        },
    )
    .unwrap();
    assert!(g
        .legal_actions(1)
        .iter()
        .all(|a| !matches!(a, Action::SoloCut { .. })));
    // p1's only remaining wire is a 2, and p0's too.
    assert_eq!(g.remaining(two), 2);
}

#[test]
fn solo_cut_can_be_switched_off() {
    let cfg = mission(
        r#"{"number:1": 2, "number:2": 2}"#,
        r#""toggles": {"solo_cut": false}"#,
    );
    let mut g = WireCoop::new_with_deal(
        &cfg,
        &[vec!["number:1", "number:1"], vec!["number:2", "number:2"]],
    )
    .unwrap();
    let one = wire(&g, "number:1");
    assert!(g
        .legal_actions(0)
        .iter()
        .all(|a| !matches!(a, Action::SoloCut { .. })));
    assert!(act(&mut g, Action::SoloCut { wire: one }).is_err());
}

#[test]
fn revealing_a_hazard_loses_at_once() {
    let cfg = mission(r#"{"number:1": 1, "number:2": 1, "hazard:1.5": 1}"#, "");
    let mut g =
        WireCoop::new_with_deal(&cfg, &[vec!["number:1", "number:2"], vec!["hazard:1.5"]]).unwrap();
    let one = wire(&g, "number:1");
    let hazard = wire(&g, "hazard:1.5");
    assert!(g.wires[hazard].ends_game_on_cut);
    // The hazard cannot be named, by anyone.
    assert!(g
        .legal_actions(0)
        .iter()
        .all(|a| !matches!(a, Action::Guess { wire, .. } if *wire == hazard)));
    act(
        &mut g,
        Action::Guess {
            target: 1,
            slot: 0,
            wire: one,
        },
    )
    .unwrap();
    assert_eq!(g.failures, 1);
    assert_eq!(g.rows[1][0].state, SlotState::Marked);
    assert_eq!(
        g.outcome,
        Some(Outcome::Lost {
            cause: LossCause::Hazard
        })
    );
    assert_eq!(g.scores(), vec![0, 0]);
    assert!(g.legal_actions(0).is_empty());
    assert_eq!(
        g.apply(&[(0, Action::SoloCut { wire: one })]),
        Err(WireError::GameOver)
    );
}

#[test]
fn the_hazard_does_not_have_to_be_cut_to_win() {
    let cfg = mission(r#"{"number:1": 1, "hazard:1.5": 1}"#, "");
    // The hazard holder cannot act, so the first seat that can is seat 1.
    let mut g = WireCoop::new_with_deal(&cfg, &[vec!["hazard:1.5"], vec!["number:1"]]).unwrap();
    assert_eq!(g.active, 1);
    let one = wire(&g, "number:1");
    act(&mut g, Action::SoloCut { wire: one }).unwrap();
    assert_eq!(g.outcome, Some(Outcome::Won));
    assert_eq!(g.rows[0][0].state, SlotState::Hidden);
}

#[test]
fn failure_limit_loses_and_defaults_to_the_player_count() {
    let mut g = deal_small();
    assert_eq!(g.failure_limit, 2, "default: one failure per player");
    let one = wire(&g, "number:1");
    act(
        &mut g,
        Action::Guess {
            target: 1,
            slot: 1,
            wire: one,
        },
    )
    .unwrap();
    assert_eq!(g.outcome, None);
    act(
        &mut g,
        Action::Guess {
            target: 0,
            slot: 3,
            wire: one,
        },
    )
    .unwrap();
    assert_eq!(g.failures, 2);
    assert_eq!(
        g.outcome,
        Some(Outcome::Lost {
            cause: LossCause::FailureLimit
        })
    );

    let cfg = mission(r#"{"number:1": 2, "number:2": 2}"#, r#""failure_limit": 3"#);
    let g = WireCoop::new_with_deal(
        &cfg,
        &[vec!["number:1", "number:2"], vec!["number:1", "number:2"]],
    )
    .unwrap();
    assert_eq!(g.failure_limit, 3);
}

#[test]
fn winning_by_cutting_every_wire() {
    let cfg = mission(r#"{"number:1": 2, "number:2": 2}"#, "");
    let mut g = WireCoop::new_with_deal(
        &cfg,
        &[vec!["number:1", "number:2"], vec!["number:1", "number:2"]],
    )
    .unwrap();
    let one = wire(&g, "number:1");
    let two = wire(&g, "number:2");
    act(
        &mut g,
        Action::Guess {
            target: 1,
            slot: 0,
            wire: one,
        },
    )
    .unwrap();
    assert_eq!(g.outcome, None);
    act(
        &mut g,
        Action::Guess {
            target: 0,
            slot: 1,
            wire: two,
        },
    )
    .unwrap();
    assert_eq!(g.outcome, Some(Outcome::Won));
    assert_eq!(g.scores(), vec![1, 1]);
}

#[test]
fn seats_without_wires_are_skipped() {
    let cfg = mission(r#"{"number:1": 2, "number:2": 2}"#, "");
    let mut g = WireCoop::new_with_deal(
        &cfg,
        &[
            vec!["number:1", "number:2"],
            vec!["number:1"],
            vec!["number:2"],
        ],
    )
    .unwrap();
    let one = wire(&g, "number:1");
    act(
        &mut g,
        Action::Guess {
            target: 1,
            slot: 0,
            wire: one,
        },
    )
    .unwrap();
    // Seat 1 has nothing left to name: seat 2 acts.
    assert_eq!(g.active, 2);
    assert!(g.legal_actions(1).is_empty());
    assert!(!g.legal_actions(2).is_empty());
}

#[test]
fn nobody_able_to_act_is_a_stalemate() {
    let registry = r#"{"kinds": {"locked": {"values": [1], "copies": 2, "nameable": false}}}"#;
    let cfg = config_with(
        Some(registry),
        r#"{"id": "t", "players": {"min": 2, "max": 2}, "wires": {"locked": 2}}"#,
    );
    let g = WireCoop::new_with_deal(&cfg, &[vec!["locked:1"], vec!["locked:1"]]).unwrap();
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
    let mut g = deal_small();
    let one = wire(&g, "number:1");
    // Not the active seat.
    assert_eq!(
        g.apply(&[(
            1,
            Action::Guess {
                target: 0,
                slot: 0,
                wire: one
            }
        )]),
        Err(WireError::NotYourTurn)
    );
    assert_eq!(g.apply(&[]), Err(WireError::NotYourTurn));
    // Own row, bad seat, bad slot, bad wire.
    for action in [
        Action::Guess {
            target: 0,
            slot: 0,
            wire: one,
        },
        Action::Guess {
            target: 5,
            slot: 0,
            wire: one,
        },
        Action::Guess {
            target: 1,
            slot: 9,
            wire: one,
        },
        Action::Guess {
            target: 1,
            slot: 0,
            wire: 99,
        },
    ] {
        assert!(matches!(
            g.apply(&[(0, action)]),
            Err(WireError::Illegal(_))
        ));
    }
    // Nothing changed.
    assert_eq!(g, deal_small());

    // A wire the actor does not hold, and a cut target.
    let cfg = mission(r#"{"number:1": 2, "number:2": 2}"#, "");
    let mut g = WireCoop::new_with_deal(
        &cfg,
        &[vec!["number:1", "number:1"], vec!["number:2", "number:2"]],
    )
    .unwrap();
    let two = wire(&g, "number:2");
    assert!(act(
        &mut g,
        Action::Guess {
            target: 1,
            slot: 0,
            wire: two
        }
    )
    .is_err());
    // p0 solo-cuts its 1s; p1 cannot point at a cut wire.
    let one = wire(&g, "number:1");
    act(&mut g, Action::SoloCut { wire: one }).unwrap();
    assert!(matches!(
        act(
            &mut g,
            Action::Guess {
                target: 0,
                slot: 0,
                wire: two
            }
        ),
        Err(WireError::Illegal(_))
    ));
}

#[test]
fn every_legal_action_applies_and_nothing_else_does() {
    let g = deal_small();
    let legal = g.legal_actions(0);
    assert!(!legal.is_empty());
    for a in &legal {
        let mut g2 = g.clone();
        assert!(g2.apply(&[(0, *a)]).is_ok(), "{a:?}");
    }
    assert!(g.legal_actions(1).is_empty(), "only the active seat acts");
}

#[test]
fn views_hide_other_hands() {
    let g = deal_small();
    let v = g.view(0);
    assert!(v.rows[0].iter().all(|s| s.wire.is_some()));
    assert!(v.rows[1].iter().all(|s| s.wire.is_none()));
    assert_eq!(v.active, Some(0));
    assert_eq!(v.failure_limit, 2);
    let json = serde_json::to_string(&v).unwrap();
    let back: wire_coop::View = serde_json::from_str(&json).unwrap();
    assert_eq!(back, v);
    // The other seat's view differs, and carries nothing of seat 1's wires.
    assert_ne!(g.view(1), v);
}

#[test]
fn public_claims_can_be_hidden() {
    let cfg = mission(
        r#"{"number:1": 2, "number:2": 2}"#,
        r#""toggles": {"public_claims": false}"#,
    );
    let mut g = WireCoop::new_with_deal(
        &cfg,
        &[vec!["number:1", "number:2"], vec!["number:1", "number:2"]],
    )
    .unwrap();
    let two = wire(&g, "number:2");
    act(
        &mut g,
        Action::Guess {
            target: 1,
            slot: 0,
            wire: two,
        },
    )
    .unwrap();
    assert!(matches!(
        g.log[0],
        Event::Guess {
            wire: None,
            hit: false,
            ..
        }
    ));
    // A hit always shows the wire.
    let one = wire(&g, "number:1");
    act(
        &mut g,
        Action::Guess {
            target: 0,
            slot: 0,
            wire: one,
        },
    )
    .unwrap();
    assert!(matches!(
        g.log[1],
        Event::Guess {
            wire: Some(_),
            hit: true,
            ..
        }
    ));
}

#[test]
fn actions_and_outcomes_have_a_stable_json_shape() {
    let a = Action::Guess {
        target: 2,
        slot: 3,
        wire: 7,
    };
    assert_eq!(
        serde_json::to_string(&a).unwrap(),
        r#"{"type":"guess","target":2,"slot":3,"wire":7}"#
    );
    assert_eq!(
        serde_json::to_string(&Action::SoloCut { wire: 1 }).unwrap(),
        r#"{"type":"solo_cut","wire":1}"#
    );
    assert_eq!(
        serde_json::to_string(&Outcome::Lost {
            cause: LossCause::Hazard
        })
        .unwrap(),
        r#"{"result":"lost","cause":"hazard"}"#
    );
    assert_eq!(
        serde_json::to_string(&Outcome::Won).unwrap(),
        r#"{"result":"won"}"#
    );
}

#[test]
fn setup_deals_every_wire_and_sorts_rows() {
    for (id, players) in [
        ("example-basic", 2),
        ("example-basic", 3),
        ("example-basic", 5),
        ("example-hazard", 4),
        ("example-neutral", 5),
        ("example-short", 3),
    ] {
        let config = Config::builtin_mission(id).unwrap();
        for seed in 0..20 {
            let g = WireCoop::new_game(&config, players, seed).unwrap();
            let total: usize = g.rows.iter().map(|r| r.len()).sum();
            let expected: usize = g.wires.iter().map(|t| t.copies as usize).sum();
            assert_eq!(total, expected);
            let (min, max) = (
                g.rows.iter().map(|r| r.len()).min().unwrap(),
                g.rows.iter().map(|r| r.len()).max().unwrap(),
            );
            assert!(max - min <= 1, "{id}: hands are dealt evenly");
            for (w, t) in g.wires.iter().enumerate() {
                let n: usize = g.rows.iter().flatten().filter(|s| s.wire == w).count();
                assert_eq!(n, t.copies as usize, "{id}: copies of {}", t.key);
            }
            for row in &g.rows {
                assert!(
                    row.windows(2).all(|p| p[0].wire <= p[1].wire),
                    "sorted rows"
                );
            }
            let to_act = g.to_act();
            assert!(g.is_over() || !g.legal_actions(to_act[0]).is_empty());
        }
    }
}

#[test]
fn setup_is_seeded_and_checks_the_player_count() {
    let config = Config::default();
    let a = WireCoop::new_game(&config, 4, 11).unwrap();
    let b = WireCoop::new_game(&config, 4, 11).unwrap();
    let c = WireCoop::new_game(&config, 4, 12).unwrap();
    assert_eq!(a, b);
    assert_ne!(a, c);
    assert!(matches!(
        WireCoop::new_game(&config, 1, 0),
        Err(WireError::BadPlayerCount { .. })
    ));
    assert!(matches!(
        WireCoop::new_game(&config, 6, 0),
        Err(WireError::BadPlayerCount { .. })
    ));
    let hazard = Config::builtin_mission("example-hazard").unwrap();
    assert!(
        WireCoop::new_game(&hazard, 2, 0).is_err(),
        "mission needs 3-5"
    );
}

#[test]
fn deals_are_checked() {
    let cfg = small();
    let n = vec!["number:1", "number:2", "number:3", "number:4"];
    assert!(matches!(
        WireCoop::new_with_deal(&cfg, &[n.clone(), vec!["number:1"]]),
        Err(WireError::BadDeal(_))
    ));
    assert!(matches!(
        WireCoop::new_with_deal(&cfg, &[n.clone(), vec!["number:9"]]),
        Err(WireError::BadDeal(_))
    ));
    let mut too_many = n.clone();
    too_many.push("number:1");
    too_many.push("number:1");
    assert!(matches!(
        WireCoop::new_with_deal(&cfg, &[too_many, n]),
        Err(WireError::BadDeal(_))
    ));
}

#[test]
fn state_round_trips_through_json_mid_game() {
    let config = Config::builtin_mission("example-hazard").unwrap();
    let mut g = WireCoop::new_game(&config, 4, 5).unwrap();
    let mut agents: Vec<Box<dyn engine::Agent<WireCoop>>> = (0..4)
        .map(|p| Box::new(RandomAgent::new(p)) as Box<dyn engine::Agent<WireCoop>>)
        .collect();
    let _ = play(&mut g, &mut agents, 3);
    let json = serde_json::to_string(&g).unwrap();
    let back: WireCoop = serde_json::from_str(&json).unwrap();
    assert_eq!(back, g);
}

#[test]
fn random_games_finish_for_every_built_in_mission() {
    let missions = wire_coop::MissionSet::builtin();
    for m in &missions.missions {
        let config = Config::new(m.clone());
        for players in m.players.min..=m.players.max {
            for seed in 0..40u64 {
                let mut g = WireCoop::new_game(&config, players, seed).unwrap();
                let mut agents: Vec<Box<dyn engine::Agent<WireCoop>>> = (0..players)
                    .map(|p| {
                        Box::new(RandomAgent::new(seed * 31 + p as u64))
                            as Box<dyn engine::Agent<WireCoop>>
                    })
                    .collect();
                let scores = play(&mut g, &mut agents, 1000)
                    .unwrap_or_else(|e| panic!("{} {players}p seed {seed}: {e}", m.id));
                assert!(g.is_over());
                assert_eq!(scores.len(), players);
                assert!(g.failures <= g.failure_limit);
                for row in &g.rows {
                    assert!(row.windows(2).all(|p| p[0].wire <= p[1].wire));
                }
            }
        }
    }
}
