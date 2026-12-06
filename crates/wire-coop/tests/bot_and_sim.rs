//! The bot with equipment, user data in the simulator, and the comparison
//! table and CSV.

use engine::{play, Agent, Game};
use wire_coop::data::{EquipmentSet, MissionSet, Registry};
use wire_coop::sim::{
    compare_players, format_table, simulate, summarize, to_csv, AgentKind, Summary,
};
use wire_coop::{Config, DeductionAgent, Mission, WireCoop};

fn builtin_cards(ids: &[&str]) -> Vec<wire_coop::Equipment> {
    EquipmentSet::builtin().pick(ids).unwrap()
}

fn play_with(cfg: &Config, players: usize, seed: u64, threshold: f64) -> WireCoop {
    let mut g = WireCoop::new_game(cfg, players, seed).unwrap();
    let mut seats: Vec<Box<dyn Agent<WireCoop>>> = (0..players)
        .map(|p| {
            Box::new(DeductionAgent::new(seed * 31 + p as u64).with_threshold(threshold))
                as Box<dyn Agent<WireCoop>>
        })
        .collect();
    play(&mut g, &mut seats, 1000).unwrap();
    g
}

#[test]
fn the_bot_spends_cards_only_below_its_threshold() {
    let cfg = Config::default().with_equipment(builtin_cards(&[
        "example-spyglass",
        "example-parity-probe",
        "example-twin-guess",
    ]));
    let total: u32 = cfg.equipment.iter().map(|c| c.uses).sum();
    let mut spent_when_eager = 0;
    for seed in 0..6 {
        let never = play_with(&cfg, 4, seed, 0.0);
        assert_eq!(
            never.uses_left.iter().sum::<u32>(),
            total,
            "seed {seed}: a bot with threshold 0 keeps its cards"
        );
        let eager = play_with(&cfg, 4, seed, 1.01);
        spent_when_eager += total - eager.uses_left.iter().sum::<u32>();
    }
    assert!(
        spent_when_eager > 6,
        "an eager bot uses its cards: {spent_when_eager}"
    );
}

#[test]
fn equipment_raises_the_win_rate_of_the_bot() {
    let plain = Config::default();
    let equipped = Config::default().with_equipment(builtin_cards(&[
        "example-spyglass",
        "example-parity-probe",
        "example-twin-guess",
        "example-safety-fuse",
    ]));
    let without = simulate(&plain, 4, 400, 9, AgentKind::Deduction).unwrap();
    let with = simulate(&equipped, 4, 400, 9, AgentKind::Deduction).unwrap();
    assert!(
        with.win_rate > without.win_rate + 0.15,
        "{:.3} with the cards, {:.3} without",
        with.win_rate,
        without.win_rate
    );
    assert_eq!(with.equipment.len(), 4);
    assert!(without.equipment.is_empty());
}

#[test]
fn every_effect_can_be_simulated_with_either_bot() {
    let cards = EquipmentSet::from_json(
        r#"[
            {"id": "t-parity", "uses": 2, "effect": {"type": "reveal_parity", "modulus": 3}},
            {"id": "t-compare", "uses": 2, "effect": {"type": "compare"}},
            {"id": "t-compare-eq", "uses": 1, "effect": {"type": "compare", "or_equal": true}},
            {"id": "t-twin", "uses": 1, "effect": {"type": "double_guess"}},
            {"id": "t-fuse", "uses": 1, "effect": {"type": "absorb_failure"}},
            {"id": "t-swap", "uses": 1, "effect": {"type": "swap_wires"}},
            {"id": "t-spy", "uses": 2, "effect": {"type": "peek"}}
        ]"#,
    )
    .unwrap();
    for id in ["example-basic", "example-ordered", "example-blind-tokens"] {
        let cfg = Config::builtin_mission(id)
            .unwrap()
            .with_equipment(cards.equipment.clone());
        for kind in [AgentKind::Deduction, AgentKind::Random] {
            let s = simulate(&cfg, 3, 20, 5, kind).unwrap();
            assert_eq!(s.games, 20, "{id} {kind:?}");
            assert_eq!(s.equipment.len(), 7);
        }
    }
}

/// A mission and equipment written like a user would: only JSON, no Rust.
#[test]
fn user_json_missions_and_equipment_are_simulated() {
    let registry = Registry::from_json(
        r#"{"kinds": {
            "red": {"values": [1, 2, 3, 4, 5, 6], "copies": 3},
            "trap": {"sort_pos": [2.5, 4.5], "copies": 1, "ends_game_on_cut": true}
        }}"#,
    )
    .unwrap();
    let missions = MissionSet::from_json(
        r#"{"missions": [{
            "id": "user-mission",
            "description": "written by the user",
            "players": {"min": 2, "max": 4},
            "wires": {"red": 3, "trap:2.5": 1},
            "failure_limit": 4,
            "setup": {"face_up_start": 1},
            "rules": {"hidden_tokens": true, "communication": true,
                      "sequence": [["red:1", "red:2", "red:3"], ["red:4", "red:5", "red:6"]],
                      "turn_limit": 40}
        }]}"#,
    )
    .unwrap();
    let cards = EquipmentSet::from_json(
        r#"{"equipment": [
            {"id": "user-card", "uses": 2, "effect": {"type": "peek"}},
            {"id": "user-order", "uses": 2, "effect": {"type": "compare", "or_equal": true}}
        ]}"#,
    )
    .unwrap();
    let cfg = Config {
        registry,
        mission: missions.get("user-mission").unwrap().clone(),
        equipment: cards.pick(&["user-card", "user-order"]).unwrap(),
        helpers: wire_coop::HelperSet::builtin().helpers,
    };
    for players in 2..=4 {
        let s = simulate(&cfg, players, 40, 3, AgentKind::Deduction).unwrap();
        assert_eq!(s.mission, "user-mission");
        assert_eq!(s.equipment, vec!["user-card", "user-order"]);
        assert_eq!(s.games, 40);
        assert_eq!(s.wins + s.losses.values().sum::<u64>(), 40);
    }
}

fn mission_with_players(min: usize, max: usize) -> Mission {
    MissionSet::from_json(&format!(
        r#"[{{"id": "m", "players": {{"min": {min}, "max": {max}}}, "wires": {{"number": 1}}}}]"#
    ))
    .unwrap()
    .missions
    .remove(0)
}

#[test]
fn compare_covers_two_to_five_players_within_the_mission_range() {
    let range = |m: &Mission| compare_players(m).collect::<Vec<_>>();
    assert_eq!(range(&mission_with_players(2, 5)), vec![2, 3, 4, 5]);
    assert_eq!(range(&mission_with_players(3, 5)), vec![3, 4, 5]);
    assert_eq!(range(&mission_with_players(2, 4)), vec![2, 3, 4]);
    assert_eq!(range(&mission_with_players(2, 8)), vec![2, 3, 4, 5]);
    assert_eq!(range(&mission_with_players(6, 8)), Vec::<usize>::new());
    // Every built-in example mission is compared at every count it supports.
    for m in &MissionSet::builtin().missions {
        let counts = range(m);
        assert!(!counts.is_empty(), "{}", m.id);
        assert!(counts.iter().all(|c| (2..=5).contains(c)), "{}", m.id);
    }
}

fn some_summaries() -> Vec<Summary> {
    let mut rows = Vec::new();
    for id in ["example-basic", "example-short"] {
        let cfg = Config::builtin_mission(id).unwrap();
        for players in compare_players(&cfg.mission) {
            rows.push(simulate(&cfg, players, 20, 1, AgentKind::Deduction).unwrap());
        }
    }
    rows
}

#[test]
fn the_table_has_a_row_per_mission_and_player_count() {
    let rows = some_summaries();
    let table = format_table(&rows);
    let lines: Vec<&str> = table.lines().collect();
    assert_eq!(lines.len(), rows.len() + 1);
    for word in ["mission", "players", "win rate", "95% CI", "avg failures"] {
        assert!(lines[0].contains(word), "{word}: {}", lines[0]);
    }
    for (line, row) in lines[1..].iter().zip(&rows) {
        assert!(line.starts_with(&row.mission), "{line}");
        assert!(line.contains('%'));
        assert!(line.contains(&format!("{:.2}", row.avg_failures)), "{line}");
    }
    // 4 + 3 rows of the two missions.
    assert_eq!(rows.len(), 7);
    // All columns line up.
    let width = lines[0].len();
    assert!(lines.iter().all(|l| l.len() == width), "{table}");
}

#[test]
fn csv_has_one_row_per_summary_and_quotes_when_needed() {
    let rows = some_summaries();
    let csv = to_csv(&rows);
    let lines: Vec<&str> = csv.lines().collect();
    assert_eq!(lines.len(), rows.len() + 1);
    assert!(lines[0].starts_with("mission,players,agent,equipment,games,seed,wins,win_rate,"));
    assert!(lines[0].ends_with("loss_failure_limit,loss_hazard,loss_turn_limit,loss_stalemate"));
    let columns = lines[0].split(',').count();
    for (line, row) in lines[1..].iter().zip(&rows) {
        assert_eq!(line.split(',').count(), columns, "{line}");
        assert!(line.starts_with(&format!("{},{},deduction,,20,1,", row.mission, row.players)));
    }
    // Equipment ids are joined; odd mission ids are quoted.
    let mut odd = summarize("a,\"b\"", 3, AgentKind::Random, 2, &[]);
    odd.equipment = vec!["x".to_string(), "y".to_string()];
    let csv = to_csv(&[odd]);
    let row = csv.lines().nth(1).unwrap();
    assert!(
        row.starts_with("\"a,\"\"b\"\"\",3,random,x;y,0,2,0,"),
        "{row}"
    );
}
