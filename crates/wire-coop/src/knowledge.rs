//! What one player can deduce about the face-down wires of the others.
//!
//! A [`Knowledge`] is built from a [`View`]. Every face-down wire on a stand
//! of another seat is a variable with a *domain*: the set of wire types it
//! can still be. Everything is per stand: a seat that holds two stands has
//! two independent sorted rows. The domains come from
//!
//! - the sorted stands: a wire lies between its known neighbours (cut or
//!   marked wires) and the wires next to it are not in descending order,
//! - copy counts: a type with no unseen copy left cannot appear, and when
//!   the unseen copies of a type equal the number of variables that can take
//!   it (or that can only be it), they are fixed,
//! - public claims: a failed guess names a type (with `public_claims`). Where
//!   the actor holds that wire is hidden from the other seats, so only the
//!   actor's own view (where the wire is face up anyway) has the slot,
//! - public facts of equipment and rules: the parity (residue) of a wire, the
//!   order of two wires (`compare`), a wire that is not the type named in a
//!   failed guess that left no token (`hidden_tokens`), and wires peeked at.
//!   A `swap_wires` re-sorts two stands, so it makes the earlier slot-bound
//!   facts of those two stands stale: they are dropped.
//!
//! - the turn rules and events: a `not X` mark of `value_die` rules the value
//!   out, and after `swap_adjacent` the rows are read in their public sorted
//!   order ([`crate::game::ModuleState::order`]) instead of as they lie.
//!
//! The domains are exact for what the bot needs most: a guess whose slot has
//! a single possible type is certain. A wire pinned by a public claim counts
//! as known, so the sampler is uniform over the fills of the *remaining*
//! unseen cards. That differs slightly from the exact dealing odds given the
//! claim (the pinned copy could have been any of the copies of its type).
//!
//! For probabilities, [`Knowledge::chain`] samples full fills consistent with
//! all constraints. The face-down wires between two known wires of a stand (a
//! *gap*) are an unordered bag of cards that is sorted afterwards, so a fill
//! is a perfect matching of the unseen cards to the places of the gaps, and
//! the matchings are sampled uniformly with random swaps from a first
//! matching found by an earliest-deadline-first pass. This backs
//! [`engine::Game::determinize`] and the bot.
//!
//! The sampler cannot honour constraints bound to single slots (the sorting
//! moves cards inside a gap), so those are enforced by rejection:
//! [`Knowledge::fill_ok`] checks a fill against the final domains and the
//! order facts, and callers draw again when it fails.

use crate::game::{Event, SlotRef, StandId, View, WireId};
use engine::Rng;

/// Swap proposals per face-down wire before the first sample.
const BURN_IN: usize = 40;
/// Swap proposals per face-down wire between two samples.
pub const THINNING: usize = 4;
/// Samples drawn to satisfy [`Knowledge::fill_ok`] before giving up.
const FILTER_TRIES: usize = 64;

const fn bit(t: usize) -> u128 {
    1u128 << t
}

/// Bits `0..t`.
fn below(t: usize) -> u128 {
    if t >= 128 {
        !0
    } else {
        (1u128 << t) - 1
    }
}

/// Bits `lo..=hi`.
fn range(lo: usize, hi: usize) -> u128 {
    below(hi + 1) & !below(lo)
}

fn lowest(mask: u128) -> usize {
    mask.trailing_zeros() as usize
}

fn highest(mask: u128) -> usize {
    127 - mask.leading_zeros() as usize
}

/// A face-down wire on a stand of another seat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Var {
    pub stand: StandId,
    pub slot: usize,
}

/// A public fact bound to slots, as of the moment it was learned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fact {
    /// The wire at the slot is one of the types in `mask`.
    Mask { at: SlotRef, mask: u128 },
    /// Wire `a` sorts below `b` (`or_equal`: below or equal) iff `holds`.
    Order {
        a: SlotRef,
        b: SlotRef,
        or_equal: bool,
        holds: bool,
    },
}

impl Fact {
    fn touches(&self, stand: StandId) -> bool {
        match *self {
            Fact::Mask { at, .. } => at.stand == stand,
            Fact::Order { a, b, .. } => a.stand == stand || b.stand == stand,
        }
    }
}

/// One side of an order fact: a known wire or a variable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Operand {
    Known(WireId),
    Var(usize),
}

/// `lhs + delta <= rhs` over wire ids (ids are ordered like sort positions).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Le {
    lhs: Operand,
    rhs: Operand,
    delta: usize,
}

/// What is known about one slot of a row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlotKnowledge {
    /// The wire is known (own stand, cut, marked, peeked at, or named in a
    /// public claim).
    Known(WireId),
    /// A face-down wire of another seat: index into [`Knowledge::vars`].
    Unknown(usize),
}

/// Consecutive face-down wires of one stand between two known wires.
#[derive(Clone, Copy, Debug)]
struct Gap {
    start: usize,
    end: usize,
    lo: usize,
    hi: usize,
}

/// Deductions of one player about the face-down wires of the others.
#[derive(Clone, Debug)]
pub struct Knowledge<'a> {
    pub view: &'a View,
    /// Unseen copies per wire type (to be spread over the variables).
    pub unseen: Vec<u32>,
    /// Face-down wires on the stands of the other seats, by stand then slot.
    pub vars: Vec<Var>,
    /// Possible wire types per variable, one bit per wire id.
    pub domains: Vec<u128>,
    /// False if the view contradicts itself (never for a real game).
    pub consistent: bool,
    /// The known wire of every slot: what the view shows plus the slots that
    /// a public fact pins to one type.
    known: Vec<Vec<Option<WireId>>>,
    /// Variable of each slot (`usize::MAX` for known slots).
    var_of: Vec<Vec<usize>>,
    /// Variables of each stand: `start..end`.
    stand_vars: Vec<(usize, usize)>,
    gaps: Vec<Gap>,
    gap_of: Vec<usize>,
    /// Types a variable can take as a member of its gap's bag.
    allowed: Vec<u128>,
    /// Order facts that involve at least one variable.
    orders: Vec<Le>,
    /// Whether some fact binds single slots (so fills need [`Self::fill_ok`]).
    has_extra: bool,
}

impl<'a> Knowledge<'a> {
    /// Builds the knowledge of `view.player` and propagates the constraints.
    pub fn new(view: &'a View) -> Self {
        let n_types = view.wires.len();
        let me = view.player;
        let mut consistent = true;

        // What the view shows, plus the slots that public facts pin to one
        // type (the own wire named in a failed guess).
        let mut facts = replay(view);
        facts.extend(mark_facts(view));
        facts.extend(not_facts(view));
        let mut known: Vec<Vec<Option<WireId>>> = view
            .stands
            .iter()
            .map(|row| row.iter().map(|s| s.wire).collect())
            .collect();
        let mut pinned: Vec<Vec<u128>> = view
            .stands
            .iter()
            .map(|row| vec![below(n_types); row.len()])
            .collect();
        for fact in &facts {
            if let Fact::Mask { at, mask } = *fact {
                if known[at.stand][at.slot].is_none() {
                    pinned[at.stand][at.slot] &= mask;
                }
            }
        }
        for (st, row) in known.iter_mut().enumerate() {
            for (i, w) in row.iter_mut().enumerate() {
                if w.is_none() {
                    match pinned[st][i].count_ones() {
                        0 => consistent = false,
                        1 => *w = Some(lowest(pinned[st][i])),
                        _ => {}
                    }
                }
            }
        }

        let mut seen = vec![0u32; n_types];
        for w in known.iter().flatten().flatten() {
            seen[*w] += 1;
        }
        let mut unseen = vec![0u32; n_types];
        for (t, wt) in view.wires.iter().enumerate() {
            if seen[t] > wt.copies {
                consistent = false;
            }
            unseen[t] = wt.copies.saturating_sub(seen[t]);
        }
        let avail: u128 = (0..n_types)
            .filter(|&t| unseen[t] > 0)
            .fold(0, |m, t| m | bit(t));

        let mut vars = Vec::new();
        let mut domains = Vec::new();
        let mut var_of = Vec::new();
        let mut stand_vars = Vec::new();
        let mut gaps: Vec<Gap> = Vec::new();
        let mut gap_of = Vec::new();
        for (st, row) in known.iter().enumerate() {
            let start = vars.len();
            let mut of = vec![usize::MAX; row.len()];
            if view.owners[st] != me {
                // Everything here goes by rank in the sorted order of the row.
                let place = |rank: usize| view.modules.sorted_slot(st, rank);
                // Nearest known wire on the right of every rank.
                let mut right = vec![n_types - 1; row.len() + 1];
                for rank in (0..row.len()).rev() {
                    right[rank] = row[place(rank)].unwrap_or(right[rank + 1]);
                }
                let mut left = 0;
                let mut open = false;
                for (rank, &hi) in right.iter().take(row.len()).enumerate() {
                    let i = place(rank);
                    match row[i] {
                        Some(w) => {
                            left = w;
                            open = false;
                        }
                        None => {
                            if !open {
                                gaps.push(Gap {
                                    start: vars.len(),
                                    end: vars.len(),
                                    lo: left,
                                    hi,
                                });
                                open = true;
                            }
                            gaps.last_mut().expect("gap just opened").end += 1;
                            gap_of.push(gaps.len() - 1);
                            of[i] = vars.len();
                            vars.push(Var { stand: st, slot: i });
                            domains.push(avail & range(left, hi));
                        }
                    }
                }
            }
            stand_vars.push((start, vars.len()));
            var_of.push(of);
        }

        let mut k = Knowledge {
            view,
            unseen,
            vars,
            domains,
            consistent,
            known,
            var_of,
            stand_vars,
            gaps,
            gap_of,
            allowed: Vec::new(),
            orders: Vec::new(),
            has_extra: false,
        };
        k.apply_facts(&facts);
        k.propagate();
        if k.consistent {
            for g in k.gaps.iter_mut() {
                g.lo = lowest(k.domains[g.start]);
                g.hi = highest(k.domains[g.end - 1]);
            }
            k.allowed = k
                .gap_of
                .iter()
                .map(|&g| avail & range(k.gaps[g].lo, k.gaps[g].hi))
                .collect();
        }
        k
    }

    /// The operand of a slot: a known wire or its variable.
    fn operand(&self, r: SlotRef) -> Operand {
        match self.var_of[r.stand][r.slot] {
            usize::MAX => {
                Operand::Known(self.known[r.stand][r.slot].expect("known slots have a wire"))
            }
            i => Operand::Var(i),
        }
    }

    /// Narrows the domains with the public facts and keeps the order facts.
    fn apply_facts(&mut self, facts: &[Fact]) {
        for fact in facts {
            match *fact {
                Fact::Mask { at, mask } => {
                    if let Operand::Var(i) = self.operand(at) {
                        self.domains[i] &= mask;
                        self.has_extra = true;
                    }
                }
                Fact::Order {
                    a,
                    b,
                    or_equal,
                    holds,
                } => {
                    let (a, b) = (self.operand(a), self.operand(b));
                    if matches!((a, b), (Operand::Known(_), Operand::Known(_))) {
                        continue;
                    }
                    // a < b: a + 1 <= b; a <= b: a + 0 <= b; the negations
                    // swap the sides: a >= b, and a > b: b + 1 <= a.
                    let le = match (holds, or_equal) {
                        (true, false) => Le {
                            lhs: a,
                            rhs: b,
                            delta: 1,
                        },
                        (true, true) => Le {
                            lhs: a,
                            rhs: b,
                            delta: 0,
                        },
                        (false, false) => Le {
                            lhs: b,
                            rhs: a,
                            delta: 0,
                        },
                        (false, true) => Le {
                            lhs: b,
                            rhs: a,
                            delta: 1,
                        },
                    };
                    self.orders.push(le);
                    self.has_extra = true;
                }
            }
        }
    }

    fn operand_domain(&self, op: Operand) -> u128 {
        match op {
            Operand::Known(w) => bit(w),
            Operand::Var(i) => self.domains[i],
        }
    }

    /// Whether the log holds facts that bind single slots, which the sampler
    /// does not enforce (see [`Self::fill_ok`]).
    pub fn has_facts(&self) -> bool {
        self.has_extra
    }

    /// Whether `fill` (one wire per variable, gap-sorted) satisfies the facts
    /// that the sampler does not enforce itself. Always true without facts.
    pub fn fill_ok(&self, fill: &[WireId]) -> bool {
        if !self.has_extra {
            return true;
        }
        if fill
            .iter()
            .zip(&self.domains)
            .any(|(&t, &d)| d & bit(t) == 0)
        {
            return false;
        }
        let value = |op: Operand| match op {
            Operand::Known(w) => w,
            Operand::Var(i) => fill[i],
        };
        self.orders
            .iter()
            .all(|le| value(le.lhs) + le.delta <= value(le.rhs))
    }

    /// What is known about slot `slot` of stand `stand`.
    pub fn slot(&self, stand: StandId, slot: usize) -> SlotKnowledge {
        match self.var_of[stand][slot] {
            usize::MAX => {
                SlotKnowledge::Known(self.known[stand][slot].expect("known slots have a wire"))
            }
            i => SlotKnowledge::Unknown(i),
        }
    }

    /// Tightens the domains to a fixed point (or flags an inconsistency).
    fn propagate(&mut self) {
        if !self.consistent {
            return;
        }
        let n_types = self.view.wires.len();
        let pool: u32 = self.unseen.iter().sum();
        if pool as usize != self.vars.len() || self.domains.contains(&0) {
            self.consistent = false;
            return;
        }
        for _ in 0..64 {
            let mut changed = false;
            // Sorted rows: the lowest possible type grows left to right, the
            // highest shrinks right to left.
            for &(start, end) in &self.stand_vars {
                let mut lo = 0;
                for i in start..end {
                    let d = self.domains[i] & !below(lo);
                    if d == 0 {
                        self.consistent = false;
                        return;
                    }
                    lo = lowest(d);
                    changed |= d != self.domains[i];
                    self.domains[i] = d;
                }
                let mut hi = n_types - 1;
                for i in (start..end).rev() {
                    let d = self.domains[i] & below(hi + 1);
                    if d == 0 {
                        self.consistent = false;
                        return;
                    }
                    hi = highest(d);
                    changed |= d != self.domains[i];
                    self.domains[i] = d;
                }
            }
            // Copy counts.
            for t in 0..n_types {
                let unseen = self.unseen[t] as usize;
                if unseen == 0 {
                    continue;
                }
                let b = bit(t);
                let forced = self.domains.iter().filter(|&&d| d == b).count();
                let candidates = self.domains.iter().filter(|&&d| d & b != 0).count();
                if forced > unseen || candidates < unseen {
                    self.consistent = false;
                    return;
                }
                if forced == unseen {
                    for d in self.domains.iter_mut().filter(|d| **d != b && **d & b != 0) {
                        *d &= !b;
                        changed = true;
                    }
                } else if candidates == unseen {
                    for d in self.domains.iter_mut().filter(|d| **d & b != 0 && **d != b) {
                        *d = b;
                        changed = true;
                    }
                }
            }
            // Order facts: lhs + delta <= rhs.
            for j in 0..self.orders.len() {
                let Le { lhs, rhs, delta } = self.orders[j];
                let (dl, dr) = (self.operand_domain(lhs), self.operand_domain(rhs));
                if dl == 0 || dr == 0 || highest(dr) < delta {
                    self.consistent = false;
                    return;
                }
                let new_l = dl & below(highest(dr) - delta + 1);
                let new_r = dr & !below(lowest(dl) + delta);
                if new_l == 0 || new_r == 0 {
                    self.consistent = false;
                    return;
                }
                if let Operand::Var(i) = lhs {
                    changed |= new_l != dl;
                    self.domains[i] = new_l;
                }
                if let Operand::Var(i) = rhs {
                    changed |= new_r != dr;
                    self.domains[i] = new_r;
                }
            }
            if self.domains.contains(&0) {
                self.consistent = false;
                return;
            }
            if !changed {
                return;
            }
        }
    }

    /// A first valid matching of cards to variables (a bag per gap, in
    /// variable order), by earliest deadline first. `None` if there is none.
    fn first_matching(&self) -> Option<Vec<WireId>> {
        let mut room: Vec<usize> = self.gaps.iter().map(|g| g.end - g.start).collect();
        let mut next: Vec<usize> = self.gaps.iter().map(|g| g.start).collect();
        let mut cur = vec![usize::MAX; self.vars.len()];
        for (t, &copies) in self.unseen.iter().enumerate() {
            for _ in 0..copies {
                let mut pick: Option<usize> = None;
                for (g, gap) in self.gaps.iter().enumerate() {
                    if room[g] > 0
                        && gap.lo <= t
                        && t <= gap.hi
                        && pick.is_none_or(|p| gap.hi < self.gaps[p].hi)
                    {
                        pick = Some(g);
                    }
                }
                let g = pick?;
                cur[next[g]] = t;
                next[g] += 1;
                room[g] -= 1;
            }
        }
        Some(cur)
    }

    /// Starts a sampler. `None` if no fill is consistent with the view.
    pub fn chain(&self, rng: &mut Rng) -> Option<Chain> {
        if !self.consistent {
            return None;
        }
        let cur = self.first_matching()?;
        let mut chain = Chain { cur };
        chain.step(self, rng, BURN_IN * self.vars.len());
        Some(chain)
    }

    /// One fill per face-down wire (in [`Knowledge::vars`] order). For a view
    /// that no game could have produced there may be no consistent fill: then
    /// the row order is given up.
    pub fn sample_or_best_effort(&self, rng: &mut Rng) -> Vec<WireId> {
        let mut out = Vec::new();
        if let Some(mut chain) = self.chain(rng) {
            chain.fill(self, &mut out);
            // Facts bound to single slots are enforced by rejection.
            for _ in 0..FILTER_TRIES {
                if self.fill_ok(&out) {
                    break;
                }
                chain.step(self, rng, THINNING * self.vars.len());
                chain.fill(self, &mut out);
            }
            return out;
        }
        if let Some(mut cur) = self.consistent.then(|| self.first_matching()).flatten() {
            for g in &self.gaps {
                cur[g.start..g.end].sort_unstable();
            }
            return cur;
        }
        let mut pool: Vec<WireId> = Vec::new();
        for (t, &n) in self.unseen.iter().enumerate() {
            pool.extend(std::iter::repeat_n(t, n as usize));
        }
        rng.shuffle(&mut pool);
        pool.resize(self.vars.len(), 0);
        pool
    }
}

/// Facts from the tokens whose wire the view hides: a setup mark under
/// `mark_value: adjacent` shows a value one off at most, so the wire is not
/// assumed to equal the mark. The slots come from the current view, so these
/// facts never go stale when a stand is sorted again.
fn mark_facts(view: &View) -> Vec<Fact> {
    let n_types = view.wires.len();
    let mut facts = Vec::new();
    for (stand, row) in view.stands.iter().enumerate() {
        for (slot, s) in row.iter().enumerate() {
            let Some(mark) = s.mark else { continue };
            if s.wire.is_some() || mark.exact {
                continue;
            }
            let Some(shown) = view.wires[mark.value].value else {
                continue;
            };
            let mask = (0..n_types)
                .filter(|&t| view.wires[t].value.is_some_and(|v| v.abs_diff(shown) <= 1))
                .fold(0, |m, t| m | bit(t));
            facts.push(Fact::Mask {
                at: SlotRef { stand, slot },
                mask,
            });
        }
    }
    facts
}

/// Facts from the `not X` marks of `value_die`. Like [`mark_facts`] they sit
/// on the current slots.
fn not_facts(view: &View) -> Vec<Fact> {
    let n_types = view.wires.len();
    let mut facts = Vec::new();
    for (stand, row) in view.stands.iter().enumerate() {
        for (slot, s) in row.iter().enumerate() {
            if s.not_values == 0 {
                continue;
            }
            let mask = (0..n_types)
                .filter(|&t| {
                    view.wires[t]
                        .value
                        .is_none_or(|v| v >= 64 || s.not_values & (1 << v) == 0)
                })
                .fold(0, |m, t| m | bit(t));
            facts.push(Fact::Mask {
                at: SlotRef { stand, slot },
                mask,
            });
        }
    }
    facts
}

/// Replays the public log into the facts bound to slots (as of the moment
/// they were learned). Slots that a fact pins to one type are treated as
/// known by [`Knowledge::new`].
fn replay(view: &View) -> Vec<Fact> {
    let n_types = view.wires.len();
    let all = below(n_types);
    // Types a token can no longer be placed on: the pool is empty. Pools only
    // shrink, so a type that is empty now was empty whenever a token failed to
    // appear.
    let pool_empty = (0..n_types)
        .filter(|&t| view.wires[t].value.is_some() && view.tokens_left[t] == 0)
        .fold(0, |m, t| m | bit(t));
    let mut facts: Vec<Fact> = Vec::new();
    // A failed pointing at `target` that named `named` types.
    let miss = |facts: &mut Vec<Fact>, target: SlotRef, named: u128, no_token: bool| {
        // With a token the slot is known and the fact is moot.
        facts.push(Fact::Mask {
            at: target,
            mask: all & !named,
        });
        if no_token {
            facts.push(Fact::Mask {
                at: target,
                mask: pool_empty,
            });
        }
    };
    for ev in &view.log {
        match *ev {
            Event::Guess {
                target,
                own,
                wire,
                hit,
                no_token,
                ..
            } => {
                if !hit {
                    // The named own wire is public, and so is the type.
                    let named = wire.map_or(0, bit);
                    miss(&mut facts, target, named, no_token);
                    // `own` is hidden from other seats on a miss.
                    if let (Some(w), Some(own)) = (wire, own) {
                        facts.push(Fact::Mask {
                            at: own,
                            mask: bit(w),
                        });
                    }
                }
            }
            Event::DoubleGuess {
                target,
                own,
                wires,
                hit,
                cut,
                no_token,
                ..
            } => {
                if let Some(named) = wires {
                    // The own wire that was not cut is public with its type.
                    for (o, w) in own.into_iter().zip(named) {
                        if let (Some(o), false) = (o, hit && cut == Some(w)) {
                            facts.push(Fact::Mask {
                                at: o,
                                mask: bit(w),
                            });
                        }
                    }
                }
                if !hit {
                    let named = wires.map_or(0, |w| bit(w[0]) | bit(w[1]));
                    miss(&mut facts, target, named, no_token);
                }
            }
            Event::DoubleDetector {
                a,
                b,
                own,
                wire,
                hit,
                cut,
                no_token,
                ..
            } => {
                if !hit {
                    let named = wire.map_or(0, bit);
                    miss(&mut facts, a, named, no_token);
                    if let Some(w) = wire {
                        facts.push(Fact::Mask {
                            at: b,
                            mask: all & !bit(w),
                        });
                        if let Some(own) = own {
                            facts.push(Fact::Mask {
                                at: own,
                                mask: bit(w),
                            });
                        }
                    }
                } else if let (Some(c), Some(w)) = (cut, wire) {
                    // The lower index is cut when both match: a wire below
                    // the cut one is not of the named type.
                    let other = if c == a { b } else { a };
                    if other.slot < c.slot {
                        facts.push(Fact::Mask {
                            at: other,
                            mask: all & !bit(w),
                        });
                    }
                }
            }
            Event::Announce { own, wire, .. } => {
                // Said aloud; with an empty pool no token marks the wire.
                facts.push(Fact::Mask {
                    at: own,
                    mask: bit(wire),
                });
            }
            Event::Parity {
                target,
                modulus,
                residue,
                ..
            } => {
                let mask = (0..n_types)
                    .filter(|&t| view.wires[t].value.map(|v| v % modulus) == residue)
                    .fold(0, |m, t| m | bit(t));
                facts.push(Fact::Mask { at: target, mask });
            }
            Event::Compare {
                a,
                b,
                or_equal,
                holds,
                ..
            } => facts.push(Fact::Order {
                a,
                b,
                or_equal,
                holds,
            }),
            Event::Swap { a, b, .. } => {
                // Both stands were sorted again: their slots changed.
                facts.retain(|f| !f.touches(a.stand) && !f.touches(b.stand));
            }
            // The two wires changed places: what is known about them too.
            Event::Crossed { a: x, b: y } => {
                let moved = |r: &mut SlotRef| {
                    if *r == x {
                        *r = y;
                    } else if *r == y {
                        *r = x;
                    }
                };
                for fact in &mut facts {
                    match fact {
                        Fact::Mask { at, .. } => moved(at),
                        Fact::Order { a, b, .. } => {
                            moved(a);
                            moved(b);
                        }
                    }
                }
            }
            // A forgiven wrong declaration: the wire does not end the game.
            Event::Declare {
                target,
                hit: false,
                no_token,
                ..
            } => {
                let hazards = (0..n_types)
                    .filter(|&t| view.wires[t].ends_game_on_cut)
                    .fold(0, |m, t| m | bit(t));
                miss(&mut facts, target, hazards, no_token);
            }
            // A setup mark pins nothing here: under `exact` the view shows the
            // wire, under `adjacent` see `mark_facts`.
            Event::Mark { .. }
            | Event::SoloCut { .. }
            | Event::Peek { .. }
            | Event::Absorb { .. }
            // The wire of a hit or of a mine is cut, so the view shows it.
            | Event::Declare { .. }
            | Event::Mine { .. }
            // Turn rules and events: their facts are in the view itself.
            | Event::Roll { .. }
            | Event::Pass { .. }
            | Event::NoTaker { .. }
            | Event::Bet { .. }
            | Event::FreeGuess { .. }
            | Event::FreeToken { .. }
            | Event::Fuse
            | Event::Ability { .. }
            | Event::StandSwap { .. } => {}
        }
    }
    facts
}

/// A random walk over the valid fills of a [`Knowledge`].
///
/// The state is the bag of cards of every gap; two cards in different gaps
/// swap places when both gaps accept the other card. Proposals are
/// symmetric, so the walk is uniform over the valid matchings of the unseen
/// cards to the places.
#[derive(Clone, Debug)]
pub struct Chain {
    cur: Vec<WireId>,
}

impl Chain {
    /// Makes `proposals` random swap proposals.
    pub fn step(&mut self, k: &Knowledge, rng: &mut Rng, proposals: usize) {
        let v = self.cur.len();
        if v < 2 {
            return;
        }
        for _ in 0..proposals {
            let a = rng.below(v);
            let b = rng.below(v);
            let (ta, tb) = (self.cur[a], self.cur[b]);
            if ta == tb || k.allowed[a] & bit(tb) == 0 || k.allowed[b] & bit(ta) == 0 {
                continue;
            }
            self.cur.swap(a, b);
        }
    }

    /// The current fill: the bag of every gap sorted into its row order, one
    /// wire per variable in [`Knowledge::vars`] order.
    pub fn fill(&self, k: &Knowledge, out: &mut Vec<WireId>) {
        out.clear();
        out.extend_from_slice(&self.cur);
        for g in &k.gaps {
            out[g.start..g.end].sort_unstable();
        }
    }
}
