//! The JSON Schemas in `data/schema/` describe exactly what the loaders
//! accept. There is no schema library in the workspace, so this file has a
//! small validator for the keywords the schemas use.

use engine::Game;
use serde_json::{json, Value};
use wire_coop::data::{
    CHRISTMAS_MISSIONS_JSON, EQUIPMENT_JSON, HELPERS_JSON, MISSIONS_JSON, WIRES_JSON,
};
use wire_coop::{Config, EquipmentSet, HelperSet, MissionSet, Registry, WireCoop};

const HELPERS_SCHEMA: &str = include_str!("../data/schema/helpers.schema.json");
const WIRES_SCHEMA: &str = include_str!("../data/schema/wires.schema.json");
const MISSIONS_SCHEMA: &str = include_str!("../data/schema/missions.schema.json");
const EQUIPMENT_SCHEMA: &str = include_str!("../data/schema/equipment.schema.json");

fn type_ok(t: &Value, v: &Value) -> bool {
    let one = |name: &str| match name {
        "object" => v.is_object(),
        "array" => v.is_array(),
        "string" => v.is_string(),
        "boolean" => v.is_boolean(),
        "null" => v.is_null(),
        "number" => v.is_number(),
        "integer" => v.is_i64() || v.is_u64() || v.as_f64().is_some_and(|f| f.fract() == 0.0),
        other => panic!("schema type `{other}` is not supported by the test validator"),
    };
    match t {
        Value::String(s) => one(s),
        Value::Array(list) => list.iter().any(|s| one(s.as_str().unwrap())),
        _ => panic!("bad type"),
    }
}

fn resolve<'a>(root: &'a Value, reference: &str) -> &'a Value {
    let path = reference.strip_prefix("#/").expect("local references only");
    path.split('/')
        .fold(root, |node, key| node.get(key).expect("reference target"))
}

/// Errors of `v` against `schema` (empty if it is valid).
fn check(root: &Value, schema: &Value, v: &Value, path: &str) -> Vec<String> {
    if let Some(r) = schema.get("$ref") {
        return check(root, resolve(root, r.as_str().unwrap()), v, path);
    }
    let mut errs = Vec::new();
    if let Some(t) = schema.get("type") {
        if !type_ok(t, v) {
            return vec![format!("{path}: expected {t}, got {v}")];
        }
    }
    if let Some(c) = schema.get("const") {
        if c != v {
            errs.push(format!("{path}: expected {c}, got {v}"));
        }
    }
    if let Some(e) = schema.get("enum") {
        if !e.as_array().unwrap().contains(v) {
            errs.push(format!("{path}: {v} is not one of {e}"));
        }
    }
    if let (Some(min), Some(n)) = (schema.get("minimum").and_then(Value::as_f64), v.as_f64()) {
        if n < min {
            errs.push(format!("{path}: {n} is below {min}"));
        }
    }
    if let (Some(min), Some(s)) = (schema.get("minLength").and_then(Value::as_u64), v.as_str()) {
        if (s.chars().count() as u64) < min {
            errs.push(format!("{path}: string is too short"));
        }
    }
    if let Some(obj) = v.as_object() {
        for key in schema
            .get("required")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            if !obj.contains_key(key.as_str().unwrap()) {
                errs.push(format!("{path}: missing `{key}`"));
            }
        }
        if let Some(min) = schema.get("minProperties").and_then(Value::as_u64) {
            if (obj.len() as u64) < min {
                errs.push(format!("{path}: too few properties"));
            }
        }
        let props = schema.get("properties").and_then(Value::as_object);
        for (key, value) in obj {
            let sub = format!("{path}/{key}");
            match props.and_then(|p| p.get(key)) {
                Some(s) => errs.extend(check(root, s, value, &sub)),
                None => match schema.get("additionalProperties") {
                    Some(Value::Bool(false)) => errs.push(format!("{path}: unknown field `{key}`")),
                    Some(s @ Value::Object(_)) => errs.extend(check(root, s, value, &sub)),
                    _ => {}
                },
            }
        }
    }
    if let Some(items) = v.as_array() {
        if let Some(min) = schema.get("minItems").and_then(Value::as_u64) {
            if (items.len() as u64) < min {
                errs.push(format!("{path}: too few items"));
            }
        }
        if schema.get("uniqueItems") == Some(&Value::Bool(true))
            && items
                .iter()
                .enumerate()
                .any(|(i, a)| items[..i].contains(a))
        {
            errs.push(format!("{path}: items are not unique"));
        }
        if let Some(s) = schema.get("items") {
            for (i, item) in items.iter().enumerate() {
                errs.extend(check(root, s, item, &format!("{path}/{i}")));
            }
        }
    }
    if let Some(list) = schema.get("oneOf").and_then(Value::as_array) {
        let ok = list
            .iter()
            .filter(|s| check(root, s, v, path).is_empty())
            .count();
        if ok != 1 {
            errs.push(format!(
                "{path}: matches {ok} of the `oneOf` alternatives, not 1"
            ));
        }
    }
    if let Some(list) = schema.get("anyOf").and_then(Value::as_array) {
        if !list.iter().any(|s| check(root, s, v, path).is_empty()) {
            errs.push(format!("{path}: matches none of the `anyOf` alternatives"));
        }
    }
    errs
}

fn good_bare(card: &Value) -> String {
    json!([card]).to_string()
}

fn schema(text: &str) -> Value {
    serde_json::from_str(text).expect("the schema is JSON")
}

fn valid(schema: &Value, json: &str) -> bool {
    let v: Value = serde_json::from_str(json).unwrap();
    check(schema, schema, &v, "").is_empty()
}

#[test]
fn the_schemas_are_json_schemas_with_documented_fields() {
    for (text, id) in [
        (WIRES_SCHEMA, "wire-coop/wires.schema.json"),
        (MISSIONS_SCHEMA, "wire-coop/missions.schema.json"),
        (EQUIPMENT_SCHEMA, "wire-coop/equipment.schema.json"),
        (HELPERS_SCHEMA, "wire-coop/helpers.schema.json"),
    ] {
        let s = schema(text);
        assert_eq!(s["$schema"], "https://json-schema.org/draft/2020-12/schema");
        assert_eq!(s["$id"], id);
        assert!(s["title"].is_string() && s["description"].is_string());
        assert!(s["examples"].as_array().is_some_and(|e| !e.is_empty()));
    }
}

#[test]
fn built_in_data_and_the_schema_examples_validate_and_load() {
    let wires = schema(WIRES_SCHEMA);
    let missions = schema(MISSIONS_SCHEMA);
    let equipment = schema(EQUIPMENT_SCHEMA);
    let helpers = schema(HELPERS_SCHEMA);
    assert!(valid(&wires, WIRES_JSON));
    assert!(valid(&missions, MISSIONS_JSON));
    assert!(valid(&missions, CHRISTMAS_MISSIONS_JSON));
    assert!(valid(&equipment, EQUIPMENT_JSON));
    assert!(valid(&helpers, HELPERS_JSON));
    for ex in helpers["examples"].as_array().unwrap() {
        assert!(check(&helpers, &helpers, ex, "").is_empty());
        HelperSet::from_json(&ex.to_string()).unwrap();
    }
    // The examples in the schemas are valid for the schema and the loaders.
    for ex in wires["examples"].as_array().unwrap() {
        assert!(check(&wires, &wires, ex, "").is_empty());
        Registry::from_json(&ex.to_string()).unwrap();
    }
    for ex in missions["examples"].as_array().unwrap() {
        assert!(check(&missions, &missions, ex, "").is_empty());
        let set = MissionSet::from_json(&ex.to_string()).unwrap();
        // ... and the mission can be played.
        let config = Config::new(set.missions[0].clone());
        WireCoop::new_game(&config, 4, 1).unwrap();
    }
    for ex in equipment["examples"].as_array().unwrap() {
        assert!(check(&equipment, &equipment, ex, "").is_empty());
        EquipmentSet::from_json(&ex.to_string()).unwrap();
    }
}

/// Documents that the schema and the loader agree on what is wrong.
#[test]
fn the_schemas_reject_what_the_loaders_reject() {
    let wires = schema(WIRES_SCHEMA);
    let missions = schema(MISSIONS_SCHEMA);
    let equipment = schema(EQUIPMENT_SCHEMA);
    let mission = |extra: Value| {
        let mut m = json!({"id": "a", "players": {"min": 2, "max": 4}, "wires": {"number": 1}});
        m.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        json!({ "missions": [m] }).to_string()
    };
    let card = |card: Value| json!({ "equipment": [card] }).to_string();

    let bad_wires = [
        r#"{"kinds": {"a": {"copies": 1}}}"#,
        r#"{"kinds": {"a": {"values": [], "copies": 1}}}"#,
        r#"{"kinds": {"a": {"values": [1], "copies": 0}}}"#,
        r#"{"kinds": {"a": {"values": [1], "copies": 1, "extra": true}}}"#,
        r#"{"kind": {}}"#,
    ];
    for json in bad_wires {
        assert!(!valid(&wires, json), "schema accepts {json}");
        assert!(Registry::from_json(json).is_err(), "loader accepts {json}");
    }

    let bad_missions = [
        mission(json!({"typo": 1})),
        mission(json!({"failure_limit": 0})),
        mission(json!({"players": {"min": 1, "max": 4}})),
        mission(json!({"toggles": {"solo_cuts": true}})),
        mission(json!({"setup": {"face_up": 1}})),
        mission(json!({"setup": {"face_up_start": -1}})),
        mission(json!({"rules": {"turn_limit": 0}})),
        mission(json!({"rules": {"turn_limit": "soon"}})),
        mission(json!({"rules": {"hidden_token": true}})),
        mission(json!({"rules": {"sequence": [[]]}})),
        mission(json!({"rules": {"sequence": [[true]]}})),
        mission(json!({"rules": {"communication": "yes"}})),
        mission(json!({"rules": {"setup_marks": "yes"}})),
        mission(json!({"rules": {"helpers": 1}})),
        mission(json!({"number": 0})),
        mission(json!({"number": "one"})),
        mission(json!({"title": ""})),
        mission(json!({"card": {"front": "x"}})),
        mission(json!({"card": {"front": "", "back": "x"}})),
        mission(json!({"card": {"front": "x", "back": "y", "extra": 1}})),
        json!({"missions": [{"id": "a", "players": {"min": 2, "max": 4}}]}).to_string(),
    ];
    for json in &bad_missions {
        assert!(!valid(&missions, json), "schema accepts {json}");
        assert!(
            MissionSet::from_json(json).is_err(),
            "loader accepts {json}"
        );
    }
    let good_missions = [
        mission(json!({})),
        mission(json!({"rules": {"sequence": [[1, "number:2"], [3]], "turn_limit": 5}})),
        mission(json!({"rules": {"no_solo_cut": true, "hidden_tokens": true}})),
        mission(json!({"setup": {"face_up_start": 2}, "failure_limit": 3})),
        mission(json!({"rules": {"setup_marks": false, "helpers": false}})),
        mission(json!({
            "number": 3,
            "title": "Tytuł",
            "card": {"front": "Gracze: 2–4.", "back": "Pełne zasady."}
        })),
    ];
    for json in &good_missions {
        assert!(valid(&missions, json), "schema rejects {json}");
        MissionSet::from_json(json).unwrap();
    }

    let bad_cards = [
        card(json!({"id": "a", "uses": 1, "effect": {"type": "teleport"}})),
        card(json!({"id": "a", "uses": 0, "effect": {"type": "peek"}})),
        card(json!({"id": "a", "uses": 1, "effect": {"type": "peek", "range": 2}})),
        card(json!({"id": "a", "uses": 1, "effect": {"type": "reveal_parity", "modulus": 1}})),
        card(json!({"id": "a", "uses": 1, "effect": {"type": "compare", "or_equal": 1}})),
        card(json!({"id": "a", "uses": 1})),
        card(json!({"id": "a", "uses": 1, "effect": {"type": "peek"}, "cost": 1})),
        card(json!({"uses": 1, "effect": {"type": "peek"}})),
    ];
    for json in &bad_cards {
        assert!(!valid(&equipment, json), "schema accepts {json}");
        assert!(
            EquipmentSet::from_json(json).is_err(),
            "loader accepts {json}"
        );
    }
    for effect in [
        json!({"type": "reveal_parity"}),
        json!({"type": "reveal_parity", "modulus": 5}),
        json!({"type": "compare"}),
        json!({"type": "compare", "or_equal": true}),
        json!({"type": "double_guess"}),
        json!({"type": "absorb_failure"}),
        json!({"type": "swap_wires"}),
        json!({"type": "peek"}),
    ] {
        let json = card(json!({"id": "a", "description": "d", "uses": 2, "effect": effect}));
        assert!(valid(&equipment, &json), "schema rejects {json}");
        EquipmentSet::from_json(&json).unwrap();
    }

    // Helpers: the same agreement between the schema and the loader.
    let helpers = schema(HELPERS_SCHEMA);
    let helper = |card: Value| json!({ "helpers": [card] }).to_string();
    let good = json!({"id": "a", "name": "n", "description": "d",
        "effect": {"type": "double_detector"}});
    let with = |key: &str, value: Value| {
        let mut c = good.clone();
        c[key] = value;
        helper(c)
    };
    let bad_helpers = [
        with("effect", json!({"type": "teleport"})),
        with("effect", json!({"type": "double_detector", "uses": 2})),
        with("id", json!("")),
        with("name", json!("")),
        with("description", json!("")),
        with("cost", json!(1)),
        helper(json!({"id": "a", "name": "n", "effect": {"type": "double_detector"}})),
        r#"{"helper": []}"#.to_string(),
    ];
    for json in &bad_helpers {
        assert!(!valid(&helpers, json), "schema accepts {json}");
        assert!(HelperSet::from_json(json).is_err(), "loader accepts {json}");
    }
    for json in [helper(good.clone()), good_bare(&good)] {
        assert!(valid(&helpers, &json), "schema rejects {json}");
        HelperSet::from_json(&json).unwrap();
    }
}
