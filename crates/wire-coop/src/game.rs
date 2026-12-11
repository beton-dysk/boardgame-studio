//! Rules of Wire Co-op: a cooperative wire-cutting deduction game for 2-5
//! players (the ranges come from the mission data).
//!
//! # Stands
//!
//! The wires sit on **stands**: face-down rows, each sorted ascending by the
//! sort position of the wire type, so a wire's place in a stand leaks
//! information. There are always four stands (five with five players), dealt
//! round the table in seat order starting with the captain (seat 0):
//!
//! | players | stands per seat                                  |
//! |---------|--------------------------------------------------|
//! | 2       | seat 0: stands 0 and 2, seat 1: stands 1 and 3   |
//! | 3       | seat 0: stands 0 and 3, seats 1 and 2: one each  |
//! | 4       | one stand each                                   |
//! | 5       | one stand each (five stands)                     |
//!
//! Every pointing targets a single stand (`SlotRef::stand`, not a seat), and
//! nobody may point at their own stands. A player takes ONE main action per
//! turn and may use any wire on any of their stands.
//!
//! # Setup marks and the token pool
//!
//! Before the first turn each player in seat order, starting with the
//! captain, marks one of their own wires with a public info token that shows
//! its value (one mark per player, whatever the number of stands). Special
//! wires (no value) cannot be marked. A mission may switch the marks off
//! (`rules.setup_marks`).
//!
//! There are two tokens per value for the **whole game**, and every token
//! placement draws from that one pool: setup marks, the token a failed guess
//! puts on the pointed-at wire, announcements and the wires that start face
//! up. A token on a cut wire stays on the table, it is not returned. When
//! the pool of a value is empty no token is placed: a setup mark of that
//! value is illegal, and a failed guess at a wire of that value leaves it
//! face down. That absence is public (the pool is in every view), so the
//! table learns that the wire's value is one whose pool is empty. Wires
//! without a value take no token from the pool.
//!
//! # Mark slots
//!
//! Every wire position of a stand has a **mark slot** in front of it. A token
//! ([`Mark`]) put on a wire sits in that slot for the rest of the game: it
//! stays after the wire is cut, and the owner sees it too. The shown value is
//! stored apart from the wire (`Mark::value`); it equals the wire's type unless
//! the mission rule `mark_value` is `adjacent`, which lets a *setup* mark show
//! the value one below or above ([`Action::MarkAs`]). Such a token is not
//! `exact`, so the others learn only that the wire is within one of the shown
//! value, and their view hides the wire. The mark travels with its wire when
//! `swap_wires` sorts a stand again. A wire with a token is not a target of
//! the information cards (it is not face down any more).
//!
//! # Equipment unlocks and the progress track
//!
//! A shared equipment card may have an `unlock` condition (for example two cut
//! wires of value 1). A locked card is neither legal to use nor does it work
//! passively. The view lists lock state and progress per card
//! ([`EquipmentStatus`]), the cut count of every value and the special wires
//! with their sort positions ([`Track`]), and which helper cards are used
//! ([`HelperCard`]).
//!
//! # Turns
//!
//! On a turn the active player does one **main action**:
//!
//! - **guess**: points at one uncut wire on a stand of another player and at
//!   one of their *own* uncut wires (stand and index), which names its type.
//!   If the pointed-at wire has that type, both wires are cut. If not, the
//!   shared failure counter advances and the pointed-at wire gets a public
//!   info token showing its true type (revealing a wire that ends the game
//!   loses at once). Naming the own wire up front means a hit cuts exactly
//!   that wire and nobody can read anything into the timing of the choice,
//! - **solo cut**: cuts every remaining uncut copy of a type, when the actor
//!   holds all of them,
//! - **double guess** (equipment): a guess that names two own wires of
//!   different types; the own wire whose type matched is cut,
//! - **double detector** (helper card, once per player): points at two uncut
//!   wires on one stand of another player and at one own wire; a hit if
//!   either target has the own wire's type.
//!
//! Before the main action the active player may take any number of **free
//! actions**, which do not end the turn: announce one of their own wires
//! (mission rule `communication`) and use equipment (`peek`, `reveal_parity`,
//! `compare`, `swap_wires`; `absorb_failure` works by itself).
//!
//! The team wins when every wire that must be cut is cut and loses when the
//! failure counter reaches the mission limit, a game-ending wire is revealed,
//! the mission's turn limit runs out, or nobody can act any more.
//!
//! # Goals
//!
//! A mission may set a [`Goal`] (`rules.goal`) that replaces the win
//! condition: hunting the game-ending wires (with the extra main action
//! [`Action::Declare`]), a streak of consecutive values, emptying the stands
//! of one seat (`vip`, `core`), avoiding mined values, or collecting pairs.
//! Everything about the goal is public.
//!
//! # Turn rules and events
//!
//! A mission may also change how turns work (`rules.value_die`, `bet`, `fuse`,
//! `bomb_in_hand`) and draw random abilities (`rules.events`). All are off by
//! default; see [`modules`] and the README.

use crate::data::{
    add_hazards, resolve_sequence, resolve_wires, Ability, DataError, Effect, Equipment, EventsDef,
    GoalDef, Helper, HelperEffect, HelperSet, MarkValue, Mission, MissionSet, Registry, Toggles,
    Unlock, WireType, DEFAULT_MISSION,
};
use crate::knowledge::{Knowledge, SlotKnowledge};
use engine::{Game, PlayerId, Rng};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::sync::Arc;

pub mod modules;
pub use modules::{DieRoll, ModuleState, Trigger};
mod apply;
mod checks;
mod config;
mod setup;
mod types;
mod view;
pub use config::*;
pub use types::*;
pub use view::*;
pub(crate) use setup::is_mined;
use setup::{numbered_values, stands_of};


/// Index into the table of wire types of the mission (sorted by position).
pub type WireId = usize;

/// Index of a stand.
pub type StandId = usize;

/// Info tokens per value for the whole game (one pool for every placement).
pub const TOKENS_PER_VALUE: u32 = 2;

/// Number of stands for `players` seats: always four, five with five players.
pub fn stand_count(players: usize) -> usize {
    players.max(4)
}

/// The seat that holds each stand: the stands are dealt round the table
/// starting with the captain (seat 0).
pub fn stand_owners(players: usize) -> Vec<PlayerId> {
    (0..stand_count(players)).map(|s| s % players).collect()
}


impl Game for WireCoop {
    type Config = Config;
    type Action = Action;
    type View = View;
    type Error = WireError;

    fn new_game(config: &Config, num_players: usize, seed: u64) -> Result<Self, WireError> {
        let setup = Self::setup(config, num_players)?;
        // A random deal gives every stand a wire.
        let wires: usize = setup.wires.iter().map(|t| t.copies as usize).sum();
        if wires < setup.owners.len() {
            return Err(WireError::TooFewWires {
                wires,
                stands: setup.owners.len(),
            });
        }
        let mut deck: Vec<WireId> = Vec::new();
        for (id, t) in setup.wires.iter().enumerate() {
            deck.extend(std::iter::repeat_n(id, t.copies as usize));
        }
        let mut rng = Rng::seed_from_u64(seed);
        rng.shuffle(&mut deck);
        let stand_total = setup.owners.len();
        let mut stands = vec![Vec::new(); stand_total];
        for (i, wire) in deck.into_iter().enumerate() {
            stands[i % stand_total].push(wire);
        }
        let first = rng.below(num_players);
        let mut cards: Vec<usize> = (0..setup.helpers.len()).collect();
        rng.shuffle(&mut cards);
        let helper_of = (0..num_players)
            .map(|p| cards.get(p % cards.len().max(1)).copied().unwrap_or(0))
            .collect();
        let mut game = Self::from_stands(config, setup, stands, first, helper_of);
        let face_up = config.mission.setup.face_up_start as usize;
        if face_up > 0 {
            for st in 0..game.stands.len() {
                let mut order: Vec<usize> = (0..game.stands[st].len()).collect();
                rng.shuffle(&mut order);
                // Face-up wires take their tokens from the pool too.
                let mut placed = 0;
                for i in order {
                    if placed == face_up {
                        break;
                    }
                    if game.place_token(SlotRef { stand: st, slot: i }) {
                        placed += 1;
                    }
                }
            }
        }
        // Last, so a mission without a goal draws the same numbers as before.
        game.init_goal(config.mission.rules.goal.as_ref(), Some(&mut rng));
        if game.rules.uses_chance() {
            game.chance = Some(rng.fork());
        }
        game.begin();
        Ok(game)
    }

    fn num_players(&self) -> usize {
        self.players
    }

    fn to_act(&self) -> Vec<PlayerId> {
        if self.outcome.is_some() {
            Vec::new()
        } else {
            vec![self.active]
        }
    }

    fn legal_actions(&self, player: PlayerId) -> Vec<Action> {
        if self.outcome.is_some() || player != self.active {
            return Vec::new();
        }
        if self.marking {
            let mut marks = Vec::new();
            for own in self.markable_wires(player) {
                let wire = self.wire_at(own);
                for shown in self.mark_choices(player, own) {
                    marks.push(if shown == wire {
                        Action::Mark { own }
                    } else {
                        Action::MarkAs { own, shown }
                    });
                }
            }
            return marks;
        }
        let mask = self.turn_mask();
        let armed = self.modules.bomb == Some(player);
        let mut actions: Vec<Action> = self
            .solo_cuts(player, mask)
            .into_iter()
            .map(|wire| Action::SoloCut { wire })
            .collect();
        let own = self.own_wires(player, mask);
        // Uncut wires on the stands of the others.
        let mut targets: Vec<SlotRef> = Vec::new();
        for (stand, row) in self.stands.iter().enumerate() {
            if self.owners[stand] == player {
                continue;
            }
            for (slot, s) in row.iter().enumerate() {
                if s.state != SlotState::Cut {
                    targets.push(SlotRef { stand, slot });
                }
            }
        }
        if armed {
            targets.clear();
        }
        if matches!(self.rules.goal, Some(Goal::RedHunt { .. })) {
            actions.extend(targets.iter().map(|&target| Action::Declare { target }));
        }
        targets.retain(|t| self.pair_cut_allowed(player, t.stand));
        for &target in &targets {
            for &o in &own {
                actions.push(Action::Guess { target, own: o });
            }
        }
        // Double guesses.
        for (card, eq) in self.equipment.iter().enumerate() {
            if self.uses_left[card] == 0
                || !matches!(eq.effect, Effect::DoubleGuess {})
                || !self.is_unlocked(card)
                || self.modules.die.is_some()
            {
                continue;
            }
            for &target in &targets {
                for (i, &o) in own.iter().enumerate() {
                    for &other in &own[i + 1..] {
                        if self.wire_at(o) != self.wire_at(other) {
                            actions.push(Action::DoubleGuess {
                                card,
                                target,
                                own: o,
                                other,
                            });
                        }
                    }
                }
            }
        }
        // The double detector of the helper card.
        if matches!(
            self.helper_ready(player),
            Some(HelperEffect::DoubleDetector {})
        ) {
            for (i, &a) in targets.iter().enumerate() {
                for &b in &targets[i + 1..] {
                    if a.stand != b.stand {
                        break; // `targets` is ordered by stand
                    }
                    for &o in &own {
                        actions.push(Action::DoubleDetector { a, b, own: o });
                    }
                }
            }
        }
        // Free actions.
        if self.rules.communication && !self.announced[player] {
            for stand in self.stands_of(player) {
                for (slot, s) in self.stands[stand].iter().enumerate() {
                    if s.state == SlotState::Hidden {
                        actions.push(Action::Announce {
                            own: SlotRef { stand, slot },
                        });
                    }
                }
            }
        }
        let hidden = self.hidden_refs();
        let unknown: Vec<SlotRef> = hidden
            .iter()
            .copied()
            .filter(|r| self.owners[r.stand] != player && !self.peeked(player, *r))
            .collect();
        for (card, eq) in self.equipment.iter().enumerate() {
            if self.uses_left[card] == 0 || !self.is_unlocked(card) {
                continue;
            }
            match eq.effect {
                Effect::RevealParity { .. } => {
                    for &target in &unknown {
                        actions.push(Action::RevealParity { card, target });
                    }
                }
                Effect::Peek {} => {
                    for &target in &unknown {
                        actions.push(Action::Peek { card, target });
                    }
                }
                Effect::Compare { .. } => {
                    for (i, &a) in hidden.iter().enumerate() {
                        for &b in &hidden[i + 1..] {
                            if self.owners[a.stand] != player || self.owners[b.stand] != player {
                                actions.push(Action::Compare { card, a, b });
                            }
                        }
                    }
                }
                Effect::SwapWires {} => {
                    for (i, &a) in hidden.iter().enumerate() {
                        for &b in &hidden[i + 1..] {
                            if self.owners[a.stand] != self.owners[b.stand] {
                                actions.push(Action::SwapWires { card, a, b });
                            }
                        }
                    }
                }
                Effect::DoubleGuess {} | Effect::AbsorbFailure {} => {}
            }
        }
        self.module_actions(player, &targets, &own, &mut actions);
        actions
    }

    fn apply(&mut self, joint: &[(PlayerId, Action)]) -> Result<(), WireError> {
        if self.outcome.is_some() {
            return Err(WireError::GameOver);
        }
        let [(player, action)] = joint else {
            return Err(WireError::NotYourTurn);
        };
        let player = *player;
        if player != self.active {
            return Err(WireError::NotYourTurn);
        }
        self.check(player, action)?;
        let action = *action;
        match action {
            Action::Mark { own } => {
                let shown = self.wire_at(own);
                self.apply_mark(player, own, shown);
                return Ok(());
            }
            Action::MarkAs { own, shown } => {
                self.apply_mark(player, own, shown);
                return Ok(());
            }
            _ => {}
        }
        let closed = self.closed_values();
        if action.is_free() {
            self.apply_free(player, action);
            self.draw_closed(player, closed);
            // The turn goes on, unless the action left the actor stuck.
            self.settle_active(player);
            if self.active != player {
                self.end_round(player);
            }
            return Ok(());
        }
        if action == Action::Pass {
            self.pass(player);
            return Ok(());
        }
        let bet = matches!(action, Action::BetGuess { .. });
        let die = self.modules.die.is_some();
        // Whether the move cut what it pointed at.
        let hit = match action {
            Action::Guess { target, own } | Action::BetGuess { target, own } => {
                let named = self.wire_at(own);
                let actual = self.wire_at(target);
                if bet {
                    self.log.push(Event::Bet { actor: player });
                }
                if self.detonate(player, &[target]) {
                    self.note_miss();
                    false
                } else if actual == named {
                    self.note_cut(named);
                    self.cut(target);
                    self.cut(own);
                    self.log.push(Event::Guess {
                        actor: player,
                        target,
                        own: Some(own),
                        wire: Some(named),
                        hit: true,
                        no_token: false,
                    });
                    true
                } else {
                    self.log.push(Event::Guess {
                        actor: player,
                        target,
                        own: Some(own),
                        // The value of a die turn is public anyway.
                        wire: (self.toggles.public_claims || die).then_some(named),
                        hit: false,
                        no_token: !die && self.token_blocked(target),
                    });
                    self.miss(target, actual);
                    self.note_miss();
                    false
                }
            }
            Action::DoubleGuess {
                card,
                target,
                own,
                other,
            } => {
                self.uses_left[card] -= 1;
                let (named, named_other) = (self.wire_at(own), self.wire_at(other));
                let actual = self.wire_at(target);
                if self.detonate(player, &[target]) {
                    self.note_miss();
                    false
                } else if actual == named || actual == named_other {
                    self.note_cut(actual);
                    self.cut(target);
                    self.cut(if actual == named { own } else { other });
                    self.log.push(Event::DoubleGuess {
                        actor: player,
                        target,
                        own: [Some(own), Some(other)],
                        wires: Some([named, named_other]),
                        hit: true,
                        cut: Some(actual),
                        no_token: false,
                    });
                    true
                } else {
                    self.log.push(Event::DoubleGuess {
                        actor: player,
                        target,
                        own: [Some(own), Some(other)],
                        wires: self.toggles.public_claims.then_some([named, named_other]),
                        hit: false,
                        cut: None,
                        no_token: self.token_blocked(target),
                    });
                    self.miss(target, actual);
                    self.note_miss();
                    false
                }
            }
            Action::DoubleDetector { a, b, own } => {
                self.helper_used[player] = true;
                let named = self.wire_at(own);
                let cut = [a, b]
                    .into_iter()
                    .filter(|&r| self.wire_at(r) == named)
                    .min_by_key(|r| r.slot);
                let mined = self.detonate(player, &[a, b]);
                match cut {
                    _ if mined => {
                        self.note_miss();
                        false
                    }
                    Some(hit) => {
                        self.note_cut(named);
                        self.cut(hit);
                        self.cut(own);
                        self.log.push(Event::DoubleDetector {
                            actor: player,
                            a,
                            b,
                            own: Some(own),
                            wire: Some(named),
                            hit: true,
                            cut: Some(hit),
                            no_token: false,
                        });
                        true
                    }
                    None => {
                        self.log.push(Event::DoubleDetector {
                            actor: player,
                            a,
                            b,
                            own: Some(own),
                            wire: (self.toggles.public_claims || die).then_some(named),
                            hit: false,
                            cut: None,
                            no_token: !die && self.token_blocked(a),
                        });
                        self.miss(a, self.wire_at(a));
                        self.note_miss();
                        false
                    }
                }
            }
            Action::Declare { target } => self.declare(player, target),
            Action::SoloCut { wire } => {
                self.note_cut(wire);
                let mut count = 0;
                for stand in self.stands_of(player) {
                    for s in self.stands[stand].iter_mut() {
                        if s.wire == wire && s.state != SlotState::Cut {
                            s.state = SlotState::Cut;
                            count += 1;
                        }
                    }
                }
                self.log.push(Event::SoloCut {
                    actor: player,
                    wire,
                    count,
                });
                true
            }
            _ => unreachable!("passes, free actions and marks are handled above"),
        };
        self.resolve(player, hit, bet, closed);
        self.turn += 1;
        self.end_turn(player);
        Ok(())
    }

    fn view(&self, player: PlayerId) -> View {
        let stands = self
            .stands
            .iter()
            .enumerate()
            .map(|(st, row)| {
                row.iter()
                    .enumerate()
                    .map(|(i, s)| SlotView {
                        state: s.state,
                        // A token that may not show the true type (setup
                        // marks under `adjacent`) does not reveal the wire.
                        wire: (self.owners[st] == player
                            || s.state == SlotState::Cut
                            || (s.state == SlotState::Marked && s.mark.is_none_or(|m| m.exact))
                            || self.peeked(player, SlotRef { stand: st, slot: i }))
                        .then_some(s.wire),
                        mark: s.mark,
                        not_values: s.not_values,
                    })
                    .collect()
            })
            .collect();
        View {
            player,
            mission: self.mission.clone(),
            wires: Arc::clone(&self.wires),
            failure_limit: self.failure_limit,
            failures: self.failures,
            toggles: self.toggles,
            rules: self.rules.clone(),
            equipment: Arc::clone(&self.equipment),
            uses_left: self.uses_left.clone(),
            equipment_status: (0..self.equipment.len())
                .map(|c| self.equipment_status(c))
                .collect(),
            helpers: Arc::clone(&self.helpers),
            helper_of: self.helper_of.clone(),
            helper_used: self.helper_used.clone(),
            helper_cards: self.helper_cards(),
            track: self.track(),
            players: self.players,
            owners: self.owners.clone(),
            announced: self.announced.clone(),
            tokens_left: self.tokens_left.clone(),
            marking: self.marking,
            start: self.start,
            active: self.outcome.is_none().then_some(self.active),
            turn: self.turn,
            outcome: self.outcome,
            stands,
            log: self.log.iter().map(|e| e.redacted_for(player)).collect(),
            streak: self.streak,
            modules: self.modules.clone(),
        }
    }

    fn scores(&self) -> Vec<i32> {
        let score = i32::from(self.outcome == Some(Outcome::Won));
        vec![score; self.players]
    }

    fn determinize(view: &View, rng: &mut Rng) -> Self {
        let knowledge = Knowledge::new(view);
        let fill = knowledge.sample_or_best_effort(rng);
        let mut peeks = Vec::new();
        let mut stands: Vec<Vec<Slot>> = Vec::new();
        for (st, row) in view.stands.iter().enumerate() {
            let mut out = Vec::new();
            for (i, s) in row.iter().enumerate() {
                let at = SlotRef { stand: st, slot: i };
                let wire = match knowledge.slot(st, i) {
                    SlotKnowledge::Known(w) => {
                        // A face-down wire of another seat that the view
                        // shows: a peek.
                        // A face-down wire, or one whose token may be off
                        // (a seat remembers a stand it swapped away).
                        let covered = s.state == SlotState::Hidden
                            || s.mark
                                .is_some_and(|m| !m.exact && s.state != SlotState::Cut);
                        if s.wire.is_some() && view.owners[st] != view.player && covered {
                            peeks.push(Peek {
                                viewer: view.player,
                                target: at,
                            });
                        }
                        w
                    }
                    SlotKnowledge::Unknown(v) => fill[v],
                };
                out.push(Slot {
                    wire,
                    state: s.state,
                    mark: s.mark,
                    not_values: s.not_values,
                });
            }
            stands.push(out);
        }
        WireCoop {
            mission: view.mission.clone(),
            wires: Arc::clone(&view.wires),
            failure_limit: view.failure_limit,
            toggles: view.toggles,
            rules: view.rules.clone(),
            equipment: Arc::clone(&view.equipment),
            uses_left: view.uses_left.clone(),
            helpers: Arc::clone(&view.helpers),
            helper_of: view.helper_of.clone(),
            helper_used: view.helper_used.clone(),
            players: view.players,
            owners: view.owners.clone(),
            announced: view.announced.clone(),
            peeks,
            stands,
            tokens_left: view.tokens_left.clone(),
            marking: view.marking,
            start: view.start,
            failures: view.failures,
            active: view.active.unwrap_or(view.player),
            turn: view.turn,
            outcome: view.outcome,
            log: view.log.clone(),
            streak: view.streak,
            modules: view.modules.clone(),
            chance: view.rules.uses_chance().then(|| rng.fork()),
        }
    }
}
