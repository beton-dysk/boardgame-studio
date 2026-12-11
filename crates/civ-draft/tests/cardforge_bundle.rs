//! Self-check of `tools/cardforge_bundle.py` on the placeholder dictionary in
//! `tools/fixtures/`. Needs Python 3 (`$PYTHON`, else `python3`, else `python`).

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use civ_draft::data::cards;
use serde_json::{json, Value};

fn manifest_dir() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn run_tool(args: &[&Path]) -> Output {
    let script = manifest_dir().join("tools/cardforge_bundle.py");
    let candidates: Vec<String> = match std::env::var("PYTHON") {
        Ok(p) => vec![p],
        Err(_) => vec!["python3".into(), "python".into()],
    };
    for python in &candidates {
        let result = Command::new(python)
            .arg("-I")
            .arg(&script)
            .args(args)
            .output();
        if let Ok(output) = result {
            return output;
        }
    }
    panic!("no Python interpreter found (tried {candidates:?}); set PYTHON");
}

fn temp(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("civ-draft-bundle-{}-{name}", std::process::id()))
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// Runs `to-bundle` with the fixture dictionary and returns the bundle text.
fn to_bundle(name: &str) -> String {
    let out = temp(&format!("{name}.json"));
    let fixture = manifest_dir().join("tools/fixtures/dictionary.json");
    let output = run_tool(&[Path::new("to-bundle"), &fixture, Path::new("-o"), &out]);
    assert!(
        output.status.success(),
        "to-bundle failed:\n{}",
        stderr(&output)
    );
    let text = std::fs::read_to_string(&out).expect("bundle written");
    let _ = std::fs::remove_file(&out);
    text
}

/// Runs `from-bundle` on a bundle text; Ok(cards.json text) or Err(stderr).
fn from_bundle(name: &str, bundle: &str) -> Result<String, String> {
    let input = temp(&format!("{name}-in.json"));
    let out = temp(&format!("{name}-cards.json"));
    std::fs::write(&input, bundle).unwrap();
    let output = run_tool(&[Path::new("from-bundle"), &input, Path::new("-o"), &out]);
    let _ = std::fs::remove_file(&input);
    if !output.status.success() {
        return Err(stderr(&output));
    }
    let text = std::fs::read_to_string(&out).expect("cards written");
    let _ = std::fs::remove_file(&out);
    Ok(text)
}

fn committed_cards() -> String {
    std::fs::read_to_string(manifest_dir().join("data/cards.json")).unwrap()
}

#[test]
fn round_trip_reproduces_cards_json_byte_for_byte() {
    let bundle = to_bundle("round-trip");
    let cards = from_bundle("round-trip", &bundle).expect("from-bundle succeeds");
    assert!(
        cards == committed_cards(),
        "cards.json -> bundle -> cards.json changed the file"
    );
}

#[test]
fn bundle_has_one_card_per_copy_and_typed_effects() {
    let text = to_bundle("shape");
    assert_eq!(text, to_bundle("shape-again"), "output is deterministic");
    let bundle: Value = serde_json::from_str(&text).unwrap();

    assert_eq!(bundle["format"], "card-forge-game/1");
    assert_eq!(bundle["id"], "fixture-game");
    assert_eq!(bundle["sets"], json!(["base"]));
    let game = &bundle["game"];
    assert_eq!(game["name"], "Fixture game");
    for v in [
        "resource", "symbol", "category", "age", "players", "side", "scope", "counter",
    ] {
        assert!(game["variables"][v]["values"].is_object(), "variable {v}");
    }
    assert_eq!(
        game["variables"]["resource"]["values"]["coin"],
        json!({"label": "Res-Coin", "icon": "icon-coin", "kind": "currency"})
    );
    assert_eq!(
        game["variables"]["category"]["values"]["raw"],
        json!({"label": "Cat-1", "color": "#8b5a2b", "icon": "cat-1"})
    );
    // Dictionary text templates: the bundle section first, else the dictionary template.
    assert_eq!(
        game["effects"]["produce"]["text"],
        "BP {options} {untradeable}"
    );
    assert_eq!(game["effects"]["points"]["text"], "VP {points}");
    assert!(game["effects"]["points_per"].get("text").is_none());
    for t in [
        "produce",
        "points",
        "coins",
        "shields",
        "science",
        "science_choice",
        "trade_discount",
        "coins_per",
        "points_per",
        "free_build_once_per_age",
        "build_from_discard",
        "play_seventh_card",
        "copy_neighbour_guild",
    ] {
        assert!(game["effects"][t]["label"].is_string(), "effect type {t}");
    }

    let elements = bundle["elements"].as_array().unwrap();
    assert_eq!(elements.len(), 1);
    let element = &elements[0];
    assert_eq!(element["id"], "buildings");
    assert_eq!(element["kind"], "cards");
    assert_eq!(element["set"], "base");
    let fields: Vec<&str> = element["fields"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["id"].as_str().unwrap())
        .collect();
    assert_eq!(
        fields,
        ["name", "key", "age", "players", "category", "cost", "chain_to", "effects"]
    );

    let deck = element["cards"].as_array().unwrap();
    let copies: usize = cards().iter().map(|c| c.min_players.len()).sum();
    assert_eq!(deck.len(), copies);
    let by_id = |id: &str| &deck.iter().find(|c| c["id"] == id).unwrap()["values"];
    assert_eq!(
        *by_id("timber-yard-i-3"),
        json!({"name": "Card B", "key": "Timber Yard", "age": "1", "players": "3", "category": "raw",
               "cost": {"coin": 1},
               "effects": [{"type": "produce", "options": [{"stone": 1}, {"wood": 1}]}]})
    );
    assert_eq!(
        by_id("altar-i-5")["chain_to"],
        json!(["temple-ii-3", "temple-ii-6"])
    );
    assert_eq!(by_id("forum-ii-3")["effects"][0]["untradeable"], true);
    assert_eq!(
        by_id("scientists-guild-iii-3")["effects"],
        json!([{"type": "science_choice"}])
    );
}

/// The values of one card of a parsed bundle.
fn card_mut<'a>(bundle: &'a mut Value, id: &str) -> &'a mut Value {
    let deck = bundle["elements"][0]["cards"].as_array_mut().unwrap();
    &mut deck.iter_mut().find(|c| c["id"] == id).unwrap()["values"]
}

#[test]
fn from_bundle_rejects_bundles_outside_the_format_or_the_rules() {
    let bundle: Value = serde_json::from_str(&to_bundle("reject")).unwrap();
    let edit = |f: &dyn Fn(&mut Value)| {
        let mut b = bundle.clone();
        f(&mut b);
        serde_json::to_string_pretty(&b).unwrap()
    };

    let unknown_resource = edit(&|b| card_mut(b, "baths-i-3")["cost"] = json!({"marble": 1}));
    let err = from_bundle("unknown-resource", &unknown_resource).unwrap_err();
    assert!(err.contains("unknown value 'marble'"), "{err}");

    let wrong_format = edit(&|b| b["format"] = json!("card-forge-game/0"));
    assert!(from_bundle("wrong-format", &wrong_format)
        .unwrap_err()
        .contains("format"));

    let copies_differ = edit(&|b| {
        card_mut(b, "altar-i-5")["effects"] = json!([{"type": "points", "points": 3}]);
    });
    let err = from_bundle("copies-differ", &copies_differ).unwrap_err();
    assert!(err.contains("copies of Altar (age 1) differ"), "{err}");

    let bad_chain = edit(&|b| {
        card_mut(b, "altar-i-3")["chain_to"] = json!(["nowhere-ii-3"]);
        card_mut(b, "altar-i-5")["chain_to"] = json!(["nowhere-ii-3"]);
    });
    let err = from_bundle("bad-chain", &bad_chain).unwrap_err();
    assert!(err.contains("unknown card 'nowhere-ii-3'"), "{err}");

    // The studio only warns about missing values; the rules need them.
    let missing = edit(&|b| {
        card_mut(b, "baths-i-3")
            .as_object_mut()
            .unwrap()
            .remove("key");
        card_mut(b, "altar-i-3")["effects"] = json!([{"type": "points"}]);
        card_mut(b, "baths-i-7")["effects"] = json!([{"type": "free_build_once_per_age"}]);
    });
    let err = from_bundle("missing", &missing).unwrap_err();
    assert!(err.contains("card baths-i-3: missing key"), "{err}");
    assert!(
        err.contains("card altar-i-3: effect 1 (points): missing points"),
        "{err}"
    );
    assert!(!err.contains("baths-i-7"), "{err}");
}
