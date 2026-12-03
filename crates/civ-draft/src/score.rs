//! End-of-game scoring.

use crate::data::{card, CardId, Category, Effect};
use crate::game::CivDraft;
use engine::PlayerId;
use serde::{Deserialize, Serialize};

/// Victory points of one player, by scoring category.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScoreBreakdown {
    pub military: i32,
    pub treasury: i32,
    pub wonder: i32,
    pub civilian: i32,
    pub commercial: i32,
    pub guilds: i32,
    pub science: i32,
    pub total: i32,
}

/// Science points for symbol counts plus `wild` symbols of free choice,
/// with the wild symbols placed to maximise the score.
pub fn science_points(counts: [i32; 3], wild: u32) -> i32 {
    fn base(c: [i32; 3]) -> i32 {
        c.iter().map(|x| x * x).sum::<i32>() + 7 * c.iter().copied().min().unwrap_or(0)
    }
    if wild == 0 {
        return base(counts);
    }
    (0..3)
        .map(|s| {
            let mut c = counts;
            c[s] += 1;
            science_points(c, wild - 1)
        })
        .max()
        .unwrap_or(0)
}

/// Score of `p`, optionally with one extra (copied) guild.
pub fn score_with(g: &CivDraft, p: PlayerId, copied_guild: Option<CardId>) -> ScoreBreakdown {
    let ps = &g.players[p];
    let mut s = ScoreBreakdown {
        military: ps.military_victories - ps.defeats as i32,
        treasury: ps.coins.max(0) / 3,
        ..Default::default()
    };
    let mut symbols = [0i32; 3];
    let mut wild = 0u32;

    let cards = ps.built.iter().copied().chain(copied_guild);
    for c in cards {
        let def = card(c);
        for e in &def.effects {
            let pts = match e {
                Effect::Points { points } => *points,
                Effect::PointsPer {
                    counter,
                    scope,
                    points,
                } => points * g.count(p, counter, *scope),
                Effect::Science { symbol } => {
                    symbols[*symbol as usize] += 1;
                    0
                }
                Effect::ScienceChoice => {
                    wild += 1;
                    0
                }
                _ => 0,
            };
            match def.category {
                Category::Civilian => s.civilian += pts,
                Category::Commercial => s.commercial += pts,
                Category::Guild => s.guilds += pts,
                _ => debug_assert_eq!(pts, 0, "only blue, yellow and purple cards score points"),
            }
        }
    }
    for e in g.stage_effects(p) {
        match e {
            Effect::Points { points } => s.wonder += points,
            Effect::ScienceChoice => wild += 1,
            _ => {}
        }
    }
    s.science = science_points(symbols, wild);
    s.total = s.military + s.treasury + s.wonder + s.civilian + s.commercial + s.guilds + s.science;
    s
}

/// Score of `p`, copying the best neighbour guild when the wonder allows it.
pub fn best_score(g: &CivDraft, p: PlayerId) -> ScoreBreakdown {
    let mut best = score_with(g, p, None);
    if g.has_effect(p, &Effect::CopyNeighbourGuild) {
        for q in [g.left(p), g.right(p)] {
            for &c in &g.players[q].built {
                if card(c).category == Category::Guild && !g.owns_structure(p, c) {
                    let s = score_with(g, p, Some(c));
                    if s.total > best.total {
                        best = s;
                    }
                }
            }
        }
    }
    best
}
