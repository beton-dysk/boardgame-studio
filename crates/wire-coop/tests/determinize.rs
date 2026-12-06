//! `determinize` and the deductions behind it, checked on real games.

mod common;

use common::mission;
use engine::{Agent, Game, Rng};
use wire_coop::knowledge::{Knowledge, SlotKnowledge};
use wire_coop::{Config, DeductionAgent, Event, RandomAgent, SlotState, View, WireCoop};

/// Plays `steps` moves with a mix of bots and calls `check` on every state.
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

/// Independent check of the public claims: whoever failed a guess naming
/// `w` held an uncut `w` at that moment.
fn claims_hold(g: &WireCoop) -> bool {
    let mut cut_before = vec![vec![0u32; g.wires.len()]; g.rows.len()];
    for ev in &g.log {
        match *ev {
            Event::Guess {
                actor,
                target,
                wire,
                hit,
                ..
            } => {
                let Some(w) = wire else { continue };
                if hit {
                    cut_before[actor][w] += 1;
                    cut_before[target][w] += 1;
                } else {
                    let total = g.rows[actor].iter().filter(|s| s.wire == w).count() as u32;
                    if total < cut_before[actor][w] + 1 {
                        return false;
                    }
                }
            }
            Event::SoloCut { actor, wire, count } => cut_before[actor][wire] += count,
            // Equipment events are covered by `tests/equipment.rs`.
            _ => {}
        }
    }
    true
}

fn assert_consistent(g: &WireCoop, view: &View, d: &WireCoop) {
    let p = view.player;
    assert_eq!(&d.view(p), view, "the view is reproduced");
    for row in &d.rows {
        assert!(
            row.windows(2).all(|w| w[0].wire <= w[1].wire),
            "rows are sorted"
        );
    }
    for (w, t) in d.wires.iter().enumerate() {
        let n = d.rows.iter().flatten().filter(|s| s.wire == w).count();
        assert_eq!(n, t.copies as usize, "copy counts of {}", t.key);
    }
    assert!(claims_hold(d), "claims hold in the determinization");
    assert_eq!(d.failures, g.failures);
    assert_eq!(d.outcome, g.outcome);
    if g.outcome.is_none() {
        assert_eq!(d.active, g.active);
    }
    // Cut and marked wires are as in the real game.
    for (q, row) in g.rows.iter().enumerate() {
        for (i, s) in row.iter().enumerate() {
            if s.state != SlotState::Hidden {
                assert_eq!(d.rows[q][i], *s);
            }
        }
    }
    assert_eq!(d.rows[p], g.rows[p], "own row is exact");
}

#[test]
fn determinizations_are_consistent_with_the_view() {
    let mut rng = Rng::seed_from_u64(99);
    for (id, players) in [
        ("example-basic", 2),
        ("example-basic", 4),
        ("example-basic", 5),
        ("example-hazard", 3),
        ("example-hazard", 5),
        ("example-neutral", 4),
        ("example-short", 3),
        ("example-silent", 4),
    ] {
        let config = Config::builtin_mission(id).unwrap();
        for seed in 0..12 {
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
        ("example-basic", 4),
        ("example-hazard", 4),
        ("example-neutral", 3),
    ] {
        let config = Config::builtin_mission(id).unwrap();
        for seed in 0..25 {
            walk(&config, players, seed, |g| {
                for p in 0..players {
                    let view = g.view(p);
                    let k = Knowledge::new(&view);
                    assert!(
                        k.consistent,
                        "{id} seed {seed}: the real state is consistent"
                    );
                    for (i, v) in k.vars.iter().enumerate() {
                        let truth = g.rows[v.player][v.slot].wire;
                        assert_ne!(
                            k.domains[i] & (1u128 << truth),
                            0,
                            "{id} seed {seed}: the true wire is in the domain"
                        );
                        assert_eq!(k.slot(v.player, v.slot), SlotKnowledge::Unknown(i));
                    }
                }
            });
        }
    }
}

#[test]
fn views_with_one_possible_fill_determinize_exactly() {
    // Seat 0 holds both copies of 1: the other seat must hold both 2s.
    let cfg = mission(r#"{"number:1": 2, "number:2": 2}"#, "");
    let g = WireCoop::new_with_deal(
        &cfg,
        &[vec!["number:1", "number:1"], vec!["number:2", "number:2"]],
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

/// Seat 0 holds both 1s; two 2s and two 3s are spread over seats 1 and 2.
fn spread_game() -> WireCoop {
    let cfg = mission(r#"{"number:1": 2, "number:2": 2, "number:3": 2}"#, "");
    WireCoop::new_with_deal(
        &cfg,
        &[
            vec!["number:1", "number:1"],
            vec!["number:2", "number:3"],
            vec!["number:2", "number:3"],
        ],
    )
    .unwrap()
}

#[test]
fn claims_narrow_the_fills() {
    let g = spread_game();
    let two = g.wires.iter().position(|t| t.key == "number:2").unwrap();
    let three = g.wires.iter().position(|t| t.key == "number:3").unwrap();
    let mut view = g.view(0);
    assert!(Knowledge::new(&view).claims.is_empty());
    // The log says seat 1 failed a guess naming a 3, so it holds a 3.
    view.log.push(Event::Guess {
        actor: 1,
        target: 0,
        slot: 0,
        wire: Some(three),
        hit: false,
    });
    let k = Knowledge::new(&view);
    assert_eq!(k.claims.len(), 1);
    let c = k.claims[0];
    assert_eq!((c.player, c.wire, c.need), (1, three, 1));
    let mut rng = Rng::seed_from_u64(5);
    let mut both_threes = 0;
    let n = 3000;
    for _ in 0..n {
        let d = WireCoop::determinize(&view, &mut rng);
        let row = [d.rows[1][0].wire, d.rows[1][1].wire];
        assert!(row.contains(&three), "seat 1 holds a 3: {row:?}");
        if row == [three, three] {
            both_threes += 1;
        } else {
            assert_eq!(row, [two, three]);
        }
    }
    // Dealing odds: weight 1/4 for (3,3 | 2,2) against 1 for (2,3 | 2,3).
    let frac = both_threes as f64 / n as f64;
    assert!((frac - 0.2).abs() < 0.03, "{frac}");
}

#[test]
fn sampling_follows_the_dealing_odds() {
    // Dealing labelled wires gives P(seat 1 = {2,2}) = P(seat 1 = {3,3}) = 1/6
    // and P(seat 1 = {2,3}) = 2/3.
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
        // The variables are seat 1's two wires, then seat 2's; the ids 1 and
        // 2 are the numbers 2 and 3.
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
