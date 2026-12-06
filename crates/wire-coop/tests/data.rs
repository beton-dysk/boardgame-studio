//! The data formats: built-in files, loaders and their errors.

mod common;

use common::{config_with, mission};
use engine::Game;
use wire_coop::data::{resolve_wires, DEFAULT_MISSION, MAX_TYPES};
use wire_coop::{Config, Mission, MissionSet, Registry, WireCoop};

#[test]
fn built_in_files_load_and_resolve() {
    let registry = Registry::builtin();
    assert!(registry.kinds.contains_key("number"));
    let missions = MissionSet::builtin();
    assert!(missions.get(DEFAULT_MISSION).is_some());
    for m in &missions.missions {
        assert!(
            m.description
                .as_deref()
                .unwrap_or("")
                .starts_with("Example"),
            "{}: built-in missions are marked as examples",
            m.id
        );
        let table = resolve_wires(&registry, m).unwrap_or_else(|e| panic!("{}: {e}", m.id));
        assert!(
            table.windows(2).all(|w| w[0].pos < w[1].pos),
            "sorted by position"
        );
    }
    assert_eq!(Config::default().mission.id, DEFAULT_MISSION);
}

#[test]
fn default_mission_is_forty_eight_numbered_wires() {
    let config = Config::default();
    let table = resolve_wires(&config.registry, &config.mission).unwrap();
    assert_eq!(table.len(), 12);
    assert!(table
        .iter()
        .all(|t| t.copies == 4 && t.nameable && t.must_cut()));
    assert_eq!(table[0].key, "number:1");
    assert_eq!(table[0].value, Some(1));
    assert_eq!(table[11].key, "number:12");
}

#[test]
fn special_wires_sit_between_the_numbers() {
    let config = Config::builtin_mission("example-hazard").unwrap();
    let g = WireCoop::new_game(&config, 4, 1).unwrap();
    let keys: Vec<&str> = g.wires.iter().map(|t| t.key.as_str()).collect();
    let pos = |k: &str| keys.iter().position(|x| *x == k).unwrap();
    assert!(pos("number:3") < pos("hazard:3.5") && pos("hazard:3.5") < pos("number:4"));
    let hazard = &g.wires[pos("hazard:3.5")];
    assert!(hazard.ends_game_on_cut && !hazard.nameable && hazard.value.is_none());
    assert_eq!(hazard.copies, 1);

    let config = Config::builtin_mission("example-neutral").unwrap();
    let g = WireCoop::new_game(&config, 4, 1).unwrap();
    let neutral = g.wires.iter().find(|t| t.kind == "neutral").unwrap();
    assert!(neutral.must_cut() && neutral.nameable && neutral.value.is_none());
    assert_eq!(neutral.copies, 2);
}

#[test]
fn type_entries_override_kind_entries() {
    let config = mission(r#"{"number": 2, "number:5": 4, "number:6": 0}"#, "");
    let table = resolve_wires(&config.registry, &config.mission).unwrap();
    let copies = |k: &str| table.iter().find(|t| t.key == k).map(|t| t.copies);
    assert_eq!(copies("number:1"), Some(2));
    assert_eq!(copies("number:5"), Some(4));
    assert_eq!(copies("number:6"), None, "zero removes a type");
    assert_eq!(table.len(), 11);
}

#[test]
fn missions_accept_a_bare_array_and_optional_objects() {
    let set = MissionSet::from_json(
        r#"[{"id": "a", "players": {"min": 3, "max": 4}, "wires": {"number": 1},
             "setup": {"face_up_start": 2},
             "rules": {"hidden_tokens": true, "turn_limit": 30, "communication": true,
                       "sequence": [[1, 2], ["number:3"]]},
             "failure_limit": 5}]"#,
    )
    .unwrap();
    let m = &set.missions[0];
    assert_eq!(m.failure_limit_for(4), 5);
    assert_eq!(m.setup.face_up_start, 2);
    assert!(m.rules.hidden_tokens && m.rules.communication && !m.rules.no_solo_cut);
    assert_eq!(m.rules.turn_limit, Some(30));
    assert_eq!(m.rules.sequence.len(), 2);
    assert!(m.toggles.solo_cut && m.toggles.public_claims);
    // Without the objects every option is off.
    let bare = mission(r#"{"number": 1}"#, "");
    assert_eq!(bare.mission.setup.face_up_start, 0);
    assert_eq!(bare.mission.rules, wire_coop::RulesDef::default());
    let plain = mission(r#"{"number": 1}"#, "");
    assert_eq!(plain.mission.failure_limit_for(4), 4);
    // Mission data round trips.
    let json = serde_json::to_string(&set).unwrap();
    assert_eq!(MissionSet::from_json(&json).unwrap(), set);
}

#[test]
fn loader_errors_are_clear() {
    let bad_missions = [
        (
            r#"{"missions": [{"id": "a", "players": {"min": 1, "max": 4}, "wires": {}}]}"#,
            "players",
        ),
        (
            r#"{"missions": [{"id": "a", "players": {"min": 5, "max": 4}, "wires": {}}]}"#,
            "players",
        ),
        (
            r#"{"missions": [{"id": "a", "players": {"min": 2, "max": 4}, "wires": {}, "failure_limit": 0}]}"#,
            "failure_limit",
        ),
        (
            r#"{"missions": [{"id": "a", "players": {"min": 2, "max": 4}, "wires": {}},
                             {"id": "a", "players": {"min": 2, "max": 4}, "wires": {}}]}"#,
            "duplicate",
        ),
        (
            r#"{"missions": [{"id": "a", "players": {"min": 2, "max": 4}, "wires": {}, "typo": 1}]}"#,
            "typo",
        ),
        ("not json", "missions"),
    ];
    for (json, needle) in bad_missions {
        let e = MissionSet::from_json(json).unwrap_err();
        assert!(e.to_string().contains(needle), "{json}: {e}");
    }

    let bad_registries = [
        (r#"{"kinds": {"a": {"copies": 1}}}"#, "values"),
        (r#"{"kinds": {"a": {"values": [1], "copies": 0}}}"#, "copy"),
        (r#"{"kinds": {"a:b": {"values": [1], "copies": 1}}}"#, "`:`"),
        (
            r#"{"kinds": {"a": {"values": [1, 2], "copies": 1}, "b": {"sort_pos": [2.0], "copies": 1}}}"#,
            "position 2",
        ),
        (
            r#"{"kinds": {"a": {"values": [1], "copies": 1, "extra": true}}}"#,
            "extra",
        ),
    ];
    for (json, needle) in bad_registries {
        let e = Registry::from_json(json).unwrap_err();
        assert!(e.to_string().contains(needle), "{json}: {e}");
    }

    let resolve_errors = [
        (r#"{"gadget": 1}"#, "unknown wire kind"),
        (r#"{"number:99": 1}"#, "unknown wire"),
        (r#"{"number:x": 1}"#, "bad wire key"),
        (r#"{"number": 5}"#, "only 4 exist"),
        (r#"{"hazard:3.5": 1}"#, "no wire to cut"),
        (r#"{"hazard:3.5": 2, "number:1": 1}"#, "only 1 exist"),
    ];
    for (wires, needle) in resolve_errors {
        let c = mission(wires, "");
        let e = resolve_wires(&c.registry, &c.mission).unwrap_err();
        assert!(e.to_string().contains(needle), "{wires}: {e}");
    }
}

#[test]
fn too_many_wire_types_are_rejected() {
    let values: Vec<String> = (1..=130).map(|v| v.to_string()).collect();
    let registry = format!(
        r#"{{"kinds": {{"n": {{"values": [{}], "copies": 1}}}}}}"#,
        values.join(",")
    );
    let c = config_with(
        Some(&registry),
        r#"{"id": "t", "players": {"min": 2, "max": 2}, "wires": {"n": 1}}"#,
    );
    let e = resolve_wires(&c.registry, &c.mission).unwrap_err();
    assert!(e.to_string().contains(&MAX_TYPES.to_string()), "{e}");
}

#[test]
fn custom_registries_and_missions_play() {
    let registry = r#"{"kinds": {
        "red": {"values": [1, 2, 3], "copies": 3},
        "trap": {"sort_pos": [2.5], "copies": 1, "ends_game_on_cut": true}
    }}"#;
    let c = config_with(
        Some(registry),
        r#"{"id": "mine", "players": {"min": 2, "max": 3}, "wires": {"red": 3, "trap:2.5": 1}}"#,
    );
    let mission: &Mission = &c.mission;
    assert_eq!(mission.id, "mine");
    let g = WireCoop::new_game(&c, 3, 7).unwrap();
    let keys: Vec<&str> = g.wires.iter().map(|t| t.key.as_str()).collect();
    assert_eq!(keys, ["red:1", "red:2", "trap:2.5", "red:3"]);
}
