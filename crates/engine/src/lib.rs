//! Generic core for turn-based games with simultaneous actions and hidden
//! information.
//!
//! - A [`Game`] is a pure state machine: no I/O, all randomness comes from a
//!   seeded [`Rng`] owned by the state, so a game is fully reproduced by its
//!   seed and the list of joint actions.
//! - Every decision point names the players who must act ([`Game::to_act`]).
//!   Sequential games return one player, simultaneous phases return several:
//!   all of them choose, then [`Game::apply`] resolves the joint action.
//! - [`Game::view`] is what one player may know; agents (humans, bots, LLMs)
//!   only ever see views, through the single [`Agent`] interface.
//! - [`Game::determinize`] samples a full state consistent with a view, the
//!   hook used by information-set search (ISMCTS).

mod rng;

pub use rng::Rng;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::fmt::{Debug, Display};

/// Seat index, `0..num_players`.
pub type PlayerId = usize;

/// A turn-based game with simultaneous-action support and per-player views.
pub trait Game: Clone + Debug + Serialize + DeserializeOwned {
    /// Static setup options (variants, board sides, ...).
    type Config: Clone + Debug + Default;
    /// One player's move.
    type Action: Clone + Debug + PartialEq + Serialize + DeserializeOwned;
    /// Everything one player may know about the state.
    type View: Clone + Debug + PartialEq + Serialize + DeserializeOwned;
    /// Setup or illegal-action error.
    type Error: Debug + Display;

    /// Sets up a new game for `num_players` players from `seed`.
    fn new_game(config: &Self::Config, num_players: usize, seed: u64) -> Result<Self, Self::Error>;

    /// Number of seats.
    fn num_players(&self) -> usize;

    /// Players who must choose an action now, in increasing order. Empty if
    /// and only if the game is over.
    fn to_act(&self) -> Vec<PlayerId>;

    /// Legal actions of `player`. Empty if `player` does not act now.
    fn legal_actions(&self, player: PlayerId) -> Vec<Self::Action>;

    /// Applies one action per acting player: `joint` holds exactly one
    /// `(player, action)` pair for each player of [`Game::to_act`].
    fn apply(&mut self, joint: &[(PlayerId, Self::Action)]) -> Result<(), Self::Error>;

    /// What `player` may know (own hidden cards, public state, counts).
    fn view(&self, player: PlayerId) -> Self::View;

    /// True once the game has ended.
    fn is_over(&self) -> bool {
        self.to_act().is_empty()
    }

    /// Final (or current) score of every player, indexed by seat.
    fn scores(&self) -> Vec<i32>;

    /// Samples a complete state that is consistent with `view`: hidden
    /// information is filled at random from what the viewer cannot see.
    fn determinize(view: &Self::View, rng: &mut Rng) -> Self;
}

/// The one decision interface for every kind of player.
pub trait Agent<G: Game> {
    /// Picks one of `legal` (never empty) for the player who owns `view`.
    fn choose(&mut self, view: &G::View, legal: &[G::Action]) -> G::Action;
}

/// Picks a uniformly random legal action.
#[derive(Clone, Debug)]
pub struct RandomAgent {
    rng: Rng,
}

impl RandomAgent {
    pub fn new(seed: u64) -> Self {
        RandomAgent {
            rng: Rng::seed_from_u64(seed),
        }
    }
}

impl<G: Game> Agent<G> for RandomAgent {
    fn choose(&mut self, _view: &G::View, legal: &[G::Action]) -> G::Action {
        self.rng.choose(legal).expect("no legal action").clone()
    }
}

/// Error from [`play`].
#[derive(Debug)]
pub enum PlayError<E> {
    /// An acting player had no legal action.
    NoLegalAction { player: PlayerId },
    /// The agent returned an action that is not legal.
    IllegalChoice { player: PlayerId },
    /// The game rejected the joint action.
    Game(E),
    /// The game did not end within the step limit.
    TooLong,
}

impl<E: Display> Display for PlayError<E> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PlayError::NoLegalAction { player } => write!(f, "player {player} has no legal action"),
            PlayError::IllegalChoice { player } => {
                write!(f, "player {player} chose an illegal action")
            }
            PlayError::Game(e) => write!(f, "game error: {e}"),
            PlayError::TooLong => write!(f, "game did not end within the step limit"),
        }
    }
}

/// One recorded step of a traced game: the joint action applied at one
/// decision point.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TraceStep {
    /// Acting seats, in increasing order.
    pub seats: Vec<PlayerId>,
    /// Chosen action of each acting seat (same order as `seats`), as JSON.
    pub actions: Vec<serde_json::Value>,
    /// Optional human-readable description of the step.
    pub text: Option<String>,
}

/// Step-by-step record of a game.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Trace {
    pub steps: Vec<TraceStep>,
}

/// Optional describer of a step: gets the state *before* the joint action is
/// applied and the joint action itself.
pub type Describe<'a, G> = &'a dyn Fn(&G, &[(PlayerId, <G as Game>::Action)]) -> String;

fn run<G: Game>(
    game: &mut G,
    agents: &mut [Box<dyn Agent<G>>],
    max_steps: usize,
    mut trace: Option<&mut Trace>,
    describe: Option<Describe<'_, G>>,
) -> Result<Vec<i32>, PlayError<G::Error>> {
    assert_eq!(agents.len(), game.num_players(), "one agent per seat");
    for _ in 0..max_steps {
        let acting = game.to_act();
        if acting.is_empty() {
            return Ok(game.scores());
        }
        let mut joint = Vec::with_capacity(acting.len());
        for &p in &acting {
            let legal = game.legal_actions(p);
            if legal.is_empty() {
                return Err(PlayError::NoLegalAction { player: p });
            }
            let action = agents[p].choose(&game.view(p), &legal);
            if !legal.contains(&action) {
                return Err(PlayError::IllegalChoice { player: p });
            }
            joint.push((p, action));
        }
        if let Some(t) = trace.as_deref_mut() {
            t.steps.push(TraceStep {
                seats: joint.iter().map(|(p, _)| *p).collect(),
                actions: joint
                    .iter()
                    .map(|(_, a)| serde_json::to_value(a).unwrap_or(serde_json::Value::Null))
                    .collect(),
                text: describe.map(|d| d(game, &joint)),
            });
        }
        game.apply(&joint).map_err(PlayError::Game)?;
    }
    Err(PlayError::TooLong)
}

/// Plays `game` to the end with one agent per seat and returns the scores.
pub fn play<G: Game>(
    game: &mut G,
    agents: &mut [Box<dyn Agent<G>>],
    max_steps: usize,
) -> Result<Vec<i32>, PlayError<G::Error>> {
    run(game, agents, max_steps, None, None)
}

/// Like [`play`], but also records every step. The trace is returned even
/// when the game fails, so the steps leading to the error can be inspected.
pub fn play_traced<G: Game>(
    game: &mut G,
    agents: &mut [Box<dyn Agent<G>>],
    max_steps: usize,
    describe: Option<Describe<'_, G>>,
) -> (Result<Vec<i32>, PlayError<G::Error>>, Trace) {
    let mut trace = Trace::default();
    let result = run(game, agents, max_steps, Some(&mut trace), describe);
    (result, trace)
}
