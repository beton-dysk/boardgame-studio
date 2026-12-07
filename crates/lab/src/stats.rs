//! Aggregation of simulated games into a serializable [`Summary`], and paired
//! comparison of two batches played on the same seeds.
//!
//! Win rates are counted per *seat instance*: a profile that sits in two
//! seats of a game contributes two observations. With `N` seats the fair
//! baseline win rate of any seat or profile is `1/N`; a ties credit is split
//! evenly between the co-winners. Intervals are Wilson 95% intervals; a rate
//! is *significant* when its interval excludes the baseline.

use crate::schema::{OutcomeKind, Schema};
use crate::verdict;
use crate::GameRecord;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};

/// z-value of the two-sided 95% interval.
pub const Z95: f64 = 1.96;

/// Wilson score interval for `successes` out of `n` (fractional successes
/// are allowed, e.g. split ties). `n == 0` gives `(0, 1)`.
pub fn wilson_interval(successes: f64, n: u64) -> (f64, f64) {
    if n == 0 {
        return (0.0, 1.0);
    }
    let n = n as f64;
    let p = (successes / n).clamp(0.0, 1.0);
    let z2 = Z95 * Z95;
    let denom = 1.0 + z2 / n;
    let centre = (p + z2 / (2.0 * n)) / denom;
    let half = Z95 * (p * (1.0 - p) / n + z2 / (4.0 * n * n)).sqrt() / denom;
    ((centre - half).max(0.0), (centre + half).min(1.0))
}

/// Which side of the baseline a significant rate lies on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Significance {
    Above,
    Below,
    None,
}

/// A rate with its Wilson interval and, if there is one, a baseline.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RateStat {
    pub successes: f64,
    pub n: u64,
    pub rate: f64,
    pub ci_low: f64,
    pub ci_high: f64,
    /// Fair rate (`1/N`); `None` for rates without a baseline.
    pub baseline: Option<f64>,
    /// True when the interval excludes the baseline.
    pub significant: bool,
    pub significance: Significance,
}

/// Builds a [`RateStat`].
pub fn rate_stat(successes: f64, n: u64, baseline: Option<f64>) -> RateStat {
    let (ci_low, ci_high) = wilson_interval(successes, n);
    let significance = match baseline {
        Some(b) if n > 0 && b < ci_low => Significance::Above,
        Some(b) if n > 0 && b > ci_high => Significance::Below,
        _ => Significance::None,
    };
    RateStat {
        successes,
        n,
        rate: if n == 0 { 0.0 } else { successes / n as f64 },
        ci_low,
        ci_high,
        baseline,
        significant: significance != Significance::None,
        significance,
    }
}

impl RateStat {
    /// Half-width of the interval.
    pub fn half_width(&self) -> f64 {
        (self.ci_high - self.ci_low) / 2.0
    }
}

/// Mean of a sample with a normal-approximation 95% interval.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MeanStat {
    pub n: u64,
    pub mean: f64,
    pub sd: f64,
    /// Half-width of the 95% interval of the mean.
    pub ci_half: f64,
}

/// Mean, sample standard deviation and 95% interval half-width.
pub fn mean_stat(xs: &[f64]) -> MeanStat {
    let n = xs.len();
    if n == 0 {
        return MeanStat { n: 0, mean: 0.0, sd: 0.0, ci_half: 0.0 };
    }
    let mean = xs.iter().sum::<f64>() / n as f64;
    let sd = if n < 2 {
        0.0
    } else {
        (xs.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / (n - 1) as f64).sqrt()
    };
    MeanStat {
        n: n as u64,
        mean,
        sd,
        ci_half: Z95 * sd / (n as f64).sqrt(),
    }
}

/// Statistics of one bot profile (over all seats it played).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProfileStats {
    pub profile: String,
    pub label: String,
    /// Win rate vs the fair `1/N` baseline; `None` for coop games.
    pub win: Option<RateStat>,
    pub score: MeanStat,
    /// Mean of each metric.
    pub metrics: BTreeMap<String, f64>,
}

/// Statistics of one seat.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SeatStats {
    pub seat: usize,
    /// Win rate vs the fair `1/N` baseline; `None` for coop games.
    pub win: Option<RateStat>,
    pub score: MeanStat,
}

/// Histogram of all final seat scores.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Histogram {
    /// Lower bound of the first bin.
    pub min: i32,
    pub bin_width: i32,
    pub counts: Vec<u64>,
}

/// Game length in decision steps.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LengthStats {
    pub mean: f64,
    pub min: usize,
    pub max: usize,
    pub median: f64,
}

/// Why a game is worth a look.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InterestKind {
    Closest,
    Blowout,
    Error,
}

/// A game to replay (with its seed) and inspect.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Interesting {
    pub kind: InterestKind,
    pub seed: u64,
    pub index: u64,
    /// Score margin between first and second place (`Closest`, `Blowout`)
    /// or the error text.
    pub note: String,
}

/// Team outcome of a coop game.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CoopStats {
    pub win: RateStat,
    /// Loss cause (`GameRecord::outcome`) -> number of lost games.
    pub loss_causes: BTreeMap<String, u64>,
}

/// Everything the lab reports about a batch.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Summary {
    pub game: String,
    pub outcome: OutcomeKind,
    pub games: u64,
    pub completed: u64,
    /// Games that failed, including those that hit the step limit.
    pub errors: u64,
    /// Games that hit the step limit (subset of `errors`).
    pub step_limits: u64,
    pub players: usize,
    pub profiles: Vec<ProfileStats>,
    pub seats: Vec<SeatStats>,
    pub score_histogram: Option<Histogram>,
    pub length: Option<LengthStats>,
    /// Share of completed competitive games with several winners.
    pub tie_rate: Option<f64>,
    /// Set for coop games.
    pub coop: Option<CoopStats>,
    pub interesting: Vec<Interesting>,
    /// Polish plain-language conclusions.
    pub verdicts: Vec<String>,
}

#[derive(Default)]
struct Agg {
    successes: f64,
    n: u64,
    scores: Vec<f64>,
    metrics: BTreeMap<String, (f64, u64)>,
}

fn credit(record: &GameRecord, seat: usize) -> f64 {
    if record.winners.contains(&seat) {
        1.0 / record.winners.len() as f64
    } else {
        0.0
    }
}

fn margin(record: &GameRecord) -> Option<i32> {
    if record.scores.len() < 2 {
        return None;
    }
    let mut sorted = record.scores.clone();
    sorted.sort_unstable_by(|a, b| b.cmp(a));
    Some(sorted[0] - sorted[1])
}

fn histogram(scores: &[i32]) -> Option<Histogram> {
    let min = *scores.iter().min()?;
    let max = *scores.iter().max()?;
    let range = (max as i64 - min as i64 + 1) as u64;
    let bins = range.min(10);
    let bin_width = range.div_ceil(bins) as i32;
    let n_bins = range.div_ceil(bin_width as u64) as usize;
    let mut counts = vec![0u64; n_bins];
    for &s in scores {
        counts[((s as i64 - min as i64) / bin_width as i64) as usize] += 1;
    }
    Some(Histogram { min, bin_width, counts })
}

fn length_stats(mut steps: Vec<usize>) -> Option<LengthStats> {
    if steps.is_empty() {
        return None;
    }
    steps.sort_unstable();
    let n = steps.len();
    let median = if n % 2 == 1 {
        steps[n / 2] as f64
    } else {
        (steps[n / 2 - 1] + steps[n / 2]) as f64 / 2.0
    };
    Some(LengthStats {
        mean: steps.iter().sum::<usize>() as f64 / n as f64,
        min: steps[0],
        max: steps[n - 1],
        median,
    })
}

/// Aggregates `records` (as produced by `run_batch`) into a [`Summary`].
pub fn summarize(records: &[GameRecord], schema: &Schema) -> Summary {
    let coop = schema.outcome == OutcomeKind::Coop;
    let done: Vec<&GameRecord> = records.iter().filter(|r| r.completed()).collect();
    let players = done
        .iter()
        .map(|r| r.scores.len())
        .chain(records.iter().map(|r| r.profiles.len()))
        .max()
        .unwrap_or(0);
    let baseline = (players > 0).then(|| 1.0 / players as f64);

    let mut by_profile: BTreeMap<String, Agg> = BTreeMap::new();
    let mut by_seat: Vec<Agg> = (0..players).map(|_| Agg::default()).collect();
    let mut all_scores = Vec::new();
    let mut ties = 0u64;
    let mut team_wins = 0u64;
    let mut loss_causes: BTreeMap<String, u64> = BTreeMap::new();

    for r in &done {
        if coop {
            if r.winners.is_empty() {
                *loss_causes.entry(r.outcome.clone()).or_default() += 1;
            } else {
                team_wins += 1;
            }
        } else if r.winners.len() > 1 {
            ties += 1;
        }
        for (seat, &score) in r.scores.iter().enumerate() {
            let c = if coop { 0.0 } else { credit(r, seat) };
            let profile = r.profiles.get(seat).cloned().unwrap_or_else(|| "?".into());
            let agg = by_profile.entry(profile).or_default();
            agg.successes += c;
            agg.n += 1;
            agg.scores.push(score as f64);
            if let Some(m) = r.metrics.get(seat) {
                for (k, v) in m {
                    let e = agg.metrics.entry(k.clone()).or_default();
                    e.0 += v;
                    e.1 += 1;
                }
            }
            let sa = &mut by_seat[seat];
            sa.successes += c;
            sa.n += 1;
            sa.scores.push(score as f64);
            all_scores.push(score);
        }
    }

    let win_of = |a: &Agg| (!coop).then(|| rate_stat(a.successes, a.n, baseline));
    let mut profile_ids: Vec<&String> = by_profile.keys().collect();
    profile_ids.sort_by_key(|id| {
        (
            schema
                .profiles
                .iter()
                .position(|p| &p.id == *id)
                .unwrap_or(usize::MAX),
            (*id).clone(),
        )
    });
    let profiles: Vec<ProfileStats> = profile_ids
        .into_iter()
        .map(|id| {
            let a = &by_profile[id];
            ProfileStats {
                profile: id.clone(),
                label: schema.profile_label(id).to_string(),
                win: win_of(a),
                score: mean_stat(&a.scores),
                metrics: a
                    .metrics
                    .iter()
                    .map(|(k, (sum, n))| (k.clone(), sum / *n as f64))
                    .collect(),
            }
        })
        .collect();
    let seats: Vec<SeatStats> = by_seat
        .iter()
        .enumerate()
        .map(|(seat, a)| SeatStats {
            seat,
            win: win_of(a),
            score: mean_stat(&a.scores),
        })
        .collect();

    let mut interesting = Vec::new();
    let mut margins: Vec<(i32, &GameRecord)> = done
        .iter()
        .filter_map(|r| margin(r).map(|m| (m, *r)))
        .collect();
    if !coop {
        margins.sort_by_key(|(m, r)| (*m, r.index));
        for (m, r) in margins.iter().take(3) {
            interesting.push(Interesting {
                kind: InterestKind::Closest,
                seed: r.seed,
                index: r.index,
                note: m.to_string(),
            });
        }
        margins.sort_by_key(|(m, r)| (-*m, r.index));
        for (m, r) in margins.iter().take(3) {
            interesting.push(Interesting {
                kind: InterestKind::Blowout,
                seed: r.seed,
                index: r.index,
                note: m.to_string(),
            });
        }
    }
    for r in records.iter().filter(|r| !r.completed()).take(3) {
        interesting.push(Interesting {
            kind: InterestKind::Error,
            seed: r.seed,
            index: r.index,
            note: r.error.clone().unwrap_or_default(),
        });
    }

    let mut summary = Summary {
        game: schema.game.clone(),
        outcome: schema.outcome,
        games: records.len() as u64,
        completed: done.len() as u64,
        errors: (records.len() - done.len()) as u64,
        step_limits: records.iter().filter(|r| r.step_limit).count() as u64,
        players,
        profiles,
        seats,
        score_histogram: histogram(&all_scores),
        length: length_stats(done.iter().map(|r| r.steps).collect()),
        tie_rate: (!coop && !done.is_empty()).then(|| ties as f64 / done.len() as f64),
        coop: coop.then(|| CoopStats {
            win: rate_stat(team_wins as f64, done.len() as u64, None),
            loss_causes,
        }),
        interesting,
        verdicts: Vec::new(),
    };
    summary.verdicts = verdict::summary_verdicts(&summary);
    summary
}

/// Paired difference (`b - a`) of a quantity over the shared seeds.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DeltaStat {
    pub n: u64,
    pub a: f64,
    pub b: f64,
    pub delta: f64,
    /// Half-width of the 95% interval of the mean paired difference.
    pub ci_half: f64,
    /// True when the interval of the difference excludes zero.
    pub significant: bool,
}

fn delta_stat(pairs: &[(f64, f64)]) -> DeltaStat {
    let diffs: Vec<f64> = pairs.iter().map(|(a, b)| b - a).collect();
    let d = mean_stat(&diffs);
    let n = pairs.len().max(1) as f64;
    DeltaStat {
        n: pairs.len() as u64,
        a: pairs.iter().map(|p| p.0).sum::<f64>() / n,
        b: pairs.iter().map(|p| p.1).sum::<f64>() / n,
        delta: d.mean,
        ci_half: d.ci_half,
        significant: d.n >= 2 && d.mean.abs() > d.ci_half,
    }
}

/// Paired comparison of one profile.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProfileDelta {
    pub profile: String,
    pub label: String,
    /// Win rate per seat instance; `None` for coop games.
    pub win: Option<DeltaStat>,
    pub score: DeltaStat,
}

/// Result of [`compare`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Comparison {
    /// Seeds completed in both batches.
    pub paired_games: u64,
    /// Seeds present in only one batch or failed in either.
    pub skipped: u64,
    pub profiles: Vec<ProfileDelta>,
    /// Team win rate delta for coop games.
    pub team: Option<DeltaStat>,
    pub verdicts: Vec<String>,
}

/// Compares two batches played on the same seeds (`a` = before, `b` =
/// after), pairing games by seed. Per game, a profile's value is the mean over
/// the seats it occupies; profiles absent from a game in either batch are
/// left out for that game.
pub fn compare(a: &[GameRecord], b: &[GameRecord], schema: &Schema) -> Comparison {
    let coop = schema.outcome == OutcomeKind::Coop;
    let b_by_seed: HashMap<u64, &GameRecord> = b.iter().map(|r| (r.seed, r)).collect();
    let mut pairs: Vec<(&GameRecord, &GameRecord)> = Vec::new();
    let mut skipped = 0u64;
    for ra in a {
        match b_by_seed.get(&ra.seed) {
            Some(rb) if ra.completed() && rb.completed() => pairs.push((ra, rb)),
            _ => skipped += 1,
        }
    }
    let a_seeds: std::collections::HashSet<u64> = a.iter().map(|r| r.seed).collect();
    skipped += b.iter().filter(|rb| !a_seeds.contains(&rb.seed)).count() as u64;

    // Per-game mean win credit and score of a profile; None if it has no seat.
    let per_game = |r: &GameRecord, profile: &str| -> Option<(f64, f64)> {
        let seats: Vec<usize> = (0..r.scores.len())
            .filter(|&s| r.profiles.get(s).map(String::as_str) == Some(profile))
            .collect();
        if seats.is_empty() {
            return None;
        }
        let n = seats.len() as f64;
        let win = seats.iter().map(|&s| credit(r, s)).sum::<f64>() / n;
        let score = seats.iter().map(|&s| r.scores[s] as f64).sum::<f64>() / n;
        Some((win, score))
    };

    let mut ids: Vec<String> = pairs
        .iter()
        .flat_map(|(ra, _)| ra.profiles.iter().cloned())
        .collect();
    ids.sort_by_key(|id| {
        (
            schema.profiles.iter().position(|p| &p.id == id).unwrap_or(usize::MAX),
            id.clone(),
        )
    });
    ids.dedup();

    let profiles: Vec<ProfileDelta> = ids
        .into_iter()
        .map(|id| {
            let both: Vec<((f64, f64), (f64, f64))> = pairs
                .iter()
                .filter_map(|(ra, rb)| Some((per_game(ra, &id)?, per_game(rb, &id)?)))
                .collect();
            let wins: Vec<(f64, f64)> = both.iter().map(|(x, y)| (x.0, y.0)).collect();
            let scores: Vec<(f64, f64)> = both.iter().map(|(x, y)| (x.1, y.1)).collect();
            ProfileDelta {
                label: schema.profile_label(&id).to_string(),
                profile: id,
                win: (!coop).then(|| delta_stat(&wins)),
                score: delta_stat(&scores),
            }
        })
        .collect();
    let team = coop.then(|| {
        let t: Vec<(f64, f64)> = pairs
            .iter()
            .map(|(ra, rb)| {
                (
                    f64::from(!ra.winners.is_empty()),
                    f64::from(!rb.winners.is_empty()),
                )
            })
            .collect();
        delta_stat(&t)
    });

    let mut comparison = Comparison {
        paired_games: pairs.len() as u64,
        skipped,
        profiles,
        team,
        verdicts: Vec::new(),
    };
    comparison.verdicts = verdict::comparison_verdicts(&comparison);
    comparison
}
