//! Optional turn rules and events of a mission; all are off by default.
//!
//! - **`value_die`**: a turn is a 2d6 roll. The value is offered to the seats
//!   in order from the captain; a seat takes it by cutting that value
//!   (guess, solo cut, double detector) or passes. Nobody: a life is lost. A
//!   hit restores all lives; a miss costs a life and leaves a public `not X`
//!   mark in place of the info token. A value with nothing left to cut becomes
//!   the next lower one, else the highest. When no number is left, turns are
//!   normal.
//! - **`bet`**: [`Action::BetGuess`] doubles a guess: a hit gives a life back,
//!   a miss costs one more.
//! - **`fuse`**: a round (the turn order passes the first seat again) without
//!   a cut costs a life.
//! - **`bomb_in_hand`**: the holder of the bomb may solo-cut or pass, not
//!   guess; the bomb moves to the next seat after every cut.
//! - **`events`**: closing a value or missing draws an [`Ability`].
//!
//! Lives are `failure_limit - failures`; they never exceed the limit.

use super::*;

/// The roll on the table (`value_die`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DieRoll {
    pub dice: [u32; 2],
    /// The value to cut: the sum, or its stand-in when none is left.
    pub value: u32,
}

/// What draws an ability.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Trigger {
    ValueClosed,
    Miss,
}

/// Public state of the turn rules and events.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModuleState {
    /// The roll being offered (absent in a normal turn).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub die: Option<DieRoll>,
    /// The seat that holds the bomb.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bomb: Option<PlayerId>,
    /// `fuse`: something was cut in this round.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub round_cut: bool,
    /// Free guesses each seat holds (empty until one is drawn).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub free_guesses: Vec<u32>,
    /// Free tokens each seat holds (empty until one is drawn).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub free_tokens: Vec<u32>,
    /// Per stand its places in sorted order, once wires have changed places
    /// (empty: every stand is sorted as it lies).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub order: Vec<Vec<usize>>,
}

impl ModuleState {
    pub(super) fn new(rules: &Rules) -> ModuleState {
        ModuleState {
            bomb: rules.bomb_in_hand.then_some(0),
            ..ModuleState::default()
        }
    }

    pub fn is_default(&self) -> bool {
        *self == ModuleState::default()
    }

    pub fn free_guesses_of(&self, player: PlayerId) -> u32 {
        self.free_guesses.get(player).copied().unwrap_or(0)
    }

    pub fn free_tokens_of(&self, player: PlayerId) -> u32 {
        self.free_tokens.get(player).copied().unwrap_or(0)
    }

    /// The place on `stand` (of `len` wires) that is `rank`-th in sorted
    /// order.
    pub fn sorted_slot(&self, stand: StandId, rank: usize) -> usize {
        self.order.get(stand).map_or(rank, |o| o[rank])
    }
}

impl WireCoop {
    /// The types a turn may name: the nameable ones, of the die's value only
    /// while a die is on the table.
    pub(super) fn turn_mask(&self) -> u128 {
        let mask = self.nameable_mask();
        match self.modules.die {
            None => mask,
            Some(die) => (0..self.wires.len())
                .filter(|&w| self.wires[w].value == Some(die.value))
                .fold(0, |m, w| m | (mask & (1u128 << w))),
        }
    }

    /// The value a roll picks: the sum if it can still be cut, else the next
    /// lower such value, else the highest. `None` when no number is left.
    pub fn die_value(&self, dice: [u32; 2]) -> Option<u32> {
        let mask = self.nameable_mask();
        let open: Vec<u32> = (0..self.wires.len())
            .filter(|&w| mask & (1 << w) != 0 && self.remaining(w) > 0)
            .filter_map(|w| self.wires[w].value)
            .collect();
        let sum = dice[0] + dice[1];
        open.iter()
            .copied()
            .filter(|&v| v <= sum)
            .max()
            .or_else(|| open.iter().copied().max())
    }

    /// The first seat from `from` on (without wrapping) that holds a wire.
    fn next_offer(&self, from: PlayerId) -> Option<PlayerId> {
        (from..self.players).find(|&p| self.uncut_where(|q| q == p) > 0)
    }

    /// Rolls for a new turn. False when the turn is a normal one.
    fn roll(&mut self) -> bool {
        self.modules.die = None;
        if self.die_value([1, 1]).is_none() {
            return false;
        }
        let Some(rng) = self.chance.as_mut() else {
            return false;
        };
        let dice = [rng.below(6) as u32 + 1, rng.below(6) as u32 + 1];
        let (Some(value), Some(first)) = (self.die_value(dice), self.next_offer(0)) else {
            return false;
        };
        self.modules.die = Some(DieRoll { dice, value });
        self.active = first;
        self.log.push(Event::Roll { dice, value });
        true
    }

    /// The first turn after the setup.
    pub(super) fn first_turn(&mut self) {
        if self.rules.value_die && (self.check_end() || self.roll()) {
            return;
        }
        self.settle_active(self.start);
    }

    /// Goes on offering the die from `from`.
    pub(super) fn settle_offer(&mut self, from: PlayerId) {
        let Some(die) = self.modules.die else { return };
        // A free action may have used up the value.
        let Some(value) = self.die_value(die.dice) else {
            self.modules.die = None;
            self.settle_active(from);
            return;
        };
        self.modules.die = Some(DieRoll { value, ..die });
        match self.next_offer(from) {
            Some(p) => self.active = p,
            None => {
                self.log.push(Event::NoTaker { value });
                self.penalty(1);
                self.turn += 1;
                // Nobody acted, so the seat only names where to go on.
                self.end_turn(self.players - 1);
            }
        }
    }

    fn out_of_turns(&mut self) -> bool {
        if self.outcome.is_none()
            && self
                .rules
                .turn_limit
                .is_some_and(|limit| self.turn >= limit)
        {
            self.outcome = Some(Outcome::Lost {
                cause: LossCause::TurnLimit,
            });
        }
        self.outcome.is_some()
    }

    /// Moves on after a finished turn of `player`.
    pub(super) fn end_turn(&mut self, player: PlayerId) {
        let next = (player + 1) % self.players;
        if self.rules.value_die {
            if !self.check_end() && !self.out_of_turns() && !self.roll() {
                self.settle_active(next);
            }
            return;
        }
        self.settle_active(next);
        self.end_round(player);
        self.out_of_turns();
    }

    /// `fuse`: when the turn has gone from `player` past the first seat, a
    /// round without a cut costs a life.
    pub(super) fn end_round(&mut self, player: PlayerId) {
        if !self.rules.fuse || self.outcome.is_some() {
            return;
        }
        let rank = |p: PlayerId| (p + self.players - self.start) % self.players;
        if rank(self.active) > rank(player) {
            return;
        }
        if !std::mem::take(&mut self.modules.round_cut) {
            self.log.push(Event::Fuse);
            self.penalty(1);
        }
    }

    pub(super) fn pass_bomb(&mut self) {
        if let Some(holder) = self.modules.bomb {
            self.modules.bomb = Some((holder + 1) % self.players);
        }
    }

    /// Bookkeeping of a successful cut.
    fn after_cut(&mut self) {
        if self.rules.fuse {
            self.modules.round_cut = true;
        }
        self.pass_bomb();
    }

    pub(super) fn may_pass(&self, player: PlayerId) -> bool {
        self.modules.die.is_some()
            || (self.modules.bomb == Some(player) && self.others_can_cut(player))
    }

    /// A pass (already checked).
    pub(super) fn pass(&mut self, player: PlayerId) {
        self.log.push(Event::Pass { actor: player });
        if self.modules.die.is_some() {
            // The offer moves on; the turn ends when somebody takes the die
            // or nobody does.
            self.settle_active(player + 1);
        } else {
            self.turn += 1;
            self.end_turn(player);
        }
    }

    /// The consequences of a main action that cut (`hit`) or missed; `closed`
    /// is [`Self::closed_values`] from before it.
    pub(super) fn resolve(&mut self, player: PlayerId, hit: bool, bet: bool, closed: usize) {
        if hit {
            self.after_cut();
            if self.modules.die.is_some() {
                self.failures = 0;
            } else if bet {
                self.failures = self.failures.saturating_sub(1);
            }
        } else if bet && self.outcome.is_none() {
            self.penalty(1);
        }
        self.draw_closed(player, closed);
        if !hit {
            self.draw(player, Trigger::Miss);
        }
    }

    /// How many values have every wire cut (0 when nothing depends on it).
    pub(super) fn closed_values(&self) -> usize {
        if self.rules.events.on_value_closed.is_empty() {
            return 0;
        }
        self.wires
            .iter()
            .enumerate()
            .filter(|(w, t)| t.value.is_some() && self.remaining(*w) == 0)
            .count()
    }

    /// Draws for every value closed since `before`.
    pub(super) fn draw_closed(&mut self, player: PlayerId, before: usize) {
        for _ in before..self.closed_values() {
            self.draw(player, Trigger::ValueClosed);
        }
    }

    fn draw(&mut self, player: PlayerId, trigger: Trigger) {
        if self.outcome.is_some() || self.goal_met() {
            return;
        }
        let list = match trigger {
            Trigger::ValueClosed => &self.rules.events.on_value_closed,
            Trigger::Miss => &self.rules.events.on_miss,
        };
        let Some(rng) = self.chance.as_mut() else {
            return;
        };
        let Some(&ability) = rng.choose(list) else {
            return;
        };
        let target = match ability {
            Ability::Peek => {
                let unknown: Vec<SlotRef> = self
                    .hidden_refs()
                    .into_iter()
                    .filter(|&r| self.owners[r.stand] != player && !self.peeked(player, r))
                    .collect();
                self.chance
                    .as_mut()
                    .and_then(|rng| rng.choose(&unknown).copied())
            }
            _ => None,
        };
        self.log.push(Event::Ability {
            actor: player,
            trigger,
            ability,
            target,
        });
        match ability {
            Ability::Peek => {
                if let Some(target) = target {
                    self.peeks.push(Peek {
                        viewer: player,
                        target,
                    });
                }
            }
            Ability::FreeGuess => {
                self.modules.free_guesses.resize(self.players, 0);
                self.modules.free_guesses[player] += 1;
            }
            Ability::FreeToken => {
                self.modules.free_tokens.resize(self.players, 0);
                self.modules.free_tokens[player] += 1;
            }
            Ability::ExtraLife => self.failures = self.failures.saturating_sub(1),
            Ability::LoseLife => self.penalty(1),
            Ability::SwapAdjacent => self.swap_adjacent(),
            Ability::SwapStands => self.swap_stands(),
        }
    }

    /// Swaps a random pair of neighbouring face-down, unmarked wires.
    fn swap_adjacent(&mut self) {
        let pairs: Vec<SlotRef> = self
            .hidden_refs()
            .into_iter()
            .filter(|r| {
                self.is_hidden(SlotRef {
                    stand: r.stand,
                    slot: r.slot + 1,
                })
            })
            .collect();
        let pick = self
            .chance
            .as_mut()
            .and_then(|rng| rng.choose(&pairs).copied());
        if let Some(a) = pick {
            self.cross(a.stand, a.slot);
        }
    }

    /// The wires at `slot` and `slot + 1` of `stand` change places. Everybody
    /// sees it, so the sorted order of the stand stays known and the secret
    /// looks follow their wires.
    pub fn cross(&mut self, stand: StandId, slot: usize) {
        let other = slot + 1;
        let moved = |s: usize| {
            if s == slot {
                other
            } else if s == other {
                slot
            } else {
                s
            }
        };
        if self.modules.order.is_empty() {
            self.modules.order = self.stands.iter().map(|r| (0..r.len()).collect()).collect();
        }
        for s in &mut self.modules.order[stand] {
            *s = moved(*s);
        }
        self.stands[stand].swap(slot, other);
        for peek in &mut self.peeks {
            if peek.target.stand == stand {
                peek.target.slot = moved(peek.target.slot);
            }
        }
        self.log.push(Event::Crossed {
            a: SlotRef { stand, slot },
            b: SlotRef { stand, slot: other },
        });
    }

    /// Sorts a stand again (equipment `swap_wires`). Equal wires keep their
    /// order.
    pub(super) fn sort_stand(&mut self, stand: StandId) {
        if let Some(order) = self.modules.order.get_mut(stand) {
            self.stands[stand] = order.iter().map(|&s| self.stands[stand][s]).collect();
            *order = (0..order.len()).collect();
        }
        self.stands[stand].sort_by_key(|s| s.wire);
    }

    /// Two random seats swap one stand with wires each.
    fn swap_stands(&mut self) {
        let live: Vec<StandId> = (0..self.stands.len())
            .filter(|&s| self.stands[s].iter().any(|x| x.state != SlotState::Cut))
            .collect();
        let pairs: Vec<(StandId, StandId)> = live
            .iter()
            .flat_map(|&a| live.iter().map(move |&b| (a, b)))
            .filter(|&(a, b)| a < b && self.owners[a] != self.owners[b])
            .collect();
        let pick = self
            .chance
            .as_mut()
            .and_then(|rng| rng.choose(&pairs).copied());
        if let Some((a, b)) = pick {
            self.exchange_stands(a, b);
        }
    }

    /// The owners of stands `a` and `b` swap them. Each remembers the wires of
    /// the stand given away.
    pub fn exchange_stands(&mut self, a: StandId, b: StandId) {
        for stand in [a, b] {
            let viewer = self.owners[stand];
            for slot in 0..self.stands[stand].len() {
                let target = SlotRef { stand, slot };
                if self.stands[stand][slot].state != SlotState::Cut && !self.peeked(viewer, target)
                {
                    self.peeks.push(Peek { viewer, target });
                }
            }
        }
        self.owners.swap(a, b);
        self.log.push(Event::StandSwap { a, b });
    }

    /// The ability `free_guess` (already checked).
    pub(super) fn free_guess(&mut self, actor: PlayerId, target: SlotRef, own: SlotRef) {
        self.modules.free_guesses[actor] -= 1;
        self.log.push(Event::FreeGuess { actor });
        let (named, actual) = (self.wire_at(own), self.wire_at(target));
        // A mine is a trap, not the price of a guess: it still counts.
        if self.detonate(actor, &[target]) {
            self.note_miss();
            return;
        }
        let hit = actual == named;
        self.log.push(Event::Guess {
            actor,
            target,
            own: Some(own),
            wire: (hit || self.toggles.public_claims).then_some(named),
            hit,
            no_token: !hit && self.token_blocked(target),
        });
        if hit {
            self.note_cut(named);
            self.cut(target);
            self.cut(own);
            self.after_cut();
            return;
        }
        if !self.rules.hidden_tokens {
            self.place_token(target);
        }
        if self.wires[actual].ends_game_on_cut {
            self.outcome = Some(Outcome::Lost {
                cause: LossCause::Hazard,
            });
        }
    }

    /// The ability `free_token` (already checked).
    pub(super) fn free_token(&mut self, actor: PlayerId, own: SlotRef) {
        self.modules.free_tokens[actor] -= 1;
        let wire = self.wire_at(own);
        self.place_token(own);
        self.log.push(Event::FreeToken { actor, own, wire });
    }

    /// Appends the moves of the turn rules and events (nothing when they are
    /// off). `targets` and `own` are those of a normal guess.
    pub(super) fn module_actions(
        &self,
        player: PlayerId,
        targets: &[SlotRef],
        own: &[SlotRef],
        actions: &mut Vec<Action>,
    ) {
        if self.rules.bet {
            for &target in targets {
                actions.extend(own.iter().map(|&o| Action::BetGuess { target, own: o }));
            }
        }
        if self.may_pass(player) {
            actions.push(Action::Pass);
        }
        if self.modules.free_guesses_of(player) > 0 && self.modules.bomb != Some(player) {
            let named = self.own_wires(player, self.nameable_mask());
            for (stand, row) in self.stands.iter().enumerate() {
                if self.owners[stand] == player || !self.pair_cut_allowed(player, stand) {
                    continue;
                }
                for (slot, s) in row.iter().enumerate() {
                    if s.state != SlotState::Cut {
                        let target = SlotRef { stand, slot };
                        actions.extend(named.iter().map(|&o| Action::FreeGuess { target, own: o }));
                    }
                }
            }
        }
        if self.modules.free_tokens_of(player) > 0 {
            for stand in self.stands_of(player) {
                for (slot, s) in self.stands[stand].iter().enumerate() {
                    if s.state == SlotState::Hidden && self.token_available(s.wire) {
                        actions.push(Action::FreeToken {
                            own: SlotRef { stand, slot },
                        });
                    }
                }
            }
        }
    }
}
