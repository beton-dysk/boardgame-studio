//! `landing-sim`: plays many seeded Crew Landing games with bots and prints the
//! win rate (with a 95% confidence interval), when and why crews fail, what the
//! dice were spent on and where the plane was in every round.
//!
//! ```text
//! cargo run --release -p crew-landing --bin landing-sim -- \
//!     --scenario poz --bot crew --games 10000 --seed 1 [--csv out.csv]
//! ```

use crew_landing::link::{is_link, scenario_from_link};
use crew_landing::sim::{builtin, format_report, run_game, summarize, to_csv, GameRecord, BUILTIN};
use crew_landing::{BotKind, Effort, Scenario};
use std::process::ExitCode;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

const USAGE: &str = "\
usage: landing-sim [options]
  --scenario <s>   a built-in name (training, poz, baseline), a scenario JSON file
                   or a link of the community track generator (default training)
  --track <code>   the approach track of a link that holds several
  --bot <name>     crew (honest, default), oracle (sees both hands) or random
  --effort <e>     how hard the bots think: fast, normal (default) or deep
  --games <n>      games to play (default 10000)
  --seed <n>       base seed (default 1)
  --csv <path>     also write the results as CSV
  --threads <n>    worker threads (default: all cores)
  --json           print the summary as JSON
  -h, --help       show this help";

struct Args {
    scenario: String,
    track: Option<String>,
    bot: BotKind,
    effort: Effort,
    games: u64,
    seed: u64,
    csv: Option<String>,
    threads: Option<usize>,
    json: bool,
}

fn parse_args() -> Result<Option<Args>, String> {
    let mut args = Args {
        scenario: BUILTIN[0].into(),
        track: None,
        bot: BotKind::Crew,
        effort: Effort::default(),
        games: 10_000,
        seed: 1,
        csv: None,
        threads: None,
        json: false,
    };
    let mut it = std::env::args().skip(1);
    while let Some(flag) = it.next() {
        let mut value = |name: &str| it.next().ok_or_else(|| format!("{name} needs a value"));
        let num = |name: &str, v: String| {
            v.parse::<u64>()
                .map_err(|_| format!("{name}: `{v}` is not a number"))
        };
        match flag.as_str() {
            "--scenario" => args.scenario = value("--scenario")?,
            "--track" => args.track = Some(value("--track")?),
            "--bot" => args.bot = value("--bot")?.parse()?,
            "--effort" => args.effort = value("--effort")?.parse()?,
            "--games" => args.games = num("--games", value("--games")?)?,
            "--seed" => args.seed = num("--seed", value("--seed")?)?,
            "--csv" => args.csv = Some(value("--csv")?),
            "--threads" => args.threads = Some(num("--threads", value("--threads")?)? as usize),
            "--json" => args.json = true,
            "-h" | "--help" => return Ok(None),
            other => return Err(format!("unknown option `{other}`")),
        }
    }
    if args.games == 0 {
        return Err("--games must be positive".into());
    }
    Ok(Some(args))
}

fn load(args: &Args) -> Result<Scenario, String> {
    let name = args.scenario.as_str();
    let track = args.track.as_deref();
    if is_link(name) {
        return scenario_from_link(name, track).map_err(|e| e.to_string());
    }
    if track.is_some() {
        return Err("--track only applies to a link".into());
    }
    if let Some(scenario) = builtin(name) {
        return Ok(scenario);
    }
    let text = std::fs::read_to_string(name).map_err(|e| format!("{name}: {e}"))?;
    Scenario::from_json(&text).map_err(|e| format!("{name}: {e}"))
}

/// Plays the games on `threads` threads; the result does not depend on the
/// thread count.
fn play_batch(scenario: &Scenario, args: &Args, threads: usize) -> Result<Vec<GameRecord>, String> {
    let threads = threads.clamp(1, args.games as usize);
    let next = AtomicU64::new(0);
    let mut records: Vec<(u64, GameRecord)> = Vec::new();
    std::thread::scope(|scope| {
        let workers: Vec<_> = (0..threads)
            .map(|_| {
                scope.spawn(|| {
                    let mut done = Vec::new();
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        if i >= args.games {
                            return Ok::<_, String>(done);
                        }
                        let seed = lab::game_seed(args.seed, i);
                        done.push((i, run_game(scenario, args.bot, args.effort, seed)?));
                    }
                })
            })
            .collect();
        for worker in workers {
            records.extend(worker.join().expect("worker thread panicked")?);
        }
        Ok::<_, String>(())
    })?;
    records.sort_by_key(|(i, _)| *i);
    Ok(records.into_iter().map(|(_, r)| r).collect())
}

fn run(args: Args) -> Result<(), String> {
    let scenario = load(&args)?;
    let threads = args
        .threads
        .or_else(|| std::thread::available_parallelism().ok().map(|n| n.get()))
        .unwrap_or(1);
    let started = Instant::now();
    let records = play_batch(&scenario, &args, threads)?;
    let summary = summarize(&scenario, args.bot, args.effort, args.seed, &records);

    if let Some(path) = &args.csv {
        std::fs::write(path, to_csv(&summary)).map_err(|e| format!("{path}: {e}"))?;
    }
    if args.json {
        let json = serde_json::to_string_pretty(&summary).map_err(|e| e.to_string())?;
        println!("{json}");
    } else {
        print!("{}", format_report(&summary, scenario.airport()));
    }
    if !scenario.approach.modules.is_empty() {
        eprintln!(
            "note: the modules of this approach are only played as far as the engine supports them"
        );
    }
    eprintln!(
        "{} games in {:.2} s on {} thread(s)",
        summary.games,
        started.elapsed().as_secs_f64(),
        threads
    );
    Ok(())
}

fn main() -> ExitCode {
    match parse_args() {
        Ok(Some(args)) => match run(args) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("landing-sim: {e}");
                ExitCode::FAILURE
            }
        },
        Ok(None) => {
            println!("{USAGE}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("landing-sim: {e}\n\n{USAGE}");
            ExitCode::from(2)
        }
    }
}
