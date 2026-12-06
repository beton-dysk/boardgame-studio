//! Bots and the simulator.

use wire_coop::sim::{run_batch, simulate, summarize, wilson_95, AgentKind};
use wire_coop::Config;

#[test]
fn deduction_bot_beats_random_by_a_wide_margin() {
    let config = Config::default();
    let games = 400;
    let smart = simulate(&config, 4, games, 7, AgentKind::Deduction).unwrap();
    let random = simulate(&config, 4, games, 7, AgentKind::Random).unwrap();
    assert!(
        smart.win_rate >= 0.10,
        "deduction bot wins {:.1}%",
        100.0 * smart.win_rate
    );
    assert!(
        random.win_rate <= 0.02,
        "random bot wins {:.1}%",
        100.0 * random.win_rate
    );
    assert!(
        smart.ci95_low > random.ci95_high,
        "the confidence intervals are apart: {smart:?} {random:?}"
    );
    // The bot makes real progress: it survives much longer than chance.
    assert!(smart.avg_turns > 3.0 * random.avg_turns);
}

#[test]
fn deduction_bot_wins_the_easier_missions_more_often() {
    let short = Config::builtin_mission("example-short").unwrap();
    let basic = Config::default();
    let easy = simulate(&short, 3, 300, 3, AgentKind::Deduction).unwrap();
    let hard = simulate(&basic, 5, 300, 3, AgentKind::Deduction).unwrap();
    assert!(easy.win_rate > hard.win_rate, "{easy:?} {hard:?}");
}

#[test]
fn hazards_are_a_loss_cause_the_bot_mostly_avoids() {
    let config = Config::builtin_mission("example-hazard").unwrap();
    let smart = simulate(&config, 4, 300, 5, AgentKind::Deduction).unwrap();
    let random = simulate(&config, 4, 300, 5, AgentKind::Random).unwrap();
    assert!(smart.win_rate > random.win_rate);
    let hazard_losses = |s: &wire_coop::sim::Summary| *s.losses.get("hazard").unwrap_or(&0);
    assert!(
        hazard_losses(&smart) < smart.games / 2,
        "the bot loses to hazards in {} of {} games",
        hazard_losses(&smart),
        smart.games
    );
}

#[test]
fn batches_are_reproducible() {
    let config = Config::default();
    let a = run_batch(&config, 3, 40, 11, AgentKind::Deduction).unwrap();
    let b = run_batch(&config, 3, 40, 11, AgentKind::Deduction).unwrap();
    let c = run_batch(&config, 3, 40, 12, AgentKind::Deduction).unwrap();
    assert_eq!(a, b);
    assert_ne!(a, c);
}

#[test]
fn summaries_add_up() {
    let config = Config::builtin_mission("example-hazard").unwrap();
    let records = run_batch(&config, 4, 200, 1, AgentKind::Random).unwrap();
    let s = summarize("example-hazard", 4, AgentKind::Random, 1, &records);
    assert_eq!(s.games, 200);
    assert_eq!(s.wins + s.losses.values().sum::<u64>(), 200);
    assert!(s.ci95_low <= s.win_rate && s.win_rate <= s.ci95_high);
    assert!(s.avg_failures >= 1.0 && s.avg_failures <= 4.0);
    let json = serde_json::to_value(&s).unwrap();
    assert_eq!(json["agent"], "random");
    assert_eq!(json["games"], 200);
}

#[test]
fn wilson_interval_is_sane() {
    let (lo, hi) = wilson_95(50, 100);
    assert!(
        (lo - 0.404).abs() < 0.005 && (hi - 0.596).abs() < 0.005,
        "{lo} {hi}"
    );
    let (lo, hi) = wilson_95(0, 100);
    assert_eq!(lo, 0.0);
    assert!(hi > 0.0 && hi < 0.05);
    let (lo, hi) = wilson_95(100, 100);
    assert!(lo > 0.95 && hi == 1.0);
    assert_eq!(wilson_95(0, 0), (0.0, 1.0));
}

#[test]
fn simulator_reports_bad_input() {
    let config = Config::default();
    assert!(simulate(&config, 9, 1, 1, AgentKind::Random).is_err());
    assert!("nobody".parse::<AgentKind>().is_err());
    assert_eq!("deduction".parse::<AgentKind>(), Ok(AgentKind::Deduction));
}
