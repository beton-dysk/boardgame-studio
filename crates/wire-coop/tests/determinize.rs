//! `determinize` and the deductions behind it, checked on real games with
//! stands, setup marks, the shared token pool and helpers.

mod common;

use common::{at, bare, wire};
use engine::{Agent, Game, Rng};
use wire_coop::knowledge::{Knowledge, SlotKnowledge};
use wire_coop::{Config, DeductionAgent, Event, RandomAgent, SlotState, View, WireCoop};

/// Plays a game with a mix of bots and calls `check` on every state.
fn walk(config: &Config, players: usize, seed: u64, mut check: impl FnMut(&WireCoop)) {
    let mut g = WireCoop::new_game(config, players, seed).unwrap();
    let mut smart: Vec<DeductionAgent> = (0..players)
        .map(|p| DeductionAgent::with_samples(seed * 7 + p as u64, 8))
        .collect();
    let mut random: Vec<RandomAgent> = (0..players)
        .map(|p| RandomAgent::new(seed * 13 + p as u64))
        .collect();
    let mut coin = Rng::seed_from_u64(seed);
    while !g.is_over() {
        check(&g);
        let p = g.to_act()[0];
        let legal = g.legal_actions(p);
        let view = g.view(p);
        // Mostly sensible moves, sometimes random ones (more failures,
        // tokens and claims).
        let action = if coin.below(4) == 0 {
            <RandomAgent as Agent<WireCoop>>::choose(&mut random[p], &view, &legal)
        } else {
            smart[p].choose(&view, &legal)
        };
        g.apply(&[(p, action)]).unwrap();
    }
    check(&g);
}

/// Independent check of the public claims: every own wire that was named in
/// public (a setup mark, a guess, a double guess, a detector, an
/// announcement) has the type that was said.
fn claims_hold(g: &WireCoop) -> bool {
    let at_wire = |r: wire_coop::SlotRef| g.stands[r.stand][r.slot].wire;
    g.log.iter().all(|ev| match *ev {
        Event::Mark { own, wire, .. } | Event::Announce { own, wire, .. } => at_wire(own) == wire,
        Event::Guess { own, wire, .. } | Event::DoubleDetector { own, wire, .. } => {
            wire.is_none_or(|w| own.is_none_or(|o| at_wire(o) == w))
        }
        Event::DoubleGuess { own, wires, .. } => wires.is_none_or(|w| {
            own.iter()
                .zip(w)
                .all(|(o, w)| o.is_none_or(|o| at_wire(o) == w))
        }),
        _ => true,
    })
}

fn assert_consistent(g: &WireCoop, view: &View, d: &WireCoop) {
    let p = view.player;
    assert_eq!(&d.view(p), view, "the view is reproduced");
    for stand in &d.stands {
        assert!(
            stand.windows(2).all(|w| w[0].wire <= w[1].wire),
            "stands are sorted"
        );
    }
    for (w, t) in d.wires.iter().enumerate() {
        let n = d.stands.iter().flatten().filter(|s| s.wire == w).count();
        assert_eq!(n, t.copies as usize, "copy counts of {}", t.key);
    }
    assert!(claims_hold(d), "claims hold in the determinization");
    assert_eq!(d.failures, g.failures);
    assert_eq!(d.outcome, g.outcome);
    assert_eq!(d.tokens_left, g.tokens_left, "the pool is public");
    assert_eq!(d.owners, g.owners);
    if g.outcome.is_none() {
        assert_eq!(d.active, g.active);
    }
    // Cut and marked wires are as in the real game.
    for (s, stand) in g.stands.iter().enumerate() {
        for (i, x) in stand.iter().enumerate() {
            if x.state != SlotState::Hidden {
                assert_eq!(d.stands[s][i], *x);
            }
        }
    }
    for s in g.stands_of(p) {
        assert_eq!(d.stands[s], g.stands[s], "own stands are exact");
    }
}

#[test]
fn determinizations_are_consistent_with_the_view() {
    let mut rng = Rng::seed_from_u64(99);
    for (id, players) in [
        ("example-basic", 2),
        ("example-basic", 3),
        ("example-basic", 4),
        ("example-basic", 5),
        ("example-hazard", 3),
        ("example-hazard", 5),
        ("example-neutral", 4),
        ("example-short", 3),
        ("example-silent", 4),
    ] {
        let config = Config::builtin_mission(id).unwrap();
        for seed in 0..10 {
            walk(&config, players, seed, |g| {
                for p in 0..players {
                    let view = g.view(p);
                    for _ in 0..3 {
                        let d = WireCoop::determinize(&view, &mut rng);
                        assert_consistent(g, &view, &d);
                    }
                }
            });
        }
    }
}

#[test]
fn the_real_wires_are_always_among_the_possible_ones() {
    for (id, players) in [
        ("example-basic", 2),
        ("example-basic", 3),
        ("example-basic", 4),
        ("example-hazard", 4),
        ("example-neutral", 3),
        ("example-blind-tokens", 4),
    ] {
        let config = Config::builtin_mission(id).unwrap();
        for seed in 0..20 {
            walk(&config, players, seed, |g| {
                for p in 0..players {
                    let view = g.view(p);
                    let k = Knowledge::new(&view);
                    assert!(
                        k.consistent,
                        "{id} seed {seed}: the real state is consistent"
                    );
                    for (i, v) in k.vars.iter().enumerate() {
                        assert_ne!(
                            g.owners[v.stand], p,
                            "only wires of the other seats are unknown"
                        );
                        let truth = g.stands[v.stand][v.slot].wire;
                        assert_ne!(
                            k.domains[i] & (1u128 << truth),
                            0,
                            "{id} seed {seed}: the true wire is in the domain"
                        );
                        assert_eq!(k.slot(v.stand, v.slot), SlotKnowledge::Unknown(i));
                    }
                }
            });
        }
    }
}

#[test]
fn views_with_one_possible_fill_determinize_exactly() {
    // Seat 0 holds both copies of 1 (stands 0 and 2): the other seat must
    // hold both 2s (stands 1 and 3).
    let cfg = bare(r#"{"number:1": 2, "number:2": 2}"#, "");
    let g = WireCoop::new_with_deal(
        &cfg,
        2,
        &[
            vec!["number:1"],
            vec!["number:2"],
            vec!["number:1"],
            vec!["number:2"],
        ],
    )
    .unwrap();
    let view = g.view(0);
    let mut rng = Rng::seed_from_u64(1);
    for _ in 0..10 {
        assert_eq!(WireCoop::determinize(&view, &mut rng), g);
    }
    let k = Knowledge::new(&view);
    assert!(
        k.domains.iter().all(|&d| d == 1u128 << 1),
        "both wires are 2s"
    );
}

#[test]
fn two_stands_of_one_seat_are_sorted_separately() {
    // Seat 0 holds [1, 4] and [2, 3]: the concatenation is not sorted. The
    // views of the other seat must still be a legal pair of sorted rows.
    let cfg = bare(
        r#"{"number:1": 1, "number:2": 1, "number:3": 1, "number:4": 1, "number:5": 2}"#,
        "",
    );
    let g = WireCoop::new_with_deal(
        &cfg,
        2,
        &[
            vec!["number:1", "number:4"],
            vec!["number:5", "number:5"],
            vec!["number:2", "number:3"],
            vec![],
        ],
    )
    .unwrap();
    let view = g.view(1);
    let k = Knowledge::new(&view);
    assert!(k.consistent);
    assert_eq!(k.vars.len(), 4, "four unknown wires on two stands");
    let mut rng = Rng::seed_from_u64(4);
    for _ in 0..20 {
        let d = WireCoop::determinize(&view, &mut rng);
        assert_eq!(&d.view(1), &view);
        for stand in &d.stands {
            assert!(stand.windows(2).all(|w| w[0].wire <= w[1].wire));
        }
        // Each stand has its own row: stand 0 and stand 2 are separate.
        assert_eq!(d.stands[0].len(), 2);
        assert_eq!(d.stands[2].len(), 2);
    }
}

/// Seat 0 holds both 1s (stands 0 and 3); two 2s and two 3s are spread over
/// seats 1 and 2 (three players).
fn spread_game() -> WireCoop {
    let cfg = bare(r#"{"number:1": 2, "number:2": 2, "number:3": 2}"#, "");
    WireCoop::new_with_deal(
        &cfg,
        3,
        &[
            vec!["number:1"],
            vec!["number:2", "number:3"],
            vec!["number:2", "number:3"],
            vec!["number:1"],
        ],
    )
    .unwrap()
}

#[test]
fn a_public_claim_pins_the_named_own_wire() {
    let g = spread_game();
    let (two, three) = (wire(&g, "number:2"), wire(&g, "number:3"));
    let mut view = g.view(0);
    let k = Knowledge::new(&view);
    assert_eq!(k.vars.len(), 4);
    assert_eq!(k.slot(1, 1), SlotKnowledge::Unknown(1));
    // The log says seat 1 failed a guess naming its own wire on stand 1,
    // slot 1 (only the actor's own view has the spot): that wire is a 3.
    view.log.push(Event::Guess {
        actor: 1,
        target: at(0, 0),
        own: Some(at(1, 1)),
        wire: Some(three),
        hit: false,
        no_token: false,
    });
    let k = Knowledge::new(&view);
    assert_eq!(k.slot(1, 1), SlotKnowledge::Known(three));
    assert_eq!(k.vars.len(), 3, "the named wire is not a variable any more");
    let mut rng = Rng::seed_from_u64(5);
    let mut both_threes = 0;
    let n = 3000;
    for _ in 0..n {
        let d = WireCoop::determinize(&view, &mut rng);
        assert_eq!(d.stands[1][1].wire, three, "the named wire stays a 3");
        match d.stands[1][0].wire {
            w if w == three => {
                both_threes += 1;
                assert_eq!(
                    d.stands[2].iter().map(|s| s.wire).collect::<Vec<_>>(),
                    [two, two]
                );
            }
            w => {
                assert_eq!(w, two);
                assert_eq!(
                    d.stands[2].iter().map(|s| s.wire).collect::<Vec<_>>(),
                    [two, three]
                );
            }
        }
    }
    // The sampler is uniform over the matchings of the remaining unseen cards
    // (2, 2, 3) to the free places: the third wire of stand 1 is the one
    // unseen 3 in one of three cases.
    let frac = both_threes as f64 / n as f64;
    assert!((frac - 1.0 / 3.0).abs() < 0.04, "{frac}");
}

#[test]
fn sampling_follows_the_dealing_odds() {
    // Dealing labelled wires gives P(stand 1 = {2,2}) = P(stand 1 = {3,3}) =
    // 1/6 and P(stand 1 = {2,3}) = 2/3.
    let g = spread_game();
    let view = g.view(0);
    let k = Knowledge::new(&view);
    let mut rng = Rng::seed_from_u64(2024);
    let mut chain = k.chain(&mut rng).unwrap();
    let mut fill = Vec::new();
    let mut counts = [0u32; 3];
    let n = 12_000;
    for _ in 0..n {
        chain.step(&k, &mut rng, 12);
        chain.fill(&k, &mut fill);
        // The variables are stand 1's two wires, then stand 2's; the ids 1
        // and 2 are the numbers 2 and 3.
        let idx = match (fill[0], fill[1]) {
            (1, 1) => 0,
            (1, 2) => 1,
            (2, 2) => 2,
            other => panic!("impossible fill {other:?}"),
        };
        counts[idx] += 1;
    }
    let frac = |i: usize| counts[i] as f64 / n as f64;
    assert!((frac(0) - 1.0 / 6.0).abs() < 0.03, "{counts:?}");
    assert!((frac(1) - 2.0 / 3.0).abs() < 0.03, "{counts:?}");
    assert!((frac(2) - 1.0 / 6.0).abs() < 0.03, "{counts:?}");
}
