//! What one player can deduce about the face-down wires of the others.
//!
//! A [`Knowledge`] is built from a [`View`]. Every face-down wire of another
//! seat is a variable with a *domain*: the set of wire types it can still be.
//! The domains come from
//!
//! - the sorted rows: a wire lies between its known neighbours (cut or
//!   marked wires) and the wires next to it are not in descending order,
//! - copy counts: a type with no unseen copy left cannot appear, and when
//!   the unseen copies of a type equal the number of variables that can take
//!   it (or that can only be it), they are fixed,
//! - public claims: whoever failed a guess named a type they hold,
//! - public facts of equipment and rules: the parity (residue) of a wire, the
//!   order of two wires (`compare`), a wire that is not the type named in a
//!   failed guess that left no token (`hidden_tokens`), and wires peeked at.
//!   A `swap_wires` re-sorts two rows, so it makes the earlier slot-bound
//!   facts and claims of those two seats stale: they are dropped.
//!
//! The domains are exact for what the bot needs most: a guess whose slot has
//! a single possible type is certain.
//!
//! For probabilities, [`Knowledge::chain`] samples full fills consistent with
//! all constraints. The face-down wires between two known wires of a row (a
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

use crate::game::{Event, SlotRef, View, WireId};
use engine::{PlayerId, Rng};

/// Tries to place the claims before giving them up.
const CLAIM_TRIES: usize = 64;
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

/// A face-down wire of another seat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Var {
    pub player: PlayerId,
    pub slot: usize,
}

/// A seat holds at least `need` face-down wires of type `wire` that are not
/// marked yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Claim {
    pub player: PlayerId,
    pub wire: WireId,
    pub need: u32,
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
    fn touches(&self, player: PlayerId) -> bool {
        match *self {
            Fact::Mask { at, .. } => at.player == player,
            Fact::Order { a, b, .. } => a.player == player || b.player == player,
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
    /// The wire is known (own row, cut or marked).
    Known(WireId),
    /// A face-down wire of another seat: index into [`Knowledge::vars`].
    Unknown(usize),
}

/// Consecutive face-down wires of one row between two known wires.
#[derive(Clone, Copy, Debug)]
struct Gap {
    player: PlayerId,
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
    /// Face-down wires of the other seats, by seat then slot.
    pub vars: Vec<Var>,
    /// Possible wire types per variable, one bit per wire id.
    pub domains: Vec<u128>,
    pub claims: Vec<Claim>,
    /// False if the view contradicts itself (never for a real game).
    pub consistent: bool,
    /// Variable of each slot (`usize::MAX` for known slots).
    var_of: Vec<Vec<usize>>,
    /// Variables of each seat: `start..end`.
    seat_vars: Vec<(usize, usize)>,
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

        let mut seen = vec![0u32; n_types];
        for row in &view.rows {
            for s in row {
                if let Some(w) = s.wire {
                    seen[w] += 1;
                }
            }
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
        let mut seat_vars = Vec::new();
        let mut gaps: Vec<Gap> = Vec::new();
        let mut gap_of = Vec::new();
        for (p, row) in view.rows.iter().enumerate() {
            let start = vars.len();
            let mut of = vec![usize::MAX; row.len()];
            if p != me {
                // Nearest known wire on the right of every slot.
                let mut right = vec![n_types - 1; row.len() + 1];
                for i in (0..row.len()).rev() {
                    right[i] = row[i].wire.unwrap_or(right[i + 1]);
                }
                let mut left = 0;
                let mut open = false;
                for (i, s) in row.iter().enumerate() {
                    match s.wire {
                        Some(w) => {
                            left = w;
                            open = false;
                        }
                        None => {
                            if !open {
                                gaps.push(Gap {
                                    player: p,
                                    start: vars.len(),
                                    end: vars.len(),
                                    lo: left,
                                    hi: right[i],
                                });
                                open = true;
                            }
                            gaps.last_mut().expect("gap just opened").end += 1;
                            gap_of.push(gaps.len() - 1);
                            of[i] = vars.len();
                            vars.push(Var { player: p, slot: i });
                            domains.push(avail & range(left, right[i]));
                        }
                    }
                }
            }
            seat_vars.push((start, vars.len()));
            var_of.push(of);
        }

        let mut k = Knowledge {
            view,
            unseen,
            vars,
            domains,
            claims: Vec::new(),
            consistent,
            var_of,
            seat_vars,
            gaps,
            gap_of,
            allowed: Vec::new(),
            orders: Vec::new(),
            has_extra: false,
        };
        let (claims, facts) = replay(view);
        k.claims = claims;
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
        match self.var_of[r.player][r.slot] {
            usize::MAX => Operand::Known(
                self.view.rows[r.player][r.slot]
                    .wire
                    .expect("known slots have a wire"),
            ),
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
    /// What is known about slot `slot` of seat `player`.
    pub fn slot(&self, player: PlayerId, slot: usize) -> SlotKnowledge {
        match self.var_of[player][slot] {
            usize::MAX => SlotKnowledge::Known(
                self.view.rows[player][slot]
                    .wire
                    .expect("known slots have a wire"),
            ),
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
            for &(start, end) in &self.seat_vars {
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
            // Claims.
            for c in &self.claims {
                let (start, end) = self.seat_vars[c.player];
                let b = bit(c.wire);
                let candidates = (start..end).filter(|&i| self.domains[i] & b != 0).count();
                if (candidates as u32) < c.need {
                    self.consistent = false;
                    return;
                }
                if candidates as u32 == c.need {
                    for i in start..end {
                        if self.domains[i] & b != 0 && self.domains[i] != b {
                            self.domains[i] = b;
                            changed = true;
                        }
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
    /// variable order): the claims are placed at random, the rest by
    /// earliest deadline first. `None` if there is none.
    fn first_matching(&self, rng: &mut Rng, with_claims: bool) -> Option<Vec<WireId>> {
        let tries = if with_claims && !self.claims.is_empty() {
            CLAIM_TRIES
        } else {
            1
        };
        'attempt: for _ in 0..tries {
            let mut pool = self.unseen.clone();
            let mut room: Vec<usize> = self.gaps.iter().map(|g| g.end - g.start).collect();
            let mut next: Vec<usize> = self.gaps.iter().map(|g| g.start).collect();
            let mut cur = vec![usize::MAX; self.vars.len()];
            if with_claims {
                for c in &self.claims {
                    for _ in 0..c.need {
                        if pool[c.wire] == 0 {
                            continue 'attempt;
                        }
                        let mut pick = None;
                        let mut count = 0;
                        for (g, gap) in self.gaps.iter().enumerate() {
                            if gap.player == c.player
                                && room[g] > 0
                                && (gap.lo..=gap.hi).contains(&c.wire)
                            {
                                count += 1;
                                if rng.below(count) == 0 {
                                    pick = Some(g);
                                }
                            }
                        }
                        let Some(g) = pick else { continue 'attempt };
                        cur[next[g]] = c.wire;
                        next[g] += 1;
                        room[g] -= 1;
                        pool[c.wire] -= 1;
                    }
                }
            }
            for (t, &copies) in pool.iter().enumerate() {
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
                    let Some(g) = pick else { continue 'attempt };
                    cur[next[g]] = t;
                    next[g] += 1;
                    room[g] -= 1;
                }
            }
            return Some(cur);
        }
        None
    }

    /// Starts a sampler. `None` if no fill is consistent with the view.
    pub fn chain(&self, rng: &mut Rng) -> Option<Chain> {
        if !self.consistent {
            return None;
        }
        let cur = self.first_matching(rng, true)?;
        let claim_count = self
            .claims
            .iter()
            .map(|c| {
                let (start, end) = self.seat_vars[c.player];
                (start..end).filter(|&i| cur[i] == c.wire).count() as u32
            })
            .collect();
        let mut chain = Chain { cur, claim_count };
        chain.step(self, rng, BURN_IN * self.vars.len());
        Some(chain)
    }

    /// One fill per face-down wire (in [`Knowledge::vars`] order). For a view
    /// that no game could have produced there may be no consistent fill: then
    /// the claims, and as a last resort the row order, are given up.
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
        if let Some(mut cur) = self
            .consistent
            .then(|| self.first_matching(rng, false))
            .flatten()
        {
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

/// Replays the public log: the claims of other seats (the wire named in each
/// failed guess was held uncut by the actor at that time) and the facts bound
/// to slots.
fn replay(view: &View) -> (Vec<Claim>, Vec<Fact>) {
    let n_types = view.wires.len();
    let all = below(n_types);
    let mut cut_by = vec![vec![0u32; n_types]; view.rows.len()];
    let mut raw: Vec<(PlayerId, WireId, u32)> = Vec::new();
    let mut facts: Vec<Fact> = Vec::new();
    for ev in &view.log {
        match *ev {
            Event::Guess {
                actor,
                target,
                slot,
                wire,
                hit,
            } => match (hit, wire) {
                (true, Some(w)) => {
                    cut_by[actor][w] += 1;
                    cut_by[target][w] += 1;
                }
                (false, Some(w)) => {
                    raw.push((actor, w, cut_by[actor][w]));
                    // With a token the slot is known and the fact is moot.
                    facts.push(Fact::Mask {
                        at: SlotRef {
                            player: target,
                            slot,
                        },
                        mask: all & !bit(w),
                    });
                }
                _ => {}
            },
            Event::SoloCut { actor, wire, count } => cut_by[actor][wire] += count,
            Event::DoubleGuess {
                actor,
                target,
                slot,
                wires,
                hit,
                cut,
            } => {
                if let Some(named) = wires {
                    for w in named {
                        if hit && cut == Some(w) {
                            continue;
                        }
                        raw.push((actor, w, cut_by[actor][w]));
                    }
                    if !hit {
                        facts.push(Fact::Mask {
                            at: SlotRef {
                                player: target,
                                slot,
                            },
                            mask: named.iter().fold(all, |m, &w| m & !bit(w)),
                        });
                    }
                }
                if let (true, Some(w)) = (hit, cut) {
                    cut_by[actor][w] += 1;
                    cut_by[target][w] += 1;
                }
            }
            Event::Parity {
                target,
                slot,
                modulus,
                residue,
                ..
            } => {
                let mask = (0..n_types)
                    .filter(|&t| view.wires[t].value.map(|v| v % modulus) == residue)
                    .fold(0, |m, t| m | bit(t));
                facts.push(Fact::Mask {
                    at: SlotRef {
                        player: target,
                        slot,
                    },
                    mask,
                });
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
                // Both rows were sorted again: slots and holdings changed.
                facts.retain(|f| !f.touches(a.player) && !f.touches(b.player));
                raw.retain(|&(p, _, _)| p != a.player && p != b.player);
            }
            Event::Announce { .. } | Event::Peek { .. } | Event::Absorb { .. } => {}
        }
    }
    let mut claims: Vec<Claim> = Vec::new();
    for (player, wire, cut_before) in raw {
        if player == view.player {
            continue;
        }
        // total >= cut_before + 1, where total = cut + marked + face-down.
        let known = view.rows[player]
            .iter()
            .filter(|s| s.wire == Some(wire))
            .count() as i64;
        let need = cut_before as i64 + 1 - known;
        if need <= 0 {
            continue;
        }
        let need = need as u32;
        match claims
            .iter_mut()
            .find(|c| c.player == player && c.wire == wire)
        {
            Some(c) => c.need = c.need.max(need),
            None => claims.push(Claim { player, wire, need }),
        }
    }
    (claims, facts)
}

/// A random walk over the valid fills of a [`Knowledge`].
///
/// The state is the bag of cards of every gap; two cards in different gaps
/// swap places when both gaps accept the other card and no claim breaks.
/// Proposals are symmetric, so the walk is uniform over the valid matchings
/// of the unseen cards to the places.
#[derive(Clone, Debug)]
pub struct Chain {
    cur: Vec<WireId>,
    claim_count: Vec<u32>,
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
            let (pa, pb) = (k.vars[a].player, k.vars[b].player);
            // Change of every claim's count if the cards swap places.
            let delta = |c: &Claim| {
                let mut d = 0;
                if pa == c.player {
                    d += i32::from(tb == c.wire) - i32::from(ta == c.wire);
                }
                if pb == c.player {
                    d += i32::from(ta == c.wire) - i32::from(tb == c.wire);
                }
                d
            };
            let broken = k.claims.iter().zip(&self.claim_count).any(|(c, &n)| {
                let d = delta(c);
                d < 0 && ((n as i32 + d) as u32) < c.need
            });
            if broken {
                continue;
            }
            for (c, n) in k.claims.iter().zip(self.claim_count.iter_mut()) {
                *n = (*n as i32 + delta(c)) as u32;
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
