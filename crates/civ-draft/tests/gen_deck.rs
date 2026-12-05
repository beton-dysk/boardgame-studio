//! Self-check of `tools/gen_deck.py` on the placeholder dictionary in
//! `tools/fixtures/`. Needs Python 3 (`$PYTHON`, else `python3`, else `python`).

use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use std::process::{Command, Output};

use civ_draft::data::cards;
use serde_json::Value;

fn run_generator(out: &Path) -> Output {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let script = dir.join("tools/gen_deck.py");
    let fixture = dir.join("tools/fixtures/dictionary.json");
    let candidates: Vec<String> = match std::env::var("PYTHON") {
        Ok(p) => vec![p],
        Err(_) => vec!["python3".into(), "python".into()],
    };
    for python in &candidates {
        let result = Command::new(python)
            .arg("-I")
            .arg(&script)
            .arg(&fixture)
            .arg("-o")
            .arg(out)
            .output();
        if let Ok(output) = result {
            return output;
        }
    }
    panic!("no Python interpreter found (tried {candidates:?}); set PYTHON");
}

/// Cards of the generated deck: every `key: <json>` line, grouped per `- ` item.
fn parse_cards(yaml: &str) -> Vec<BTreeMap<String, Value>> {
    let body = yaml.split_once("\ncards:\n").expect("a cards: section").1;
    let mut cards: Vec<BTreeMap<String, Value>> = Vec::new();
    for line in body.lines() {
        let (start, rest) = if let Some(rest) = line.strip_prefix("  - ") {
            (true, rest)
        } else {
            (false, line.strip_prefix("    ").expect("card field indent"))
        };
        let (key, value) = rest.split_once(": ").expect("key: value");
        let value: Value = serde_json::from_str(value).expect("JSON-quoted value");
        if start {
            cards.push(BTreeMap::new());
        }
        cards.last_mut().unwrap().insert(key.to_string(), value);
    }
    cards
}

fn generate(name: &str) -> (String, String) {
    let out = std::env::temp_dir().join(format!(
        "civ-draft-gen-deck-{}-{name}.yaml",
        std::process::id()
    ));
    let output = run_generator(&out);
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(output.status.success(), "gen_deck.py failed:\n{stderr}");
    let yaml = std::fs::read_to_string(&out).expect("deck written");
    let _ = std::fs::remove_file(&out);
    (yaml, stderr)
}

#[test]
fn generator_writes_one_card_per_copy_with_stable_ids() {
    let (yaml, stderr) = generate("a");
    let deck = parse_cards(&yaml);

    let copies: usize = cards().iter().map(|c| c.min_players.len()).sum();
    assert_eq!(deck.len(), copies);
    let ids: HashSet<&str> = deck.iter().map(|c| c["id"].as_str().unwrap()).collect();
    assert_eq!(ids.len(), copies, "ids are unique");

    let roman = ["i", "ii", "iii"];
    for c in cards() {
        for n in &c.min_players {
            let slug = c
                .key
                .to_lowercase()
                .split(|ch: char| !ch.is_ascii_alphanumeric())
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join("-");
            let id = format!("{slug}-{}-{n}", roman[c.age as usize - 1]);
            assert!(ids.contains(id.as_str()), "missing {id}");
        }
    }

    let by_id = |id: &str| deck.iter().find(|c| c["id"] == id).unwrap();
    // Header, names from the dictionary and the English-key fallback.
    assert!(yaml.contains("\nname: \"Fixture deck\"\n"));
    let timber = by_id("timber-yard-i-3");
    assert_eq!(timber["effect"], "timber-yard");
    assert_eq!(timber["age"], "I");
    assert_eq!(timber["players"], "3+");
    assert_eq!(timber["category"], "Cat-1");
    assert_eq!(timber["name"], "Card B");
    assert_eq!(timber["cost"], serde_json::json!(["icon-coin"]));
    assert_eq!(timber["produce"], "P :icon-3: / :icon-1:");
    assert!(!timber.contains_key("effects"));
    assert_eq!(by_id("ore-vein-i-4")["name"], "Ore Vein");

    // Amounts above one become badges; untradeable production has its own template.
    let temple = by_id("temple-ii-3");
    assert_eq!(temple["name"], "Card D");
    assert_eq!(
        temple["cost"],
        serde_json::json!(["icon-1", "icon-2", "icon-5"])
    );
    assert_eq!(temple["effects"], "VP 3");
    assert_eq!(by_id("sawmill-ii-3")["produce"], "P :icon-1|2:");
    assert_eq!(
        by_id("forum-ii-3")["produce"],
        "PU :icon-5: / :icon-6: / :papyrus: (Res-5 / Res-6 / Res-7)"
    );

    // Missing entries are reported on stderr.
    for entry in [
        "cards.Ore Vein",
        "effects.points_per",
        "resources.papyrus.icon",
        "labels.defeat_tokens",
    ] {
        assert!(
            stderr.contains(&format!("missing dictionary entry {entry} ")),
            "{entry} not reported:\n{stderr}"
        );
    }
    assert!(!stderr.contains("cards.Timber Yard"));
}

#[test]
fn generator_output_is_deterministic() {
    assert_eq!(generate("b").0, generate("c").0);
}
