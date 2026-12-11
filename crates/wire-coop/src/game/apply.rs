//! State changes: tokens, marks, cuts, misses, penalties and the free actions.

use super::*;

impl WireCoop {
    /// Drops a streak that cannot be completed any more.
    pub(super) fn refresh_streak(&mut self) {
        let (Some(Goal::Streak { length, .. }), Some(s)) = (&self.rules.goal, self.streak) else {
            return;
        };
        if s.length < *length && !self.values_left(s.value + 1, length - s.length) {
            self.streak = None;
        }
    }

    /// Streak bookkeeping of a cut of type `wire`.
    pub(super) fn note_cut(&mut self, wire: WireId) {
        let Some(Goal::Streak { forgiving, .. }) = self.rules.goal else {
            return;
        };
        self.streak = match (self.streak, self.wires[wire].value) {
            (Some(s), Some(v)) if v == s.value + 1 => Some(StreakState {
                value: v,
                length: s.length + 1,
            }),
            (Some(s), _) if forgiving => Some(s),
            (_, Some(v)) => Some(StreakState {
                value: v,
                length: 1,
            }),
            (_, None) => None,
        };
    }

    /// Streak bookkeeping of a miss.
    pub(super) fn note_miss(&mut self) {
        let Some(Goal::Streak { forgiving, .. }) = self.rules.goal else {
            return;
        };
        self.streak = match self.streak {
            Some(s) if forgiving && s.length > 1 => Some(StreakState {
                value: s.value - 1,
                length: s.length - 1,
            }),
            _ => None,
        };
    }

    /// Ends the game if the goal is met or out of reach. Returns whether the
    /// game is over.
    pub(super) fn check_end(&mut self) -> bool {
        if self.outcome.is_some() {
            return true;
        }
        self.refresh_streak();
        if self.goal_met() {
            self.outcome = Some(Outcome::Won);
        } else if self.goal_impossible() {
            self.outcome = Some(Outcome::Lost {
                cause: LossCause::GoalImpossible,
            });
        }
        self.outcome.is_some()
    }

    /// Picks the first seat from `from` on that can act, or ends the game.
    /// While a die is on the table, `from` is where its offer goes on.
    pub(super) fn settle_active(&mut self, from: PlayerId) {
        if self.check_end() {
            return;
        }
        if self.modules.die.is_some() {
            self.settle_offer(from);
            return;
        }
        let n = self.players;
        // A bomb that stops the only seat that could act moves on.
        for _ in 0..n {
            for step in 0..n {
                let p = (from + step) % n;
                if self.can_act(p) {
                    self.active = p;
                    return;
                }
            }
            if self.modules.bomb.is_none() {
                break;
            }
            self.pass_bomb();
        }
        self.outcome = Some(Outcome::Lost {
            cause: LossCause::Stalemate,
        });
    }

    /// Whether a token can be placed on the wire of type `wire`: wires
    /// without a value take no token from the pool.
    pub(super) fn token_available(&self, wire: WireId) -> bool {
        self.wires[wire].value.is_none() || self.tokens_left[wire] > 0
    }

    /// Puts a public info token on the face-down wire at `r`, if the pool of
    /// its value has one left. Returns whether a token was placed.
    pub(super) fn place_token(&mut self, r: SlotRef) -> bool {
        let wire = self.wire_at(r);
        if self.stands[r.stand][r.slot].state != SlotState::Hidden || !self.token_available(wire) {
            return false;
        }
        self.put_mark(r, wire, true);
        true
    }

    /// Puts a token showing `shown` on the face-down wire at `r`, taking it
    /// from the pool of `shown`.
    pub(super) fn put_mark(&mut self, r: SlotRef, shown: WireId, exact: bool) {
        if self.wires[shown].value.is_some() {
            self.tokens_left[shown] -= 1;
        }
        let slot = &mut self.stands[r.stand][r.slot];
        slot.state = SlotState::Marked;
        slot.mark = Some(Mark {
            value: shown,
            exact,
        });
    }

    /// Whether a failed guess at `target` leaves the wire face down only
    /// because the pool of its value is empty (a public tell).
    pub(super) fn token_blocked(&self, target: SlotRef) -> bool {
        !self.rules.hidden_tokens
            && self
                .slot_at(target)
                .is_some_and(|s| s.state == SlotState::Hidden && !self.token_available(s.wire))
    }

    /// Uses an `absorb_failure` card if one has a use left.
    pub(super) fn absorb(&mut self) -> bool {
        let card = (0..self.equipment.len()).find(|&c| {
            self.uses_left[c] > 0
                && matches!(self.equipment[c].effect, Effect::AbsorbFailure {})
                && self.is_unlocked(c)
        });
        let Some(card) = card else { return false };
        self.uses_left[card] -= 1;
        self.log.push(Event::Absorb { card });
        true
    }

    /// A wrong guess at `target`, whose wire is really `actual`.
    pub(super) fn miss(&mut self, target: SlotRef, actual: WireId) {
        let hazard = self.wires[actual].ends_game_on_cut;
        if hazard || !self.absorb() {
            self.failures += 1;
        }
        if let Some(die) = self.modules.die {
            self.stands[target.stand][target.slot].not_values |= 1 << die.value;
        } else if !self.rules.hidden_tokens {
            self.place_token(target);
        }
        if hazard {
            self.outcome = Some(Outcome::Lost {
                cause: LossCause::Hazard,
            });
        } else if self.failures >= self.failure_limit {
            self.outcome = Some(Outcome::Lost {
                cause: LossCause::FailureLimit,
            });
        }
    }

    /// Costs `n` failures, each of which a card may absorb.
    pub(super) fn penalty(&mut self, n: u32) {
        for _ in 0..n {
            if !self.absorb() {
                self.failures += 1;
            }
        }
        if self.failures >= self.failure_limit {
            self.outcome = Some(Outcome::Lost {
                cause: LossCause::FailureLimit,
            });
        }
    }

    /// Goal `minefields`: removes the mined wires among `targets` (2 failures
    /// each). Returns whether there was one; the move then does nothing else.
    pub(super) fn detonate(&mut self, actor: PlayerId, targets: &[SlotRef]) -> bool {
        let mut any = false;
        for &target in targets {
            let wire = self.wire_at(target);
            if !self.is_mined(wire) {
                continue;
            }
            any = true;
            self.cut(target);
            self.log.push(Event::Mine {
                actor,
                target,
                wire,
            });
            self.penalty(2);
        }
        any
    }

    /// A declaration (already checked).
    /// Returns whether the declared wire was cut.
    pub(super) fn declare(&mut self, actor: PlayerId, target: SlotRef) -> bool {
        let Some(Goal::RedHunt { forgiving, .. }) = self.rules.goal else {
            unreachable!("checked: a red hunt")
        };
        let hit = self.wires[self.wire_at(target)].ends_game_on_cut;
        let no_token = !hit && forgiving && self.token_blocked(target);
        self.log.push(Event::Declare {
            actor,
            target,
            hit,
            no_token,
        });
        if hit {
            self.cut(target);
        } else if forgiving {
            self.penalty(2);
            if !self.rules.hidden_tokens {
                self.place_token(target);
            }
        } else {
            self.outcome = Some(Outcome::Lost {
                cause: LossCause::WrongDeclaration,
            });
        }
        hit
    }

    pub(super) fn cut(&mut self, r: SlotRef) {
        self.stands[r.stand][r.slot].state = SlotState::Cut;
    }

    pub(super) fn wire_at(&self, r: SlotRef) -> WireId {
        self.stands[r.stand][r.slot].wire
    }

    /// Applies a free action (already checked).
    pub(super) fn apply_free(&mut self, player: PlayerId, action: Action) {
        match action {
            Action::Announce { own } => {
                let wire = self.wire_at(own);
                // Said aloud either way; the token needs a free one in the pool.
                self.place_token(own);
                self.announced[player] = true;
                self.log.push(Event::Announce {
                    actor: player,
                    own,
                    wire,
                });
            }
            Action::RevealParity { card, target } => {
                self.uses_left[card] -= 1;
                let Effect::RevealParity { modulus } = self.equipment[card].effect else {
                    unreachable!("checked: a parity card")
                };
                let residue = self.wires[self.wire_at(target)].value.map(|v| v % modulus);
                self.log.push(Event::Parity {
                    actor: player,
                    card,
                    target,
                    modulus,
                    residue,
                });
            }
            Action::Compare { card, a, b } => {
                self.uses_left[card] -= 1;
                let Effect::Compare { or_equal } = self.equipment[card].effect else {
                    unreachable!("checked: a compare card")
                };
                let (wa, wb) = (self.wire_at(a), self.wire_at(b));
                self.log.push(Event::Compare {
                    actor: player,
                    card,
                    a,
                    b,
                    or_equal,
                    holds: if or_equal { wa <= wb } else { wa < wb },
                });
            }
            Action::Peek { card, target } => {
                self.uses_left[card] -= 1;
                self.peeks.push(Peek {
                    viewer: player,
                    target,
                });
                self.log.push(Event::Peek {
                    actor: player,
                    card,
                    target,
                });
            }
            Action::SwapWires { card, a, b } => {
                self.uses_left[card] -= 1;
                // The whole slot moves, so a `not X` mark stays with its wire.
                let (sa, sb) = (
                    self.stands[a.stand][a.slot],
                    self.stands[b.stand][b.slot],
                );
                self.stands[a.stand][a.slot] = sb;
                self.stands[b.stand][b.slot] = sa;
                self.sort_stand(a.stand);
                self.sort_stand(b.stand);
                self.peeks
                    .retain(|k| k.target.stand != a.stand && k.target.stand != b.stand);
                self.log.push(Event::Swap {
                    actor: player,
                    card,
                    a,
                    b,
                });
            }
            Action::FreeGuess { target, own } => self.free_guess(player, target, own),
            Action::FreeToken { own } => self.free_token(player, own),
            Action::Mark { .. }
            | Action::MarkAs { .. }
            | Action::Guess { .. }
            | Action::SoloCut { .. }
            | Action::DoubleGuess { .. }
            | Action::DoubleDetector { .. }
            | Action::Declare { .. }
            | Action::BetGuess { .. }
            | Action::Pass => {
                unreachable!("not a free action")
            }
        }
    }

    /// Applies a setup mark (already checked) and moves on to the next
    /// marker, or to the first turn.
    pub(super) fn apply_mark(&mut self, player: PlayerId, own: SlotRef, shown: WireId) {
        // Under `adjacent` no setup mark is known to be true, whatever it shows.
        let exact = self.rules.mark_value == MarkValue::Exact;
        self.put_mark(own, shown, exact);
        self.log.push(Event::Mark {
            actor: player,
            own,
            wire: shown,
        });
        match self.next_marker(player + 1) {
            Some(next) => self.active = next,
            None => {
                self.marking = false;
                self.first_turn();
            }
        }
    }
}
