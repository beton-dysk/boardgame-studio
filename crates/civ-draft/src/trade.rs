//! Paying resource costs: own production, then buying from the neighbours.

use crate::data::{card, wonder, Cost, Effect, Resources, Side, NUM_RESOURCES};
use crate::game::CivDraft;
use engine::PlayerId;
use std::collections::BTreeSet;

/// Base price of one resource bought from a neighbour.
pub const TRADE_PRICE: u16 = 2;
/// Price with a trade discount.
pub const DISCOUNT_PRICE: u16 = 1;

/// Production of one player: fixed units per resource plus "one of" choices.
/// Each choice lists alternative bundles (units per resource id); the owner,
/// or a neighbour buying from it, uses one bundle per turn.
#[derive(Clone, Debug, Default)]
pub struct Production<'a> {
    pub fixed: [u16; NUM_RESOURCES],
    pub choices: Vec<&'a [Resources]>,
}

impl<'a> Production<'a> {
    /// Adds the options of a `produce` effect: a single bundle is fixed
    /// production, several bundles are one choice.
    pub fn add_options(&mut self, options: &'a [Resources]) {
        if let [bundle] = options {
            for (f, &n) in self.fixed.iter_mut().zip(bundle) {
                *f += n as u16;
            }
        } else {
            self.choices.push(options);
        }
    }

    /// Adds `e` if it is a `produce` effect (and tradeable, with
    /// `tradeable_only`); other effects are ignored.
    pub fn add_effect(&mut self, e: &'a Effect, tradeable_only: bool) {
        if let Effect::Produce { options, tradeable } = e {
            if *tradeable || !tradeable_only {
                self.add_options(options);
            }
        }
    }
}

/// Production of `p`. With `tradeable_only`, only what neighbours may buy:
/// the wonder's base resource and brown/grey cards.
pub fn production(g: &CivDraft, p: PlayerId, tradeable_only: bool) -> Production<'static> {
    let ps = &g.players[p];
    let mut prod = Production::default();
    prod.fixed[wonder(ps.wonder).resource as usize] += 1;
    for &c in &ps.built {
        for e in &card(c).effects {
            prod.add_effect(e, tradeable_only);
        }
    }
    if !tradeable_only {
        for e in g.stage_effects(p) {
            prod.add_effect(e, false);
        }
    }
    prod
}

/// Price `p` pays per unit of each resource bought from the `side` neighbour.
pub fn prices(g: &CivDraft, p: PlayerId, side: Side) -> [u16; NUM_RESOURCES] {
    let mut out = [TRADE_PRICE; NUM_RESOURCES];
    for e in g.effects(p) {
        if let Effect::TradeDiscount { resources, sides } = e {
            if sides.contains(&side) {
                for &r in resources {
                    out[r as usize] = DISCOUNT_PRICE;
                }
            }
        }
    }
    out
}

fn is_zero(need: &Resources) -> bool {
    need.iter().all(|&n| n == 0)
}

/// Whether `bundle` covers at least one unit of `need`.
fn helps(bundle: &Resources, need: &Resources) -> bool {
    bundle.iter().zip(need).any(|(&b, &n)| b > 0 && n > 0)
}

/// Whether any bundle of a choice covers at least one unit of `need`.
fn choice_helps(options: &[Resources], need: &Resources) -> bool {
    options.iter().any(|o| helps(o, need))
}

/// Collects every residual need after using some subset of choice producers
/// (each with one of its bundles).
fn own_residuals(
    choices: &[&[Resources]],
    i: usize,
    need: &mut Resources,
    out: &mut BTreeSet<Resources>,
) {
    if i == choices.len() || is_zero(need) {
        out.insert(*need);
        return;
    }
    own_residuals(choices, i + 1, need, out);
    for option in choices[i] {
        if helps(option, need) {
            let saved = *need;
            for (n, &b) in need.iter_mut().zip(option) {
                *n = n.saturating_sub(b);
            }
            own_residuals(choices, i + 1, need, out);
            *need = saved;
        }
    }
}

/// The neighbours' tradeable production and the prices paid to them.
#[derive(Clone, Debug, Default)]
pub struct Neighbours<'a> {
    pub left: Production<'a>,
    pub right: Production<'a>,
    /// Price per unit of each resource bought from the left and the right
    /// neighbour.
    pub prices: [[u16; NUM_RESOURCES]; 2],
}

struct Market<'a> {
    /// (side index, bundles) of each neighbour choice producer.
    choices: Vec<(usize, &'a [Resources])>,
    fixed: [[u16; NUM_RESOURCES]; 2],
    price: [[u16; NUM_RESOURCES]; 2],
    budget: u16,
}

/// A partial purchase from one bundle of a neighbour choice producer.
struct Part<'b> {
    /// Index of the choice producer.
    choice: usize,
    /// Side index of the neighbour.
    side: usize,
    bundle: &'b Resources,
}

impl Market<'_> {
    fn buy(&self, i: usize, need: &mut Resources, cost: [u16; 2], out: &mut BTreeSet<(u16, u16)>) {
        if cost[0] + cost[1] > self.budget {
            return;
        }
        if i == self.choices.len() || is_zero(need) {
            self.buy_fixed(0, need, cost, out);
            return;
        }
        let (side, options) = self.choices[i];
        self.buy(i + 1, need, cost, out);
        for bundle in options {
            if helps(bundle, need) {
                let part = Part {
                    choice: i,
                    side,
                    bundle,
                };
                self.buy_part(&part, 0, false, need, cost, out);
            }
        }
    }

    /// Buys any number of units of each needed resource of `part.bundle`,
    /// from resource `r` on, then moves to the next choice producer if at
    /// least one unit was bought. Partial buys matter: the rest may be
    /// cheaper from the other neighbour.
    fn buy_part(
        &self,
        part: &Part,
        mut r: usize,
        bought: bool,
        need: &mut Resources,
        cost: [u16; 2],
        out: &mut BTreeSet<(u16, u16)>,
    ) {
        if cost[0] + cost[1] > self.budget {
            return;
        }
        while r < NUM_RESOURCES && part.bundle[r].min(need[r]) == 0 {
            r += 1;
        }
        if r == NUM_RESOURCES {
            if bought {
                self.buy(part.choice + 1, need, cost, out);
            }
            return;
        }
        let s = part.side;
        self.buy_part(part, r + 1, bought, need, cost, out);
        for k in 1..=part.bundle[r].min(need[r]) {
            need[r] -= k;
            let mut c = cost;
            c[s] += k as u16 * self.price[s][r];
            self.buy_part(part, r + 1, true, need, c, out);
            need[r] += k;
        }
    }

    fn buy_fixed(
        &self,
        r: usize,
        need: &Resources,
        cost: [u16; 2],
        out: &mut BTreeSet<(u16, u16)>,
    ) {
        if cost[0] + cost[1] > self.budget {
            return;
        }
        if r == NUM_RESOURCES {
            out.insert((cost[0], cost[1]));
            return;
        }
        let k = need[r] as u16;
        for from_left in 0..=k.min(self.fixed[0][r]) {
            let from_right = k - from_left;
            if from_right <= self.fixed[1][r] {
                let c = [
                    cost[0] + from_left * self.price[0][r],
                    cost[1] + from_right * self.price[1][r],
                ];
                self.buy_fixed(r + 1, need, c, out);
            }
        }
    }
}

/// Ways `p` can pay `cost`, as coins paid to the (left, right) neighbour.
///
/// Only Pareto-minimal options are returned (no option pays at least as much
/// to both neighbours as another). Every option is affordable together with
/// the cost's own coins. Empty if the cost cannot be paid.
pub fn payment_options(g: &CivDraft, p: PlayerId, cost: &Cost) -> Vec<(u8, u8)> {
    let own = production(g, p, false);
    payment_options_with(g.players[p].coins, cost, &own, || Neighbours {
        left: production(g, g.left(p), true),
        right: production(g, g.right(p), true),
        prices: [prices(g, p, Side::Left), prices(g, p, Side::Right)],
    })
}

/// [`payment_options`] for explicit production: a player with `coins` and
/// `own` production. `neighbours` is only called when the own production
/// does not cover the cost.
pub fn payment_options_with<'a>(
    coins: i32,
    cost: &Cost,
    own: &Production<'a>,
    neighbours: impl FnOnce() -> Neighbours<'a>,
) -> Vec<(u8, u8)> {
    if coins < cost.coins as i32 {
        return Vec::new();
    }
    let budget = (coins - cost.coins as i32) as u16;
    let mut need = cost.resources;
    for r in 0..NUM_RESOURCES {
        need[r] = (need[r] as u16).saturating_sub(own.fixed[r]) as u8;
    }
    if is_zero(&need) {
        return vec![(0, 0)];
    }
    // Only choice producers that can help matter.
    let own_choices: Vec<&[Resources]> = own
        .choices
        .iter()
        .copied()
        .filter(|o| choice_helps(o, &need))
        .collect();
    let mut residuals = BTreeSet::new();
    own_residuals(&own_choices, 0, &mut need, &mut residuals);
    if residuals.iter().any(is_zero) {
        return vec![(0, 0)];
    }

    let n = neighbours();
    let mut choices: Vec<(usize, &[Resources])> = Vec::new();
    for (side, prod) in [&n.left, &n.right].into_iter().enumerate() {
        choices.extend(
            prod.choices
                .iter()
                .filter(|o| choice_helps(o, &need))
                .map(|&o| (side, o)),
        );
    }
    let market = Market {
        choices,
        fixed: [n.left.fixed, n.right.fixed],
        price: n.prices,
        budget,
    };
    let mut found = BTreeSet::new();
    for residual in residuals {
        let mut need = residual;
        market.buy(0, &mut need, [0, 0], &mut found);
    }
    let all: Vec<(u16, u16)> = found.into_iter().collect();
    all.iter()
        .filter(|&&(l, r)| {
            !all.iter()
                .any(|&(l2, r2)| l2 <= l && r2 <= r && (l2, r2) != (l, r))
        })
        .map(|&(l, r)| (l as u8, r as u8))
        .collect()
}
