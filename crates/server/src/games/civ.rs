//! `civ-draft` adapter: simultaneous steps, bots answer at once.
//!
//! The wire format is the original one (`docs/protocol.md`): `state` with
//! `view`, `legal`, `waiting`, `chosen`, and `game_over` with score
//! breakdowns.

use super::Match;
use crate::protocol::{ErrorCode, LegalMove, Move, ServerMsg, Sides, StateMsg};
use crate::room::RoomError;
use civ_draft::game::{MAX_PLAYERS, MIN_PLAYERS};
use civ_draft::{Action, CivDraft, Config, HeuristicAgent};
use engine::{Agent, Game, PlayerId};
use serde_json::Value;
use std::any::Any;

/// Seats of a civ-draft room: `(min, max)`.
pub fn player_range() -> (usize, usize) {
    (MIN_PLAYERS, MAX_PLAYERS)
}

#[derive(Debug)]
pub struct CivMatch {
    game: CivDraft,
    /// Choices of the current step, by seat.
    pending: Vec<Option<Action>>,
    bots: Vec<Option<HeuristicAgent>>,
    step: u64,
}

impl CivMatch {
    pub fn new(sides: Sides, bots: &[bool], seed: u64) -> Result<Self, RoomError> {
        let config = Config {
            sides: sides.into(),
        };
        let game = CivDraft::new_game(&config, bots.len(), seed)
            .map_err(|e| RoomError::new(ErrorCode::BadRequest, e.to_string()))?;
        let agents = bots
            .iter()
            .enumerate()
            .map(|(i, &is_bot)| {
                is_bot.then(|| HeuristicAgent::new(seed.wrapping_add(1 + i as u64)))
            })
            .collect();
        let mut m = CivMatch {
            game,
            pending: vec![None; bots.len()],
            bots: agents,
            step: 0,
        };
        m.run_bots();
        Ok(m)
    }

    /// The authoritative game state (tests and tools).
    pub fn game(&self) -> &CivDraft {
        &self.game
    }

    /// Lets the bots choose and resolves every step in which all acting
    /// seats have chosen.
    fn run_bots(&mut self) {
        loop {
            let acting = self.game.to_act();
            if acting.is_empty() {
                return;
            }
            for &p in &acting {
                if self.pending[p].is_none() {
                    if let Some(bot) = self.bots[p].as_mut() {
                        let legal = self.game.legal_actions(p);
                        self.pending[p] = Some(bot.choose(&self.game.view(p), &legal));
                    }
                }
            }
            if acting.iter().any(|&p| self.pending[p].is_none()) {
                return;
            }
            let joint: Vec<(PlayerId, Action)> = acting
                .iter()
                .map(|&p| (p, self.pending[p].take().expect("chosen")))
                .collect();
            self.game
                .apply(&joint)
                .expect("every pending action was checked as legal");
            self.step += 1;
        }
    }

    /// The state message for one seat, built from that seat's view only.
    pub fn state_for(&self, seat: PlayerId) -> StateMsg {
        let game = &self.game;
        StateMsg {
            step: self.step,
            view: game.view(seat),
            legal: game
                .legal_actions(seat)
                .into_iter()
                .map(|a| LegalMove::new(game, seat, a))
                .collect(),
            waiting: game
                .to_act()
                .into_iter()
                .filter(|&p| self.pending[p].is_none())
                .collect(),
            chosen: self.pending[seat].map(Move::from),
        }
    }

    fn game_over_msg(&self) -> Option<ServerMsg> {
        if !self.game.is_over() {
            return None;
        }
        let scores = self.game.score_breakdown();
        let best = scores.iter().map(|s| s.total).max().unwrap_or(0);
        let winners = (0..scores.len())
            .filter(|&p| scores[p].total == best)
            .collect();
        Some(ServerMsg::GameOver { scores, winners })
    }
}

impl Match for CivMatch {
    fn to_act(&self) -> Vec<PlayerId> {
        self.game.to_act()
    }

    /// Records the move of `seat` for the current step (it may be changed
    /// until the step resolves), then resolves the step once every acting
    /// seat has chosen.
    fn act(&mut self, seat: PlayerId, mv: &Value) -> Result<(), RoomError> {
        let mv: Move = serde_json::from_value(mv.clone())
            .map_err(|e| RoomError::new(ErrorCode::BadRequest, e.to_string()))?;
        let action = Action::from(mv);
        if !self.game.legal_actions(seat).contains(&action) {
            return Err(RoomError::new(ErrorCode::IllegalMove, "illegal move"));
        }
        self.pending[seat] = Some(action);
        self.run_bots();
        Ok(())
    }

    fn has_bot_work(&self) -> bool {
        false
    }

    fn bot_move(&mut self) {}

    fn messages(&self, seat: PlayerId) -> Vec<Value> {
        let mut out = vec![serde_json::to_value(ServerMsg::State(self.state_for(seat)))
            .expect("serializable state")];
        if let Some(over) = self.game_over_msg() {
            out.push(serde_json::to_value(over).expect("serializable message"));
        }
        out
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}
