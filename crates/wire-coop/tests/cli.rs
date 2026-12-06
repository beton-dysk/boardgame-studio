//! The `wire-sim` binary: `--compare`, `--csv`, `--equipment` and user files.

use std::path::PathBuf;
use std::process::{Command, Output};
use wire_coop::data::MissionSet;
use wire_coop::sim::compare_players;

fn sim(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_wire-sim"))
        .args(args)
        .output()
        .expect("wire-sim runs")
}

fn stdout(out: &Output) -> String {
    assert!(
        out.status.success(),
        "wire-sim failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout.clone()).unwrap()
}

/// A path in the temp directory, unique to this test process.
fn temp(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("wire-sim-{}-{name}", std::process::id()))
}

#[test]
fn compare_prints_every_example_mission_at_every_player_count() {
    let csv = temp("compare.csv");
    let out = sim(&[
        "--compare",
        "--games",
        "8",
        "--threads",
        "2",
        "--csv",
        csv.to_str().unwrap(),
    ]);
    let table = stdout(&out);
    let lines: Vec<&str> = table.lines().collect();
    assert!(lines[0].contains("mission") && lines[0].contains("win rate"));
    let mut rows = 0;
    for m in &MissionSet::builtin().missions {
        for players in compare_players(m) {
            rows += 1;
            let found = lines.iter().any(|l| {
                let mut cols = l.split_whitespace();
                cols.next() == Some(m.id.as_str()) && cols.next() == Some(&players.to_string())
            });
            assert!(
                found,
                "no row for {} with {players} players:\n{table}",
                m.id
            );
        }
    }
    assert_eq!(lines.len(), rows + 1, "no other rows:\n{table}");
    // All counts 2-5 are covered somewhere.
    for players in 2..=5 {
        assert!(lines
            .iter()
            .any(|l| l.split_whitespace().nth(1) == Some(&players.to_string())));
    }

    let csv_text = std::fs::read_to_string(&csv).unwrap();
    std::fs::remove_file(&csv).ok();
    assert_eq!(csv_text.lines().count(), rows + 1);
    assert!(csv_text.starts_with("mission,players,agent,equipment,games,seed,wins,win_rate"));
}

#[test]
fn compare_can_be_narrowed_and_is_reproducible() {
    let args = [
        "--compare",
        "--mission",
        "example-basic",
        "--games",
        "30",
        "--seed",
        "4",
        "--equipment",
        "example-spyglass, example-safety-fuse",
    ];
    let a = stdout(&sim(&args));
    let b = stdout(&sim(&[&args[..], &["--threads", "1"]].concat()));
    assert_eq!(a, b, "the thread count does not change the numbers");
    assert_eq!(
        a.lines().count(),
        5,
        "four player counts and the header:\n{a}"
    );
    let only4 = stdout(&sim(&[
        "--compare",
        "--mission",
        "example-basic",
        "--players",
        "4",
        "--games",
        "5",
    ]));
    assert_eq!(only4.lines().count(), 2);
    let e = sim(&["--compare", "--mission", "nope", "--games", "5"]);
    assert!(!e.status.success());
}

#[test]
fn user_files_for_missions_and_equipment_run_without_code_changes() {
    let missions = temp("missions.json");
    let cards = temp("equipment.json");
    std::fs::write(
        &missions,
        r#"{"missions": [{
            "id": "user-mission", "players": {"min": 2, "max": 3},
            "wires": {"number": 2},
            "rules": {"communication": true, "turn_limit": 60}
        }]}"#,
    )
    .unwrap();
    std::fs::write(
        &cards,
        r#"[{"id": "user-peek", "uses": 3, "effect": {"type": "peek"}}]"#,
    )
    .unwrap();
    let (m, c) = (missions.to_str().unwrap(), cards.to_str().unwrap());
    let out = stdout(&sim(&[
        "--missions-file",
        m,
        "--equipment-file",
        c,
        "--equipment",
        "user-peek",
        "--mission",
        "user-mission",
        "--players",
        "3",
        "--games",
        "20",
    ]));
    assert!(out.contains("mission user-mission"), "{out}");
    assert!(out.contains("equipment     user-peek"), "{out}");
    assert!(out.contains("win rate"), "{out}");
    // Compare mode over the user file, with JSON output.
    let json = stdout(&sim(&[
        "--missions-file",
        m,
        "--equipment-file",
        c,
        "--equipment",
        "user-peek",
        "--compare",
        "--games",
        "10",
        "--json",
    ]));
    let rows: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(rows.as_array().unwrap().len(), 2, "2 and 3 players");
    assert_eq!(rows[0]["equipment"][0], "user-peek");
    // --list shows the user's cards.
    let list = stdout(&sim(&[
        "--missions-file",
        m,
        "--equipment-file",
        c,
        "--list",
    ]));
    assert!(
        list.contains("user-mission") && list.contains("user-peek"),
        "{list}"
    );
    // An unknown card is an error that names it.
    let bad = sim(&[
        "--equipment-file",
        c,
        "--equipment",
        "ghost",
        "--games",
        "2",
    ]);
    assert!(!bad.status.success());
    assert!(String::from_utf8_lossy(&bad.stderr).contains("ghost"));
    std::fs::remove_file(missions).ok();
    std::fs::remove_file(cards).ok();
}

#[test]
fn the_built_in_cards_are_listed() {
    let list = stdout(&sim(&["--list"]));
    for id in [
        "example-parity-probe",
        "example-twin-guess",
        "example-safety-fuse",
        "example-spyglass",
        "example-ordered",
    ] {
        assert!(list.contains(id), "{id}:\n{list}");
    }
    // The card numbers and the unlock conditions are listed too.
    let probe = list
        .lines()
        .find(|l| l.contains("example-parity-probe"))
        .unwrap();
    assert!(probe.starts_with("1\t"), "{probe}");
    assert!(probe.contains("unlock: 2 cut of value 1"), "{probe}");
    let spyglass = list
        .lines()
        .find(|l| l.contains("example-spyglass"))
        .unwrap();
    assert!(spyglass.contains("\tunlocked\t"), "{spyglass}");
}
