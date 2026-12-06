//! The mission numbers, Polish titles and mission cards, and the helper
//! cards file: built-in data and loader errors.

use wire_coop::{HelperEffect, HelperSet, MissionSet};

#[test]
fn built_in_missions_are_numbered_with_a_polish_title_and_card() {
    let ids = [
        "example-basic",
        "example-short",
        "example-neutral",
        "example-hazard",
        "example-ordered",
        "example-silent",
        "example-blind-tokens",
        "example-countdown",
        "example-adjacent",
    ];
    let set = MissionSet::builtin();
    assert_eq!(set.missions.len(), ids.len());
    for (i, m) in set.missions.iter().enumerate() {
        assert_eq!(m.id, ids[i], "the ids are kept, in campaign order");
        assert_eq!(m.number, Some(i as u32 + 1), "{}: numbered 1..n", m.id);
        let title = m.title.as_deref().unwrap_or("");
        assert!(!title.trim().is_empty(), "{}: a title", m.id);
        let card = m
            .card
            .as_ref()
            .unwrap_or_else(|| panic!("{}: a card", m.id));
        // The front is a short setup, the back the full rules.
        for key in [
            "Gracze:",
            "Kable:",
            "Kable specjalne:",
            "Limit błędów:",
            "Nowość:",
        ] {
            assert!(card.front.contains(key), "{}: front has `{key}`", m.id);
        }
        assert!(card.back.len() > card.front.len(), "{}", m.id);
        for part in ["CEL", "PRZYGOTOWANIE", "TURA", "KONIEC GRY"] {
            assert!(card.back.contains(part), "{}: back has `{part}`", m.id);
        }
        // The cards describe the stands, the marks and the helper.
        assert!(card.back.contains("stojak"), "{}", m.id);
        assert!(card.back.contains("ZNAKOWANIE NA START"), "{}", m.id);
        assert!(card.back.contains("Podwójny wykrywacz"), "{}", m.id);
    }
    let mut titles: Vec<&str> = set
        .missions
        .iter()
        .map(|m| m.title.as_deref().unwrap())
        .collect();
    titles.sort_unstable();
    titles.dedup();
    assert_eq!(titles.len(), ids.len(), "every mission has its own title");
}

fn mission(id: &str, extra: &str) -> String {
    format!(
        r#"{{"id": "{id}", "players": {{"min": 2, "max": 4}}, "wires": {{"number": 1}}{extra}}}"#
    )
}

fn one(extra: &str) -> String {
    format!("[{}]", mission("m", extra))
}

fn two(a: &str, b: &str) -> String {
    format!("[{}, {}]", mission("a", a), mission("b", b))
}

#[test]
fn mission_numbers_titles_and_cards_are_checked() {
    let bad = [
        (one(r#", "number": 0"#), "number 0"),
        (two(r#", "number": 2"#, r#", "number": 2"#), "used twice"),
        (two(r#", "number": 3"#, r#", "number": 2"#), "sort the list"),
        (one(r#", "title": " ""#), "empty title"),
        (
            one(r#", "card": {"front": "", "back": "x"}"#),
            "non-empty card",
        ),
        (
            one(r#", "card": {"front": "x", "back": " "}"#),
            "non-empty card",
        ),
        (one(r#", "card": {"front": "x"}"#), "back"),
        (
            one(r#", "card": {"front": "x", "back": "y", "extra": 1}"#),
            "extra",
        ),
    ];
    for (json, needle) in bad {
        let e = MissionSet::from_json(&json).unwrap_err();
        assert!(e.to_string().contains(needle), "{json}: {e}");
    }
    // Missions written ad hoc may leave all of it out; numbers may skip.
    MissionSet::from_json(&one("")).unwrap();
    let set = MissionSet::from_json(&two(r#", "number": 1"#, r#", "number": 5"#)).unwrap();
    assert_eq!(set.missions[1].number, Some(5));
}

#[test]
fn built_in_helpers_load_and_the_loader_checks_them() {
    let set = HelperSet::builtin();
    assert!(
        set.helpers.len() >= 5,
        "one card per seat of the biggest table"
    );
    for h in &set.helpers {
        assert!(!h.name.is_empty() && !h.description.is_empty());
        assert_eq!(h.effect, HelperEffect::DoubleDetector {});
    }
    assert!(set.get(&set.helpers[0].id).is_some());
    let card = |id: &str, name: &str, effect: &str| {
        format!(
            r#"{{"id": "{id}", "name": "{name}", "description": "d", "effect": {{"type": "{effect}"}}}}"#
        )
    };
    let bad = [
        (
            format!(r#"{{"helpers": [{}]}}"#, card("a", "n", "teleport")),
            "teleport",
        ),
        (format!("[{}]", card("", "n", "double_detector")), "empty id"),
        (
            format!(
                "[{}, {}]",
                card("a", "n", "double_detector"),
                card("a", "m", "double_detector")
            ),
            "duplicate",
        ),
        (format!("[{}]", card("a", " ", "double_detector")), "name"),
        (
            r#"[{"id": "a", "name": "n", "effect": {"type": "double_detector"}}]"#.to_string(),
            "description",
        ),
        (
            r#"[{"id": "a", "name": "n", "description": "d", "effect": {"type": "double_detector"}, "uses": 2}]"#
                .to_string(),
            "uses",
        ),
        ("nonsense".to_string(), "helpers"),
    ];
    for (json, needle) in bad {
        let e = HelperSet::from_json(&json).unwrap_err();
        assert!(e.to_string().contains(needle), "{json}: {e}");
    }
    // A bare array works and round-trips.
    let one = HelperSet::from_json(&format!("[{}]", card("a", "n", "double_detector"))).unwrap();
    let json = serde_json::to_string(&one).unwrap();
    assert_eq!(HelperSet::from_json(&json).unwrap(), one);
}
