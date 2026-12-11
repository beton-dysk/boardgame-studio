//! Queries and legality checks.

use super::*;

impl WireCoop {
    /// Whether wires of type `wire` are mined (goal `minefields`).
    pub fn is_mined(&self, wire: WireId) -> bool {
        is_mined(&self.rules, &self.wires, wire)
    }

    /// Uncut wires (of any type) on the stands of the seats `keep` selects.
    pub(super) fn uncut_where(&self, keep: impl Fn(PlayerId) -> bool) -> usize {
        self.stands
            .iter()
            .enumerate()
            .filter(|(s, _)| keep(self.owners[*s]))
            .flat_map(|(_, row)| row)
            .filter(|s| s.state != SlotState::Cut)
            .count()
    }

    /// Goal `core`: whether a cut of `of_vip` wires of the protected seat and
    /// `of_others` wires of the others is allowed: it must not empty the
    /// protected seat while another seat still holds a wire. Counts of uncut
    /// wires are public.
    pub(super) fn core_allows(&self, of_vip: usize, of_others: usize) -> bool {
        let Some(Goal::Core { seat }) = self.rules.goal else {
            return true;
        };
        self.uncut_where(|p| p == seat) > of_vip || self.uncut_where(|p| p != seat) <= of_others
    }

    /// Whether `actor` may point at `stand` to cut a pair (goal `core`).
    pub(super) fn pair_cut_allowed(&self, actor: PlayerId, stand: StandId) -> bool {
        match self.rules.goal {
            Some(Goal::Core { seat }) if actor == seat || self.owners[stand] == seat => {
                self.core_allows(1, 1)
            }
            _ => true,
        }
    }

    /// Whether `actor` may solo-cut `count` wires (goal `core`).
    pub(super) fn solo_allowed(&self, actor: PlayerId, count: u32) -> bool {
        match self.rules.goal {
            Some(Goal::Core { seat }) if actor == seat => self.core_allows(count as usize, 0),
            _ => true,
        }
    }

    /// Whether some uncut wire has each of the values `from..from + count`.
    pub(super) fn values_left(&self, from: u32, count: u32) -> bool {
        (from..from.saturating_add(count)).all(|v| {
            (0..self.wires.len()).any(|w| self.wires[w].value == Some(v) && self.remaining(w) > 0)
        })
    }

    /// Whether the team has won.
    pub(super) fn goal_met(&self) -> bool {
        match &self.rules.goal {
            None => self.all_required_cut(),
            Some(Goal::RedHunt { target, .. }) => {
                let cut = self
                    .stands
                    .iter()
                    .flatten()
                    .filter(|s| s.state == SlotState::Cut && self.wires[s.wire].ends_game_on_cut)
                    .count();
                cut >= *target as usize
            }
            Some(Goal::Streak { length, .. }) => self.streak.is_some_and(|s| s.length >= *length),
            Some(Goal::Vip { seat } | Goal::Core { seat }) => self
                .stands_of(*seat)
                .into_iter()
                .flat_map(|s| &self.stands[s])
                .all(|s| s.state == SlotState::Cut || !self.wires[s.wire].must_cut()),
            Some(Goal::Minefields { .. }) => self.stands.iter().flatten().all(|s| {
                s.state == SlotState::Cut || !self.wires[s.wire].must_cut() || self.is_mined(s.wire)
            }),
            Some(Goal::Collector { values }) => {
                let paired = numbered_values(&self.wires)
                    .into_iter()
                    .filter(|&v| self.cut_count(v) >= 2)
                    .count();
                paired >= *values as usize
            }
        }
    }

    /// Whether the goal is out of reach (only a streak can be).
    pub(super) fn goal_impossible(&self) -> bool {
        let Some(Goal::Streak { length, .. }) = self.rules.goal else {
            return false;
        };
        self.streak.is_none()
            && !numbered_values(&self.wires)
                .into_iter()
                .any(|v| self.values_left(v, length))
    }

    /// The seat that holds `stand`.
    pub fn owner(&self, stand: StandId) -> PlayerId {
        self.owners[stand]
    }

    /// The stands of `player`, in order.
    pub fn stands_of(&self, player: PlayerId) -> Vec<StandId> {
        stands_of(&self.owners, player)
    }

    /// Uncut wires (hidden or marked) of `player` that have type `wire`.
    pub fn held(&self, player: PlayerId, wire: WireId) -> u32 {
        self.stands_of(player)
            .into_iter()
            .map(|s| {
                self.stands[s]
                    .iter()
                    .filter(|x| x.wire == wire && x.state != SlotState::Cut)
                    .count() as u32
            })
            .sum()
    }

    /// Uncut copies of `wire` over all stands.
    pub fn remaining(&self, wire: WireId) -> u32 {
        self.stands
            .iter()
            .flatten()
            .filter(|s| s.wire == wire && s.state != SlotState::Cut)
            .count() as u32
    }

    /// Whether `viewer` has peeked at that wire.
    pub fn peeked(&self, viewer: PlayerId, at: SlotRef) -> bool {
        self.peeks
            .iter()
            .any(|k| k.viewer == viewer && k.target == at)
    }

    /// The slot at `r`, if it exists.
    pub(super) fn slot_at(&self, r: SlotRef) -> Option<&Slot> {
        self.stands.get(r.stand).and_then(|s| s.get(r.slot))
    }

    /// The helper ability `player` can use now, if any.
    pub fn helper_ready(&self, player: PlayerId) -> Option<HelperEffect> {
        if self.helper_used.get(player).copied().unwrap_or(true) {
            return None;
        }
        Some(self.helpers[self.helper_of[player]].effect)
    }

    /// Bit set of the wire types that may be named now: nameable ones whose
    /// place in the mission's `sequence` has come.
    pub(super) fn nameable_mask(&self) -> u128 {
        let mut mask: u128 = 0;
        for (w, t) in self.wires.iter().enumerate() {
            if t.nameable && !self.is_mined(w) {
                mask |= 1 << w;
            }
        }
        let mut open = true;
        for group in &self.rules.sequence {
            if !open {
                for &w in group {
                    mask &= !(1u128 << w);
                }
            } else if group
                .iter()
                .any(|&w| self.remaining(w) > 0 && !self.is_mined(w))
            {
                open = false;
            }
        }
        mask
    }

    /// Wire types `player` can solo-cut now.
    pub(super) fn solo_cuts(&self, player: PlayerId, mask: u128) -> Vec<WireId> {
        if !self.toggles.solo_cut {
            return Vec::new();
        }
        (0..self.wires.len())
            .filter(|&w| {
                let held = self.held(player, w);
                mask & (1 << w) != 0
                    && held > 0
                    && held == self.remaining(w)
                    && self.solo_allowed(player, held)
            })
            .collect()
    }

    /// The uncut own wires of `player` that may be named now.
    pub(super) fn own_wires(&self, player: PlayerId, mask: u128) -> Vec<SlotRef> {
        let mut out = Vec::new();
        for stand in self.stands_of(player) {
            for (slot, s) in self.stands[stand].iter().enumerate() {
                if s.state != SlotState::Cut && mask & (1 << s.wire) != 0 {
                    out.push(SlotRef { stand, slot });
                }
            }
        }
        out
    }

    /// Whether `player` can take a turn. The holder of the bomb needs a solo
    /// cut, or somebody else to act so that a pass is possible.
    pub(super) fn can_act(&self, player: PlayerId) -> bool {
        if self.modules.bomb != Some(player) {
            return self.can_cut(player);
        }
        self.uncut_where(|p| p == player) > 0
            && (!self.solo_cuts(player, self.nameable_mask()).is_empty()
                || self.others_can_cut(player))
    }

    pub(super) fn others_can_cut(&self, player: PlayerId) -> bool {
        (0..self.players).any(|p| p != player && self.can_cut(p))
    }

    /// Whether `player` has a move that cuts or points, bomb aside.
    pub(super) fn can_cut(&self, player: PlayerId) -> bool {
        let others_uncut = |allowed: &dyn Fn(StandId) -> bool| {
            self.stands.iter().enumerate().any(|(s, stand)| {
                self.owners[s] != player
                    && stand.iter().any(|x| x.state != SlotState::Cut)
                    && allowed(s)
            })
        };
        // A declaration needs no own wire.
        if matches!(self.rules.goal, Some(Goal::RedHunt { .. })) && others_uncut(&|_| true) {
            return true;
        }
        let mask = self.nameable_mask();
        if self.own_wires(player, mask).is_empty() {
            return false;
        }
        others_uncut(&|s| self.pair_cut_allowed(player, s))
            || !self.solo_cuts(player, mask).is_empty()
    }

    pub(super) fn all_required_cut(&self) -> bool {
        self.stands
            .iter()
            .flatten()
            .all(|s| s.state == SlotState::Cut || !self.wires[s.wire].must_cut())
    }

    /// The values a setup mark on the own wire `own` of `player` may show: the
    /// wire's own type first (when its pool has a token), then, under
    /// `mark_value: adjacent`, the types one below and above that have a token
    /// left. Empty when the wire cannot be marked.
    pub(super) fn mark_choices(&self, player: PlayerId, own: SlotRef) -> Vec<WireId> {
        let mut out = Vec::new();
        if self.owners.get(own.stand) != Some(&player) {
            return out;
        }
        let Some(s) = self.slot_at(own) else {
            return out;
        };
        let Some(value) = self.wires[s.wire].value else {
            return out;
        };
        if s.state != SlotState::Hidden {
            return out;
        }
        if self.tokens_left[s.wire] > 0 {
            out.push(s.wire);
        }
        if self.rules.mark_value == MarkValue::Adjacent {
            let near = [value.checked_sub(1), value.checked_add(1)];
            for v in near.into_iter().flatten() {
                if let Some(w) = self.wires.iter().position(|t| t.value == Some(v)) {
                    if self.tokens_left[w] > 0 {
                        out.push(w);
                    }
                }
            }
        }
        out
    }

    /// Whether `own` is an own wire of `player` that a setup mark may mark.
    pub(super) fn markable(&self, player: PlayerId, own: SlotRef) -> bool {
        !self.mark_choices(player, own).is_empty()
    }

    /// Every wire `player` may mark now.
    pub(super) fn markable_wires(&self, player: PlayerId) -> Vec<SlotRef> {
        let mut out = Vec::new();
        for stand in self.stands_of(player) {
            for slot in 0..self.stands[stand].len() {
                let r = SlotRef { stand, slot };
                if self.markable(player, r) {
                    out.push(r);
                }
            }
        }
        out
    }

    /// The first seat from `from` on that can still mark a wire.
    pub(super) fn next_marker(&self, from: PlayerId) -> Option<PlayerId> {
        (from..self.players).find(|&p| !self.markable_wires(p).is_empty())
    }

    /// Whether `r` is a face-down wire that nobody has marked.
    pub(super) fn is_hidden(&self, r: SlotRef) -> bool {
        self.slot_at(r)
            .is_some_and(|s| s.state == SlotState::Hidden)
    }

    /// Every face-down (hidden) wire.
    pub(super) fn hidden_refs(&self) -> Vec<SlotRef> {
        let mut refs = Vec::new();
        for (stand, row) in self.stands.iter().enumerate() {
            for (slot, s) in row.iter().enumerate() {
                if s.state == SlotState::Hidden {
                    refs.push(SlotRef { stand, slot });
                }
            }
        }
        refs
    }

    /// The effect of `card` if it can be used now.
    pub(super) fn card_effect(&self, card: usize) -> Result<Effect, WireError> {
        let Some(eq) = self.equipment.get(card) else {
            return Err(WireError::Illegal(format!("no equipment card {card}")));
        };
        if self.uses_left[card] == 0 {
            return Err(WireError::Illegal(format!("`{}` has no uses left", eq.id)));
        }
        if !self.is_unlocked(card) {
            return Err(WireError::Illegal(format!("`{}` is still locked", eq.id)));
        }
        Ok(eq.effect)
    }

    /// Checks the target of a guess: an uncut wire on a stand of another seat.
    pub(super) fn check_target(&self, player: PlayerId, target: SlotRef) -> Result<(), WireError> {
        if target.stand >= self.stands.len() || self.owners[target.stand] == player {
            return Err(WireError::Illegal(
                "target must be on a stand of another seat".into(),
            ));
        }
        if self
            .slot_at(target)
            .is_none_or(|s| s.state == SlotState::Cut)
        {
            return Err(WireError::Illegal(
                "target wire is not an uncut wire".into(),
            ));
        }
        Ok(())
    }

    /// Goal `core`: the pair cut at `target` must be allowed.
    pub(super) fn check_core(&self, player: PlayerId, target: SlotRef) -> Result<(), WireError> {
        if self.pair_cut_allowed(player, target.stand) {
            Ok(())
        } else {
            Err(WireError::Illegal(
                "the last wire of the protected seat waits for the others".into(),
            ))
        }
    }

    /// Checks a named own wire: an uncut wire of the actor whose type may be
    /// named now. Returns the type.
    pub(super) fn check_own(&self, player: PlayerId, own: SlotRef, mask: u128) -> Result<WireId, WireError> {
        let bad = |m: &str| Err(WireError::Illegal(m.to_string()));
        if self.owners.get(own.stand) != Some(&player) {
            return bad("the named wire must be on a stand of the actor");
        }
        let Some(s) = self.slot_at(own) else {
            return bad("the named wire does not exist");
        };
        if s.state == SlotState::Cut {
            return bad("the named wire is cut already");
        }
        if mask & (1 << s.wire) == 0 {
            return bad("that wire cannot be named now");
        }
        Ok(s.wire)
    }

    /// Checks the target of an information card: a face-down wire on a stand
    /// of another seat that the actor does not know yet.
    pub(super) fn check_unknown(&self, player: PlayerId, target: SlotRef) -> Result<(), WireError> {
        if target.stand >= self.stands.len()
            || self.owners[target.stand] == player
            || !self.is_hidden(target)
            || self.peeked(player, target)
        {
            return Err(WireError::Illegal(
                "target must be an unknown face-down wire of another seat".into(),
            ));
        }
        Ok(())
    }

    pub(super) fn check(&self, player: PlayerId, action: &Action) -> Result<(), WireError> {
        let bad = |m: &str| Err(WireError::Illegal(m.to_string()));
        if self.marking {
            return match *action {
                Action::Mark { own } => {
                    let wire = self.slot_at(own).map(|s| s.wire);
                    if wire.is_some() && self.mark_choices(player, own).first() == wire.as_ref() {
                        Ok(())
                    } else {
                        bad("a mark needs an own face-down wire with a number and a free token")
                    }
                }
                Action::MarkAs { own, shown } => {
                    if self.rules.mark_value != MarkValue::Adjacent {
                        return bad("this mission's marks show the wire's own value");
                    }
                    let wire = self.slot_at(own).map(|s| s.wire);
                    if wire == Some(shown) || !self.mark_choices(player, own).contains(&shown) {
                        return bad("a mark shows a value one below or above, with a free token");
                    }
                    Ok(())
                }
                _ => bad("the setup marks come first"),
            };
        }
        let mask = self.turn_mask();
        if matches!(
            action,
            Action::Guess { .. }
                | Action::BetGuess { .. }
                | Action::DoubleGuess { .. }
                | Action::DoubleDetector { .. }
                | Action::Declare { .. }
                | Action::FreeGuess { .. }
        ) && self.modules.bomb == Some(player)
        {
            return bad("the holder of the bomb may not guess");
        }
        match *action {
            Action::Mark { .. } | Action::MarkAs { .. } => bad("the setup marks are over")?,
            Action::BetGuess { .. } if !self.rules.bet => bad("this mission has no bets")?,
            Action::Pass => {
                if !self.may_pass(player) {
                    return bad("the actor may not pass");
                }
            }
            Action::FreeGuess { target, own } => {
                if self.modules.free_guesses_of(player) == 0 {
                    return bad("the actor has no free guess");
                }
                self.check_target(player, target)?;
                self.check_own(player, own, self.nameable_mask())?;
                self.check_core(player, target)?;
            }
            Action::FreeToken { own } => {
                if self.modules.free_tokens_of(player) == 0 {
                    return bad("the actor has no free token");
                }
                if self.owners.get(own.stand) != Some(&player)
                    || !self.is_hidden(own)
                    || !self.token_available(self.wire_at(own))
                {
                    return bad("a token needs an own face-down wire and a token left");
                }
            }
            Action::Guess { target, own } | Action::BetGuess { target, own } => {
                self.check_target(player, target)?;
                self.check_own(player, own, mask)?;
                self.check_core(player, target)?;
            }
            Action::SoloCut { wire } => {
                if !self.toggles.solo_cut {
                    return bad("solo cuts are off in this mission");
                }
                if wire >= self.wires.len() || mask & (1 << wire) == 0 {
                    return bad("that wire cannot be named now");
                }
                let held = self.held(player, wire);
                if held == 0 || held != self.remaining(wire) {
                    return bad("the actor does not hold all remaining copies");
                }
                if !self.solo_allowed(player, held) {
                    return bad("the last wire of the protected seat waits for the others");
                }
            }
            Action::DoubleGuess {
                card,
                target,
                own,
                other,
            } => {
                if !matches!(self.card_effect(card)?, Effect::DoubleGuess {}) {
                    return bad("that card is not a double guess");
                }
                if self.modules.die.is_some() {
                    return bad("a die turn names one value only");
                }
                self.check_target(player, target)?;
                let w = self.check_own(player, own, mask)?;
                let v = self.check_own(player, other, mask)?;
                if own == other || w == v {
                    return bad("a double guess names two own wires of different types");
                }
                self.check_core(player, target)?;
            }
            Action::DoubleDetector { a, b, own } => {
                if !matches!(
                    self.helper_ready(player),
                    Some(HelperEffect::DoubleDetector {})
                ) {
                    return bad("the actor has no double detector to use");
                }
                self.check_target(player, a)?;
                self.check_target(player, b)?;
                if a.stand != b.stand || a.slot == b.slot {
                    return bad("the detector needs two different wires on one stand");
                }
                self.check_own(player, own, mask)?;
                self.check_core(player, a)?;
            }
            Action::Announce { own } => {
                if !self.rules.communication {
                    return bad("announcements are off in this mission");
                }
                if self.announced[player] {
                    return bad("the actor announced a wire already");
                }
                if self.owners.get(own.stand) != Some(&player) || !self.is_hidden(own) {
                    return bad("only an own face-down wire can be announced");
                }
            }
            Action::RevealParity { card, target } => {
                if !matches!(self.card_effect(card)?, Effect::RevealParity { .. }) {
                    return bad("that card does not reveal parity");
                }
                self.check_unknown(player, target)?;
            }
            Action::Peek { card, target } => {
                if !matches!(self.card_effect(card)?, Effect::Peek {}) {
                    return bad("that card is not a peek");
                }
                self.check_unknown(player, target)?;
            }
            Action::Compare { card, a, b } => {
                if !matches!(self.card_effect(card)?, Effect::Compare { .. }) {
                    return bad("that card does not compare");
                }
                if a == b || !self.is_hidden(a) || !self.is_hidden(b) {
                    return bad("compare needs two different face-down wires");
                }
                if self.owners[a.stand] == player && self.owners[b.stand] == player {
                    return bad("compare needs a wire of another seat");
                }
            }
            Action::SwapWires { card, a, b } => {
                if !matches!(self.card_effect(card)?, Effect::SwapWires {}) {
                    return bad("that card does not swap wires");
                }
                // Check the wires first: `is_hidden` also rejects stands that
                // do not exist, so the owner lookups below cannot go out of range.
                if !self.is_hidden(a)
                    || !self.is_hidden(b)
                    || self.owners[a.stand] == self.owners[b.stand]
                {
                    return bad("swap needs face-down wires of two different seats");
                }
            }
            Action::Declare { target } => {
                if !matches!(self.rules.goal, Some(Goal::RedHunt { .. })) {
                    return bad("this mission has no declarations");
                }
                self.check_target(player, target)?;
            }
        }
        Ok(())
    }
}
