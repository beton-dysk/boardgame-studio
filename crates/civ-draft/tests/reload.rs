//! Cards from a card-forge bundle and replacing the active cards. The bundle
//! is written by `tools/cardforge_bundle.py` from `data/cards.json`, so these
//! tests need Python 3 (`$PYTHON`, else `python3`).
//!
//! Only `leases_protect_running_games` replaces the (process-wide) active
//! cards; the other tests do not look at them.

use civ_draft::data::{card, card_by_key, cards_value, lease_cards, CardSet};
use serde_json::{json, Value};
use std::path::Path;
use std::process::Command;

const CARDS_JSON: &str = include_str!("../data/cards.json");

fn bundle() -> Value {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let python = std::env::var("PYTHON").unwrap_or_else(|_| "python3".into());
    let output = Command::new(python)
        .arg("-I")
        .arg(dir.join("tools/cardforge_bundle.py"))
        .arg("to-bundle")
        .arg(dir.join("tools/fixtures/dictionary.json"))
        .output()
        .expect("Python 3 is needed; set PYTHON");
    assert!(output.status.success(), "to-bundle failed");
    serde_json::from_slice(&output.stdout).expect("bundle JSON")
}

/// Applies `change` to the values of every copy of the card `key`.
fn edit(bundle: &mut Value, key: &str, change: impl Fn(&mut Value)) {
    let cards = bundle["elements"][0]["cards"].as_array_mut().unwrap();
    let mut found = false;
    for c in cards.iter_mut().filter(|c| c["values"]["key"] == key) {
        change(&mut c["values"]);
        found = true;
    }
    assert!(found, "no card {key}");
}

fn load(bundle: &Value) -> Result<CardSet, String> {
    CardSet::from_bundle(&bundle.to_string())
}

#[test]
fn a_bundle_of_cards_json_gives_identical_cards() {
    let builtin = CardSet::from_cards_json(CARDS_JSON).unwrap();
    let mut b = bundle();
    let set = load(&b).unwrap();
    assert_eq!(set.cards(), builtin.cards());

    // Looks and texts are no concern of the rules.
    b["art"] = json!({"style": "x"});
    b["game"]["styles"]["extra"] = json!({"label": "Extra"});
    edit(&mut b, "Baths", |v| {
        v["art"] = json!("baths.png");
        v["flavour"] = json!("text");
        v.as_object_mut().unwrap().remove("name");
        v["effects"][0]["text"] = json!("3 points");
    });
    assert_eq!(load(&b).unwrap().cards(), builtin.cards());
}

#[test]
fn invalid_bundles_are_refused_with_a_reason() {
    let good = bundle();
    let refused = |change: &dyn Fn(&mut Value)| {
        let mut b = good.clone();
        change(&mut b);
        load(&b).unwrap_err()
    };
    assert!(CardSet::from_bundle("{ broken")
        .unwrap_err()
        .contains("not JSON"));
    assert!(refused(&|b| b["format"] = json!("card-forge-game/0")).contains("format"));
    assert!(refused(&|b| b["elements"] = json!([])).contains("no element"));
    let err = refused(&|b| edit(b, "Baths", |v| v["cost"] = json!({"marble": 1})));
    assert!(err.contains("unknown resource `marble`"), "{err}");
    let err = refused(&|b| edit(b, "Baths", |v| v["effects"] = json!([{"type": "points"}])));
    assert!(err.contains("missing points"), "{err}");
    let err = refused(&|b| edit(b, "Baths", |v| v["chain_to"] = json!(["nowhere-ii-3"])));
    assert!(err.contains("unknown card nowhere-ii-3"), "{err}");
    let err = refused(&|b| {
        let cards = b["elements"][0]["cards"].as_array_mut().unwrap();
        cards[0]["values"]["cost"] = json!({"coin": 9});
    });
    assert!(err.contains("differ"), "{err}");
    // A card less: the decks could not be dealt, so a game would panic.
    let err = refused(&|b| {
        let cards = b["elements"][0]["cards"].as_array_mut().unwrap();
        let i = cards.iter().position(|c| c["id"] == "baths-i-7").unwrap();
        cards.remove(i);
    });
    assert!(err.contains("deals"), "{err}");
}

#[test]
fn leases_protect_running_games() {
    let mut b = bundle();
    edit(&mut b, "Baths", |v| v["cost"] = json!({"coin": 2}));
    let changed = || Some(load(&b).unwrap());
    let baths = card_by_key("Baths", 1).unwrap();

    let running = lease_cards(|| None);
    let before = card(baths);
    let second = lease_cards(|| panic!("no reload while a game runs"));
    drop(running);
    let third = lease_cards(|| panic!("no reload while a game runs"));
    drop(second);
    drop(third);
    assert_eq!(card(baths).cost.coins, 0);

    let next = lease_cards(changed);
    assert_eq!(card(baths).cost.coins, 2);
    assert_eq!(cards_value()[baths as usize]["cost"], json!({"coin": 2}));
    // References taken before stay valid.
    assert_eq!(before.cost.coins, 0);
    drop(next);
}
