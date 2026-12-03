//! A toy simultaneous game exercising the engine API: each round every
//! player secretly bids 1..=3; unique bids score their value.

use engine::{play, Agent, Game, PlayerId, RandomAgent, Rng};
use serde::{Deserialize, Serialize};
use std::fmt;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
struct Bids {
    n: usize,
    rounds_left: u8,
    scores: Vec<i32>,
    /// Hidden: a secret bonus per player, revealed only to its owner.
    bonus: Vec<i32>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct BidsView {
    player: PlayerId,
    rounds_left: u8,
    scores: Vec<i32>,
    my_bonus: i32,
}

#[derive(Debug)]
struct BidsError;

impl fmt::Display for BidsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "bad bid")
    }
}

impl Game for Bids {
    type Config = ();
    type Action = u8;
    type View = BidsView;
    type Error = BidsError;

    fn new_game(_: &(), n: usize, seed: u64) -> Result<Self, BidsError> {
        let mut rng = Rng::seed_from_u64(seed);
        Ok(Bids {
            n,
            rounds_left: 5,
            scores: vec![0; n],
            bonus: (0..n).map(|_| rng.below(10) as i32).collect(),
        })
    }

    fn num_players(&self) -> usize {
        self.n
    }

    fn to_act(&self) -> Vec<PlayerId> {
        if self.rounds_left == 0 {
            Vec::new()
        } else {
            (0..self.n).collect()
        }
    }

    fn legal_actions(&self, _p: PlayerId) -> Vec<u8> {
        if self.rounds_left == 0 {
            Vec::new()
        } else {
            vec![1, 2, 3]
        }
    }

    fn apply(&mut self, joint: &[(PlayerId, u8)]) -> Result<(), BidsError> {
        if joint.len() != self.n || joint.iter().any(|&(_, b)| !(1..=3).contains(&b)) {
            return Err(BidsError);
        }
        for &(p, b) in joint {
            if joint.iter().filter(|&&(_, o)| o == b).count() == 1 {
                self.scores[p] += b as i32;
            }
        }
        self.rounds_left -= 1;
        Ok(())
    }

    fn view(&self, player: PlayerId) -> BidsView {
        BidsView {
            player,
            rounds_left: self.rounds_left,
            scores: self.scores.clone(),
            my_bonus: self.bonus[player],
        }
    }

    fn scores(&self) -> Vec<i32> {
        self.scores
            .iter()
            .zip(&self.bonus)
            .map(|(s, b)| s + b)
            .collect()
    }

    fn determinize(view: &BidsView, rng: &mut Rng) -> Self {
        let n = view.scores.len();
        let bonus = (0..n)
            .map(|p| {
                if p == view.player {
                    view.my_bonus
                } else {
                    rng.below(10) as i32
                }
            })
            .collect();
        Bids {
            n,
            rounds_left: view.rounds_left,
            scores: view.scores.clone(),
            bonus,
        }
    }
}

/// Always bids the highest value.
struct Greedy;

impl Agent<Bids> for Greedy {
    fn choose(&mut self, _view: &BidsView, legal: &[u8]) -> u8 {
        *legal.iter().max().unwrap()
    }
}

#[test]
fn play_runs_simultaneous_rounds_to_the_end() {
    let mut g = Bids::new_game(&(), 3, 1).unwrap();
    let mut agents: Vec<Box<dyn Agent<Bids>>> = vec![
        Box::new(Greedy),
        Box::new(RandomAgent::new(1)),
        Box::new(RandomAgent::new(2)),
    ];
    let scores = play(&mut g, &mut agents, 100).unwrap();
    assert!(g.is_over());
    assert_eq!(scores, g.scores());
}

#[test]
fn determinize_keeps_what_the_viewer_knows() {
    let g = Bids::new_game(&(), 4, 9).unwrap();
    let mut rng = Rng::seed_from_u64(0);
    for p in 0..4 {
        let d = Bids::determinize(&g.view(p), &mut rng);
        assert_eq!(d.view(p), g.view(p));
    }
}

#[test]
fn illegal_choice_is_reported() {
    struct Cheater;
    impl Agent<Bids> for Cheater {
        fn choose(&mut self, _: &BidsView, _: &[u8]) -> u8 {
            9
        }
    }
    let mut g = Bids::new_game(&(), 3, 1).unwrap();
    let mut agents: Vec<Box<dyn Agent<Bids>>> =
        vec![Box::new(Cheater), Box::new(Greedy), Box::new(Greedy)];
    assert!(matches!(
        play(&mut g, &mut agents, 100),
        Err(engine::PlayError::IllegalChoice { player: 0 })
    ));
}
