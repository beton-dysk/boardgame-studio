//! `wire-sim`: plays many seeded Wire Co-op games with bots and prints the
//! win rate (with a 95% confidence interval), failures, turns and loss causes.
//!
//! ```text
//! cargo run --release -p wire-coop --bin wire-sim -- \
//!     --mission example-basic --players 4 --games 10000 --seed 1 [--json]
//! ```

use std::process::ExitCode;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;
use wire_coop::data::{MissionSet, Registry};
use wire_coop::sim::{game_seed, run_game, summarize, AgentKind, GameRecord};
use wire_coop::Config;

const USAGE: &str = "\
usage: wire-sim [options]
  --mission <id>          mission to play (default example-basic)
  --players <n>           number of seats (default 4)
  --games <n>             games to play (default 1000)
  --seed <n>              base seed (default 1)
  --agent <deduction|random>  bot on every seat (default deduction)
  --missions-file <path>  load missions from this file instead of the built-in ones
  --wires-file <path>     load the wire registry from this file instead of the built-in one
  --threads <n>           worker threads (default: all cores)
  --list                  list the missions and exit
  --json                  print the summary as JSON
  -h, --help              show this help";

struct Args {
    mission: String,
    players: usize,
    games: u64,
    seed: u64,
    agent: AgentKind,
    missions_file: Option<String>,
    wires_file: Option<String>,
    threads: Option<usize>,
    list: bool,
    json: bool,
}

fn parse_args() -> Result<Option<Args>, String> {
    let mut args = Args {
        mission: wire_coop::data::DEFAULT_MISSION.to_string(),
        players: 4,
        games: 1000,
        seed: 1,
        agent: AgentKind::Deduction,
        missions_file: None,
        wires_file: None,
        threads: None,
        list: false,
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
            "--mission" => args.mission = value("--mission")?,
            "--players" => args.players = num("--players", value("--players")?)? as usize,
            "--games" => args.games = num("--games", value("--games")?)?,
            "--seed" => args.seed = num("--seed", value("--seed")?)?,
            "--agent" => args.agent = value("--agent")?.parse()?,
            "--missions-file" => args.missions_file = Some(value("--missions-file")?),
            "--wires-file" => args.wires_file = Some(value("--wires-file")?),
            "--threads" => args.threads = Some(num("--threads", value("--threads")?)? as usize),
            "--list" => args.list = true,
            "--json" => args.json = true,
            "-h" | "--help" => return Ok(None),
            other => return Err(format!("unknown option `{other}`")),
        }
    }
    Ok(Some(args))
}

fn read(path: &str) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))
}

fn run(args: Args) -> Result<(), String> {
    let registry = match &args.wires_file {
        Some(path) => Registry::from_json(&read(path)?).map_err(|e| e.to_string())?,
        None => Registry::builtin(),
    };
    let missions = match &args.missions_file {
        Some(path) => MissionSet::from_json(&read(path)?).map_err(|e| e.to_string())?,
        None => MissionSet::builtin(),
    };
    if args.list {
        for m in &missions.missions {
            println!(
                "{}\tplayers {}-{}\t{}",
                m.id,
                m.players.min,
                m.players.max,
                m.description.as_deref().unwrap_or("")
            );
        }
        return Ok(());
    }
    let mission = missions
        .get(&args.mission)
        .ok_or_else(|| format!("unknown mission `{}` (see --list)", args.mission))?
        .clone();
    let config = Config { registry, mission };

    let started = Instant::now();
    let threads = args
        .threads
        .or_else(|| std::thread::available_parallelism().ok().map(|n| n.get()))
        .unwrap_or(1)
        .clamp(1, args.games.max(1) as usize);
    let next = AtomicU64::new(0);
    let mut batches: Vec<Result<Vec<(u64, GameRecord)>, String>> = Vec::new();
    std::thread::scope(|scope| {
        let workers: Vec<_> = (0..threads)
            .map(|_| {
                scope.spawn(|| {
                    let mut done = Vec::new();
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        if i >= args.games {
                            return Ok(done);
                        }
                        let seed = game_seed(args.seed, i);
                        done.push((i, run_game(&config, args.players, seed, args.agent)?));
                    }
                })
            })
            .collect();
        for w in workers {
            batches.push(w.join().expect("worker thread panicked"));
        }
    });
    let mut records: Vec<(u64, GameRecord)> = Vec::new();
    for batch in batches {
        records.extend(batch?);
    }
    records.sort_by_key(|(i, _)| *i);
    let records: Vec<GameRecord> = records.into_iter().map(|(_, r)| r).collect();
    let summary = summarize(&args.mission, args.players, args.agent, args.seed, &records);

    if args.json {
        println!(
            "{}",
            serde_json::to_string_pretty(&summary).map_err(|e| e.to_string())?
        );
        return Ok(());
    }
    println!(
        "mission {}  players {}  agent {}  games {}  seed {}",
        summary.mission,
        summary.players,
        summary.agent.as_str(),
        summary.games,
        summary.seed
    );
    println!(
        "win rate      {:.2}%  (95% CI {:.2}% - {:.2}%)  [{} wins]",
        100.0 * summary.win_rate,
        100.0 * summary.ci95_low,
        100.0 * summary.ci95_high,
        summary.wins
    );
    println!("avg failures  {:.2}", summary.avg_failures);
    println!("avg turns     {:.1}", summary.avg_turns);
    if summary.losses.is_empty() {
        println!("losses        none");
    } else {
        let losses = summary.games - summary.wins;
        for (cause, n) in &summary.losses {
            println!(
                "loss by {:<14} {}  ({:.1}% of losses)",
                cause,
                n,
                100.0 * *n as f64 / losses as f64
            );
        }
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
                eprintln!("wire-sim: {e}");
                ExitCode::FAILURE
            }
        },
        Ok(None) => {
            println!("{USAGE}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("wire-sim: {e}\n\n{USAGE}");
            ExitCode::from(2)
        }
    }
}
