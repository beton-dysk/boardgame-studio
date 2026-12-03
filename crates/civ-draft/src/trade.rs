//! Paying resource costs: own production, then buying from the neighbours.

use crate::data::{card, wonder, Cost, Effect, Resources, Side, NUM_RESOURCES};
use crate::game::CivDraft;
use engine::PlayerId;
use std::collections::BTreeSet;

/// Base price of one resource bought from a neighbour.
pub const TRADE_PRICE: u16 = 2;
/// Price with a trade discount.
pub const DISCOUNT_PRICE: u16 = 1;

/// Production of one player: fixed units per resource plus "one of" choices
/// (bitmasks of resource ids).
#[derive(Clone, Debug, Default)]
pub struct Production {
    pub fixed: [u16; NUM_RESOURCES],
    pub choices: Vec<u8>,
}

impl Production {
    fn add(&mut self, resources: &[u8], amount: u8) {
        if let [r] = resources {
            self.fixed[*r as usize] += amount as u16;
        } else {
            let mask = resources.iter().fold(0u8, |m, &r| m | (1 << r));
            for _ in 0..amount {
                self.choices.push(mask);
            }
        }
    }
}

/// Production of `p`. With `tradeable_only`, only what neighbours may buy:
/// the wonder's base resource and brown/grey cards.
pub fn production(g: &CivDraft, p: PlayerId, tradeable_only: bool) -> Production {
    let ps = &g.players[p];
    let mut prod = Production::default();
    prod.add(&[wonder(ps.wonder).resource], 1);
    let card_effects = ps.built.iter().flat_map(|&c| card(c).effects.iter());
    let effects: Vec<&Effect> = if tradeable_only {
        card_effects.collect()
    } else {
        card_effects.chain(g.stage_effects(p)).collect()
    };
    for e in effects {
        if let Effect::Produce {
            resources,
            amount,
            tradeable,
        } = e
        {
            if *tradeable || !tradeable_only {
                prod.add(resources, *amount);
            }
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

/// Collects every residual need after using some subset of choice producers.
fn own_residuals(choices: &[u8], i: usize, need: &mut Resources, out: &mut BTreeSet<Resources>) {
    if i == choices.len() || is_zero(need) {
        out.insert(*need);
        return;
    }
    let mask = choices[i];
    own_residuals(choices, i + 1, need, out);
    for r in 0..NUM_RESOURCES {
        if mask & (1 << r) != 0 && need[r] > 0 {
            need[r] -= 1;
            own_residuals(choices, i + 1, need, out);
            need[r] += 1;
        }
    }
}

struct Market {
    /// (side, mask) of each neighbour choice producer.
    choices: Vec<(Side, u8)>,
    fixed: [[u16; NUM_RESOURCES]; 2],
    price: [[u16; NUM_RESOURCES]; 2],
    budget: u16,
}

fn side_index(side: Side) -> usize {
    match side {
        Side::Left => 0,
        Side::Right => 1,
    }
}

impl Market {
    fn buy(&self, i: usize, need: &mut Resources, cost: [u16; 2], out: &mut BTreeSet<(u16, u16)>) {
        if cost[0] + cost[1] > self.budget {
            return;
        }
        if i == self.choices.len() || is_zero(need) {
            self.buy_fixed(0, need, cost, out);
            return;
        }
        let (side, mask) = self.choices[i];
        let s = side_index(side);
        self.buy(i + 1, need, cost, out);
        for r in 0..NUM_RESOURCES {
            if mask & (1 << r) != 0 && need[r] > 0 {
                need[r] -= 1;
                let mut c = cost;
                c[s] += self.price[s][r];
                self.buy(i + 1, need, c, out);
                need[r] += 1;
            }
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
    let coins = g.players[p].coins;
    if coins < cost.coins as i32 {
        return Vec::new();
    }
    let budget = (coins - cost.coins as i32) as u16;
    let own = production(g, p, false);
    let mut need = cost.resources;
    for r in 0..NUM_RESOURCES {
        need[r] = (need[r] as u16).saturating_sub(own.fixed[r]) as u8;
    }
    if is_zero(&need) {
        return vec![(0, 0)];
    }
    // Only choice producers that can help matter.
    let wanted = (0..NUM_RESOURCES)
        .filter(|&r| need[r] > 0)
        .fold(0u8, |m, r| m | (1 << r));
    let own_choices: Vec<u8> = own
        .choices
        .iter()
        .copied()
        .filter(|m| m & wanted != 0)
        .collect();
    let mut residuals = BTreeSet::new();
    own_residuals(&own_choices, 0, &mut need, &mut residuals);
    if residuals.iter().any(is_zero) {
        return vec![(0, 0)];
    }

    let (left, right) = (g.left(p), g.right(p));
    let lp = production(g, left, true);
    let rp = production(g, right, true);
    let mut choices: Vec<(Side, u8)> = Vec::new();
    choices.extend(
        lp.choices
            .iter()
            .filter(|m| *m & wanted != 0)
            .map(|&m| (Side::Left, m)),
    );
    choices.extend(
        rp.choices
            .iter()
            .filter(|m| *m & wanted != 0)
            .map(|&m| (Side::Right, m)),
    );
    let market = Market {
        choices,
        fixed: [lp.fixed, rp.fixed],
        price: [prices(g, p, Side::Left), prices(g, p, Side::Right)],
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
