//! `wire-sim`: plays many seeded Wire Co-op games with bots and prints the
//! win rate (with a 95% confidence interval), failures, turns and loss causes.
//!
//! ```text
//! cargo run --release -p wire-coop --bin wire-sim -- \
//!     --mission example-basic --players 4 --games 10000 --seed 1 [--json]
//! cargo run --release -p wire-coop --bin wire-sim -- --compare --csv out.csv
//! ```

use engine::Game;
use std::process::ExitCode;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;
use wire_coop::data::{Ability, EquipmentSet, GoalDef, HelperSet, MissionSet, Registry, RulesDef};
use wire_coop::sim::{
    compare_players, format_table, game_seed, run_game, summarize, to_csv, AgentKind, GameRecord,
    Summary,
};
use wire_coop::{Config, Effect, Unlock, WireCoop};

const USAGE: &str = "\
usage: wire-sim [options]
  --mission <id>          mission to play (default example-basic); with --compare, only this mission
  --players <n>           number of seats (default 4); with --compare, only this count
  --games <n>             games to play (default 1000; with --compare: per mission and player count)
  --seed <n>              base seed (default 1)
  --agent <deduction|random>  bot on every seat (default deduction)
  --equipment <a,b>       equipment cards of the team, by id (see --list)
  --goal <id>             set the goal of the mission(s): red_hunt, red_hunt_forgiving, streak,
                          streak_forgiving, vip, core, minefields, collector (default: as written)
  --rules <a,b>           switch turn rules on: value_die, bet, fuse, bomb_in_hand
  --on-close <a,b>        abilities drawn when a value is closed: peek, free_guess, extra_life,
                          free_token, lose_life, swap_adjacent, swap_stands, or all
  --on-miss <a,b>         abilities drawn after a miss (same names)
  --compare               play every mission at every player count (2-5 within its range)
                          and print a table
  --csv <path>            also write the results as CSV (one row per mission and player count)
  --missions-file <path>  load missions from this file instead of the built-in ones
  --wires-file <path>     load the wire registry from this file instead of the built-in one
  --equipment-file <path> load equipment cards from this file instead of the built-in ones
  --helpers-file <path>   load helper cards from this file instead of the built-in ones
  --threads <n>           worker threads (default: all cores)
  --list                  list the missions and equipment and exit
  --json                  print the summary as JSON (a list with --compare)
  -h, --help              show this help";

struct Args {
    mission: Option<String>,
    players: Option<usize>,
    games: u64,
    seed: u64,
    agent: AgentKind,
    equipment: Vec<String>,
    goal: Option<GoalDef>,
    rules: Vec<String>,
    on_close: Vec<Ability>,
    on_miss: Vec<Ability>,
    compare: bool,
    csv: Option<String>,
    missions_file: Option<String>,
    wires_file: Option<String>,
    equipment_file: Option<String>,
    helpers_file: Option<String>,
    threads: Option<usize>,
    list: bool,
    json: bool,
}

fn parse_args() -> Result<Option<Args>, String> {
    let mut args = Args {
        mission: None,
        players: None,
        games: 1000,
        seed: 1,
        agent: AgentKind::Deduction,
        equipment: Vec::new(),
        goal: None,
        rules: Vec::new(),
        on_close: Vec::new(),
        on_miss: Vec::new(),
        compare: false,
        csv: None,
        missions_file: None,
        wires_file: None,
        equipment_file: None,
        helpers_file: None,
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
            "--mission" => args.mission = Some(value("--mission")?),
            "--players" => args.players = Some(num("--players", value("--players")?)? as usize),
            "--games" => args.games = num("--games", value("--games")?)?,
            "--seed" => args.seed = num("--seed", value("--seed")?)?,
            "--agent" => args.agent = value("--agent")?.parse()?,
            "--equipment" => {
                args.equipment = value("--equipment")?
                    .split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .collect()
            }
            "--goal" => {
                let id = value("--goal")?;
                args.goal = match id.as_str() {
                    "none" => None,
                    _ => Some(GoalDef::preset(&id).ok_or_else(|| format!("unknown goal `{id}`"))?),
                };
            }
            "--rules" => {
                for id in value("--rules")?.split(',').map(str::trim) {
                    if !RulesDef::TURN_RULES.contains(&id) {
                        return Err(format!("unknown rule `{id}`"));
                    }
                    args.rules.push(id.to_string());
                }
            }
            "--on-close" => args.on_close = abilities(&value("--on-close")?)?,
            "--on-miss" => args.on_miss = abilities(&value("--on-miss")?)?,
            "--compare" => args.compare = true,
            "--csv" => args.csv = Some(value("--csv")?),
            "--missions-file" => args.missions_file = Some(value("--missions-file")?),
            "--wires-file" => args.wires_file = Some(value("--wires-file")?),
            "--equipment-file" => args.equipment_file = Some(value("--equipment-file")?),
            "--helpers-file" => args.helpers_file = Some(value("--helpers-file")?),
            "--threads" => args.threads = Some(num("--threads", value("--threads")?)? as usize),
            "--list" => args.list = true,
            "--json" => args.json = true,
            "-h" | "--help" => return Ok(None),
            other => return Err(format!("unknown option `{other}`")),
        }
    }
    Ok(Some(args))
}

fn abilities(list: &str) -> Result<Vec<Ability>, String> {
    if list == "all" {
        return Ok(Ability::ALL.to_vec());
    }
    list.split(',')
        .map(str::trim)
        .map(|id| Ability::from_id(id).ok_or_else(|| format!("unknown ability `{id}`")))
        .collect()
}

/// Puts the goal, turn rules and events of the command line on a mission.
/// Returns whether anything changed.
fn override_rules(rules: &mut RulesDef, args: &Args) -> bool {
    let before = rules.clone();
    if let Some(goal) = &args.goal {
        rules.goal = Some(goal.clone());
    }
    for id in &args.rules {
        rules.enable(id);
    }
    if !args.on_close.is_empty() {
        rules.events.on_value_closed = args.on_close.clone();
    }
    if !args.on_miss.is_empty() {
        rules.events.on_miss = args.on_miss.clone();
    }
    *rules != before
}

fn read(path: &str) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))
}

fn effect_name(effect: &Effect) -> &'static str {
    match effect {
        Effect::RevealParity { .. } => "reveal_parity",
        Effect::Compare { .. } => "compare",
        Effect::DoubleGuess {} => "double_guess",
        Effect::AbsorbFailure {} => "absorb_failure",
        Effect::SwapWires {} => "swap_wires",
        Effect::Peek {} => "peek",
    }
}

/// Plays `games` games on `threads` threads; the result does not depend on
/// the thread count.
fn play_batch(
    config: &Config,
    players: usize,
    args: &Args,
    threads: usize,
) -> Result<Vec<GameRecord>, String> {
    let threads = threads.clamp(1, args.games.max(1) as usize);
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
                        done.push((i, run_game(config, players, seed, args.agent)?));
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
    Ok(records.into_iter().map(|(_, r)| r).collect())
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
    let cards = match &args.equipment_file {
        Some(path) => EquipmentSet::from_json(&read(path)?).map_err(|e| e.to_string())?,
        None => EquipmentSet::builtin(),
    };
    let helpers = match &args.helpers_file {
        Some(path) => HelperSet::from_json(&read(path)?).map_err(|e| e.to_string())?,
        None => HelperSet::builtin(),
    }
    .helpers;
    if args.list {
        for m in &missions.missions {
            println!(
                "{}\t{}\tplayers {}-{}\t{}\t{}",
                m.number.map_or(String::new(), |n| n.to_string()),
                m.id,
                m.players.min,
                m.players.max,
                m.title.as_deref().unwrap_or(""),
                m.description.as_deref().unwrap_or("")
            );
        }
        println!("helpers:");
        for h in &helpers {
            println!("{}\t{}", h.id, h.name);
        }
        println!("goals:");
        for id in GoalDef::PRESETS {
            println!("{id}");
        }
        println!("equipment:");
        for c in &cards.equipment {
            let unlock = match c.unlock {
                Some(Unlock::Cut(u)) => format!("unlock: {} cut of value {}", u.count, u.value),
                None => "unlocked".to_string(),
            };
            println!(
                "{}\t{}\t{} x{}\t{}\t{}",
                c.number.map_or(String::new(), |n| n.to_string()),
                c.id,
                effect_name(&c.effect),
                c.uses,
                unlock,
                c.description.as_deref().unwrap_or("")
            );
        }
        return Ok(());
    }
    let equipment = cards.pick(&args.equipment).map_err(|e| e.to_string())?;
    let threads = args
        .threads
        .or_else(|| std::thread::available_parallelism().ok().map(|n| n.get()))
        .unwrap_or(1);
    let started = Instant::now();

    // One entry per (mission, players) to play.
    let mut jobs: Vec<(Config, usize)> = Vec::new();
    if args.compare {
        for m in &missions.missions {
            if args.mission.as_ref().is_some_and(|id| *id != m.id) {
                continue;
            }
            for players in compare_players(m) {
                if args.players.is_some_and(|p| p != players) {
                    continue;
                }
                let mut config = Config {
                    registry: registry.clone(),
                    mission: m.clone(),
                    equipment: equipment.clone(),
                    helpers: helpers.clone(),
                };
                if override_rules(&mut config.mission.rules, &args) {
                    // Not every goal fits every mission.
                    if let Err(e) = WireCoop::new_game(&config, players, args.seed) {
                        eprintln!("skipped {} with {players} players: {e}", config.mission.id);
                        continue;
                    }
                }
                jobs.push((config, players));
            }
        }
        if jobs.is_empty() {
            return Err("no mission and player count to compare (see --list)".to_string());
        }
    } else {
        let id = args
            .mission
            .as_deref()
            .unwrap_or(wire_coop::data::DEFAULT_MISSION);
        let mut mission = missions
            .get(id)
            .ok_or_else(|| format!("unknown mission `{id}` (see --list)"))?
            .clone();
        override_rules(&mut mission.rules, &args);
        let config = Config {
            registry,
            mission,
            equipment,
            helpers,
        };
        jobs.push((config, args.players.unwrap_or(4)));
    }

    let mut summaries: Vec<Summary> = Vec::new();
    for (config, players) in &jobs {
        let records = play_batch(config, *players, &args, threads)?;
        summaries.push(
            summarize(
                &config.mission.id,
                *players,
                args.agent,
                args.seed,
                &records,
            )
            .with_config(config),
        );
    }

    if let Some(path) = &args.csv {
        std::fs::write(path, to_csv(&summaries)).map_err(|e| format!("{path}: {e}"))?;
    }
    if args.json {
        let json = if args.compare {
            serde_json::to_string_pretty(&summaries)
        } else {
            serde_json::to_string_pretty(&summaries[0])
        };
        println!("{}", json.map_err(|e| e.to_string())?);
    } else if args.compare {
        print!("{}", format_table(&summaries));
    } else {
        print_summary(&summaries[0]);
    }
    eprintln!(
        "{} games in {:.2} s on {} thread(s)",
        summaries.iter().map(|s| s.games).sum::<u64>(),
        started.elapsed().as_secs_f64(),
        threads
    );
    Ok(())
}

fn print_summary(summary: &Summary) {
    println!(
        "mission {}  players {}  agent {}  games {}  seed {}",
        summary.mission,
        summary.players,
        summary.agent.as_str(),
        summary.games,
        summary.seed
    );
    if let Some(goal) = &summary.goal {
        println!("goal          {goal}");
    }
    if !summary.rules.is_empty() {
        println!("rules         {}", summary.rules.join(", "));
    }
    if !summary.equipment.is_empty() {
        println!("equipment     {}", summary.equipment.join(", "));
    }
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
