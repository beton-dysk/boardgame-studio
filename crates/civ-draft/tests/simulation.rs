//! Seeded full games with random legal agents.

use civ_draft::{CivDraft, Config, SidePolicy};
use engine::{play, Agent, Game, RandomAgent, Rng};

const SEEDS: u64 = 1000;
const MAX_STEPS: usize = 1000;

fn agents(n: usize, seed: u64) -> Vec<Box<dyn Agent<CivDraft>>> {
    (0..n)
        .map(|p| {
            Box::new(RandomAgent::new(seed.wrapping_mul(1_000_003) + p as u64))
                as Box<dyn Agent<CivDraft>>
        })
        .collect()
}

fn total_cards(g: &CivDraft) -> usize {
    g.players
        .iter()
        .map(|p| p.hand.len() + p.built.len())
        .sum::<usize>()
        + g.discard.len()
        + g.buried.len()
}

#[test]
fn random_games_complete_for_every_player_count() {
    for n in 3..=7 {
        for seed in 0..SEEDS {
            let config = Config {
                sides: [SidePolicy::A, SidePolicy::B, SidePolicy::Random][seed as usize % 3],
            };
            let mut g = CivDraft::new_game(&config, n, seed).unwrap();
            let scores = play(&mut g, &mut agents(n, seed), MAX_STEPS)
                .unwrap_or_else(|e| panic!("{n} players, seed {seed}: {e}"));
            assert!(g.is_over());
            assert_eq!(scores.len(), n);
            assert_eq!(
                total_cards(&g),
                3 * 7 * n,
                "every dealt card is accounted for"
            );
            assert!(g.players.iter().all(|p| p.coins >= 0));
            let stages: usize = g.players.iter().map(|p| p.stages_built as usize).sum();
            assert_eq!(g.buried.len(), stages);
        }
    }
}

#[test]
fn same_seed_same_game() {
    for n in 3..=7 {
        let run = || {
            let mut g = CivDraft::new_game(&Config::default(), n, 99).unwrap();
            play(&mut g, &mut agents(n, 99), MAX_STEPS).unwrap();
            serde_json::to_string(&g).unwrap()
        };
        assert_eq!(run(), run());
    }
}

#[test]
fn state_round_trips_through_json() {
    let mut g = CivDraft::new_game(&Config::default(), 5, 3).unwrap();
    let mut rng = Rng::seed_from_u64(3);
    for _ in 0..10 {
        let joint: Vec<_> = g
            .to_act()
            .into_iter()
            .map(|p| (p, *rng.choose(&g.legal_actions(p)).unwrap()))
            .collect();
        g.apply(&joint).unwrap();
    }
    let json = serde_json::to_string(&g).unwrap();
    let back: CivDraft = serde_json::from_str(&json).unwrap();
    assert_eq!(back, g);
    let view = serde_json::to_string(&g.view(0)).unwrap();
    assert!(view.contains("\"hand\""));
}

#[test]
fn determinized_states_match_the_view() {
    for n in 3..=7 {
        for seed in 0..20u64 {
            let mut g = CivDraft::new_game(&Config::default(), n, seed).unwrap();
            let mut rng = Rng::seed_from_u64(seed);
            while !g.is_over() {
                for p in 0..n {
                    let view = g.view(p);
                    let d = CivDraft::determinize(&view, &mut rng);
                    assert_eq!(d.view(p), view, "{n} players, seed {seed}");
                    assert_eq!(d.legal_actions(p), g.legal_actions(p));
                    assert_eq!(total_cards(&d), total_cards(&g));
                    if seed % 5 == 0 {
                        // A sampled world can be played to the end.
                        let mut d = d;
                        play(&mut d, &mut agents(n, seed), MAX_STEPS).unwrap();
                    }
                }
                let joint: Vec<_> = g
                    .to_act()
                    .into_iter()
                    .map(|p| (p, *rng.choose(&g.legal_actions(p)).unwrap()))
                    .collect();
                g.apply(&joint).unwrap();
            }
        }
    }
}

#[test]
fn hidden_hands_are_not_in_views() {
    let g = CivDraft::new_game(&Config::default(), 4, 5).unwrap();
    let view = g.view(0);
    assert_eq!(view.hand, g.players[0].hand);
    assert!(view.players.iter().all(|p| p.hand_size == 7));
    assert!(view.discard.is_none());
    let json = serde_json::to_string(&view).unwrap();
    assert!(!json.contains("\"buried\""));
}
