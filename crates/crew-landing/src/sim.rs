//! Batch simulation: plays seeded games with bots and summarizes where the
//! crews fail.
//!
//! Pure functions (no threads, no clock, no I/O): the `landing-sim` binary adds
//! parallelism and printing. Game `i` of a batch uses [`lab::game_seed`], so a
//! batch gives the same numbers however it is split over threads.

use crate::bot::{BotKind, Effort, Team};
use crate::game::{Action, CrewLanding, Outcome, Slot, SEATS};
use crate::scenario::{ApproachSpace, ApproachTrack, Scenario};
use engine::{Game, PlayerId};
use serde::Serialize;
use std::collections::BTreeMap;
use std::fmt::Write;

/// Names of the built-in scenarios.
pub const BUILTIN: [&str; 3] = ["training", "poz", "baseline"];

/// A built-in scenario:
///
/// - `training`: [`Scenario::default`],
/// - `poz`: the sample custom approach "POZ" (turns and traffic dice),
/// - `baseline`: seven spaces with planes only, as a reference.
pub fn builtin(name: &str) -> Option<Scenario> {
    let space = |planes, traffic_dice, turns: &str| ApproachSpace {
        planes,
        traffic_dice,
        turns: std::array::from_fn(|i| turns.as_bytes()[i] == b't'),
        ..ApproachSpace::default()
    };
    let open = "ttttt";
    let track = |name: &str, code: &str, spaces| ApproachTrack {
        name: name.into(),
        code: code.into(),
        spaces,
        ..ApproachTrack::default()
    };
    match name {
        "training" => Some(Scenario::default()),
        "poz" => {
            let mut altitude = crate::link::default_altitude("POZ");
            for (i, space) in altitude.spaces.iter_mut().enumerate() {
                space.reroll = i == 0 || i == 3;
            }
            Some(Scenario {
                // Airport first.
                approach: track(
                    "Poznań-Ławica",
                    "POZ",
                    vec![
                        space(0, 0, open),
                        space(1, 0, open),
                        space(1, 0, "ftttf"),
                        space(2, 1, open),
                        space(1, 0, "tttff"),
                        space(0, 1, open),
                        space(0, 0, open),
                    ],
                ),
                altitude,
            })
        }
        "baseline" => Some(Scenario {
            approach: track(
                "Baseline",
                "BASE",
                [2, 3, 1, 2, 1, 0, 0]
                    .map(|planes| space(planes, 0, open))
                    .to_vec(),
            ),
            altitude: crate::link::default_altitude("BASE"),
        }),
        _ => None,
    }
}

/// What a die was spent on: the name of its slot.
pub fn slot_name(slot: Slot) -> String {
    match serde_json::to_value(slot) {
        Ok(serde_json::Value::String(name)) => name,
        // A numbered slot: `{"gear": 1}`.
        Ok(serde_json::Value::Object(map)) => map.keys().next().cloned().unwrap_or_default(),
        _ => format!("{slot:?}"),
    }
}

/// Result of one game.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct GameRecord {
    pub won: bool,
    /// Loss cause (`spin`, `collision`, ...), `None` on a win.
    pub cause: Option<String>,
    /// Round (from 1) in which the game was decided.
    pub round: u8,
    /// Position on the approach at the start of every round played.
    pub positions: Vec<usize>,
    /// Per seat: dice placed per slot name.
    pub dice: [BTreeMap<String, u32>; SEATS],
    pub coffee_spent: u32,
    pub rerolls_spent: u32,
    /// Decision steps.
    pub steps: usize,
}

/// Upper bound of the steps of a game: eight placements and at most one reroll
/// (two steps) per token and round, with room to spare.
pub fn step_bound(scenario: &Scenario) -> usize {
    16 * scenario.rounds() + 16
}

/// Follows a game played by `team` to the end. `observe` sees every joint
/// action together with the game it is applied to.
pub fn play(
    mut game: CrewLanding,
    team: &mut Team,
    mut observe: impl FnMut(&CrewLanding, &[(PlayerId, Action)]),
) -> Result<GameRecord, String> {
    let mut record = GameRecord {
        positions: vec![game.board().position],
        ..GameRecord::default()
    };
    let max_steps = step_bound(game.scenario());
    while !game.is_over() {
        if record.steps >= max_steps {
            return Err("step limit".into());
        }
        record.steps += 1;
        let joint = team.joint(&game);
        observe(&game, &joint);
        for (seat, action) in &joint {
            match action {
                Action::Place { die, value, slot } => {
                    *record.dice[*seat].entry(slot_name(*slot)).or_default() += 1;
                    record.coffee_spent += u32::from(die.abs_diff(*value));
                }
                Action::SpendReroll => record.rerolls_spent += 1,
                _ => {}
            }
        }
        let round = game.board().round;
        game.apply(&joint).map_err(|e| e.to_string())?;
        if game.board().round != round {
            record.positions.push(game.board().position);
        }
    }
    match game.outcome() {
        Some(Outcome::Win) => {
            record.won = true;
            record.round = game.board().round as u8 + 1;
        }
        Some(Outcome::Loss { cause, round, .. }) => {
            record.round = *round;
            record.cause = Some(
                serde_json::to_value(cause)
                    .ok()
                    .and_then(|v| v.as_str().map(str::to_string))
                    .unwrap_or_else(|| format!("{cause:?}")),
            );
        }
        None => return Err("game ended without an outcome".into()),
    }
    Ok(record)
}

/// Plays the game of `seed` with the bot `kind` on both seats.
pub fn run_game(
    scenario: &Scenario,
    kind: BotKind,
    effort: Effort,
    seed: u64,
) -> Result<GameRecord, String> {
    let game = CrewLanding::new_game(scenario, SEATS, seed).map_err(|e| e.to_string())?;
    play(
        game,
        &mut Team::with_effort([kind; SEATS], seed, effort),
        |_, _| {},
    )
}

/// Statistics of a batch.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Summary {
    /// Code of the approach track.
    pub scenario: String,
    pub bot: String,
    /// Search effort of the bots (`fast`, `normal`, `deep`).
    pub effort: String,
    pub seed: u64,
    pub games: u64,
    pub wins: u64,
    pub win_rate: f64,
    pub ci95_low: f64,
    pub ci95_high: f64,
    /// Loss cause -> round (from 1) -> games.
    pub losses: BTreeMap<String, BTreeMap<u8, u64>>,
    /// Average dice per game spent on each slot, both seats together.
    pub dice: BTreeMap<String, f64>,
    pub avg_coffee_spent: f64,
    pub avg_rerolls_spent: f64,
    /// Per round: position on the approach at its start -> games.
    pub positions: Vec<BTreeMap<usize, u64>>,
}

pub fn summarize(
    scenario: &Scenario,
    bot: BotKind,
    effort: Effort,
    seed: u64,
    records: &[GameRecord],
) -> Summary {
    let games = records.len() as u64;
    let wins = records.iter().filter(|r| r.won).count() as u64;
    let (ci95_low, ci95_high) = lab::stats::wilson_interval(wins as f64, games);
    let mut losses: BTreeMap<String, BTreeMap<u8, u64>> = BTreeMap::new();
    let mut dice: BTreeMap<String, f64> = BTreeMap::new();
    let mut positions = vec![BTreeMap::new(); scenario.rounds()];
    for record in records {
        if let Some(cause) = &record.cause {
            *losses
                .entry(cause.clone())
                .or_default()
                .entry(record.round)
                .or_default() += 1;
        }
        for (slot, n) in record.dice.iter().flatten() {
            *dice.entry(slot.clone()).or_default() += f64::from(*n);
        }
        for (round, &position) in positions.iter_mut().zip(&record.positions) {
            *round.entry(position).or_default() += 1;
        }
    }
    let per_game = |total: f64| total / games.max(1) as f64;
    for total in dice.values_mut() {
        *total = per_game(*total);
    }
    let sum = |f: fn(&GameRecord) -> u32| records.iter().map(|r| f64::from(f(r))).sum::<f64>();
    Summary {
        scenario: scenario.approach.code.clone(),
        bot: bot.as_str().into(),
        effort: effort.as_str().into(),
        seed,
        games,
        wins,
        win_rate: per_game(wins as f64),
        ci95_low,
        ci95_high,
        losses,
        dice,
        avg_coffee_spent: per_game(sum(|r| r.coffee_spent)),
        avg_rerolls_spent: per_game(sum(|r| r.rerolls_spent)),
        positions,
    }
}

fn csv_field(text: &str) -> String {
    if text.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", text.replace('"', "\"\""))
    } else {
        text.into()
    }
}

/// One value per line: `scenario,bot,games,seed,metric,key,round,value`.
pub fn to_csv(summary: &Summary) -> String {
    let prefix = format!(
        "{},{},{},{}",
        csv_field(&summary.scenario),
        summary.bot,
        summary.games,
        summary.seed
    );
    let mut out = String::from("scenario,bot,games,seed,metric,key,round,value\n");
    let mut row = |metric: &str, key: &str, round: &str, value: String| {
        let _ = writeln!(out, "{prefix},{metric},{key},{round},{value}");
    };
    row("wins", "", "", summary.wins.to_string());
    row("win_rate", "", "", format!("{:.6}", summary.win_rate));
    row("ci95_low", "", "", format!("{:.6}", summary.ci95_low));
    row("ci95_high", "", "", format!("{:.6}", summary.ci95_high));
    for (cause, rounds) in &summary.losses {
        for (round, n) in rounds {
            row("losses", cause, &round.to_string(), n.to_string());
        }
    }
    for (slot, n) in &summary.dice {
        row("dice_per_game", slot, "", format!("{n:.4}"));
    }
    let coffee = format!("{:.4}", summary.avg_coffee_spent);
    row("coffee_per_game", "", "", coffee);
    let rerolls = format!("{:.4}", summary.avg_rerolls_spent);
    row("rerolls_per_game", "", "", rerolls);
    for (i, round) in summary.positions.iter().enumerate() {
        for (position, n) in round {
            row(
                "position",
                &position.to_string(),
                &(i + 1).to_string(),
                n.to_string(),
            );
        }
    }
    out
}

fn percent(n: u64, of: u64) -> f64 {
    100.0 * n as f64 / of.max(1) as f64
}

/// The summary as a text report. `airport` is the last position of the
/// approach.
pub fn format_report(summary: &Summary, airport: usize) -> String {
    let mut out = String::new();
    let s = summary;
    let _ = writeln!(
        out,
        "scenario {}  bot {} ({})  games {}  seed {}",
        s.scenario, s.bot, s.effort, s.games, s.seed
    );
    let _ = writeln!(
        out,
        "win rate  {:.2}%  (95% CI {:.2}% - {:.2}%)  [{} wins]",
        100.0 * s.win_rate,
        100.0 * s.ci95_low,
        100.0 * s.ci95_high,
        s.wins
    );

    let _ = writeln!(out, "\nlosses (share of games, by round)");
    let rounds = s.positions.len() as u8;
    let _ = write!(out, "{:<18}{:>7}", "cause", "all");
    for round in 1..=rounds {
        let _ = write!(out, "{:>7}", format!("r{round}"));
    }
    out.push('\n');
    let mut causes: Vec<(&String, u64)> = s
        .losses
        .iter()
        .map(|(cause, by_round)| (cause, by_round.values().sum()))
        .collect();
    causes.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
    for (cause, total) in causes {
        let _ = write!(out, "{cause:<18}{:>6.1}%", percent(total, s.games));
        for round in 1..=rounds {
            match s.losses[cause].get(&round) {
                Some(&n) => {
                    let _ = write!(out, "{:>6.1}%", percent(n, s.games));
                }
                None => {
                    let _ = write!(out, "{:>7}", "-");
                }
            }
        }
        out.push('\n');
    }

    let _ = writeln!(out, "\ndice per game");
    for (slot, n) in &s.dice {
        let _ = writeln!(out, "{slot:<18}{n:>6.2}");
    }
    let _ = writeln!(out, "{:<18}{:>6.2}", "coffee spent", s.avg_coffee_spent);
    let _ = writeln!(out, "{:<18}{:>6.2}", "rerolls spent", s.avg_rerolls_spent);

    let _ = writeln!(
        out,
        "\nposition at the start of each round (share of games still flying; airport = {airport})"
    );
    let _ = write!(out, "{:<8}{:>7}", "round", "alive");
    for position in 0..=airport {
        let _ = write!(out, "{:>7}", format!("p{position}"));
    }
    out.push('\n');
    for (i, round) in s.positions.iter().enumerate() {
        let alive: u64 = round.values().sum();
        let _ = write!(out, "{:<8}{:>6.1}%", i + 1, percent(alive, s.games));
        for position in 0..=airport {
            match round.get(&position) {
                Some(&n) => {
                    let _ = write!(out, "{:>6.1}%", percent(n, alive));
                }
                None => {
                    let _ = write!(out, "{:>7}", "-");
                }
            }
        }
        out.push('\n');
    }
    out
}
