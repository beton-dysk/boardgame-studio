//! Building cards from a card-forge game bundle (format `card-forge-game/1`).
//!
//! The same conversion as `tools/cardforge_bundle.py from-bundle`: the cards
//! of the element `buildings` are grouped by (`key`, `age`) in bundle order,
//! which gives the numeric ids; the copies give `min_players` and `chain_to`
//! maps from bundle card ids back to numeric ids. Everything the rules do not
//! need (names, art, texts, dictionaries) is ignored.

use serde_json::{json, Map, Value};
use std::collections::HashMap;

use crate::data::{symbol_key, NUM_SYMBOLS};

const FORMAT: &str = "card-forge-game/1";
const ELEMENT: &str = "buildings";
const COUNTER_KINDS: [&str; 2] = ["wonder_stages", "defeat_tokens"];

/// The parameters an effect of type `kind` must have.
fn required_params(kind: &str) -> Option<&'static [&'static str]> {
    Some(match kind {
        "produce" => &["options"],
        "points" => &["points"],
        "coins" => &["coins"],
        "shields" => &["shields"],
        "science" => &["symbol"],
        "trade_discount" => &["resources", "sides"],
        "coins_per" => &["counter", "scope", "coins"],
        "points_per" => &["counter", "scope", "points"],
        "science_choice"
        | "free_build_once_per_age"
        | "build_from_discard"
        | "play_seventh_card"
        | "copy_neighbour_guild" => &[],
        _ => return None,
    })
}

fn is_empty(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::Array(a) => a.is_empty(),
        Value::Object(o) => o.is_empty(),
        _ => false,
    }
}

/// An optional list value (absent means empty).
fn list<'a>(value: Option<&'a Value>, what: &str) -> Result<&'a [Value], String> {
    match value {
        None | Some(Value::Null) => Ok(&[]),
        Some(Value::Array(a)) => Ok(a),
        Some(_) => Err(format!("{what} must be a list")),
    }
}

fn text<'a>(values: &'a Value, field: &str) -> Result<&'a str, String> {
    values[field]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("missing {field}"))
}

/// A choice of a number (`"age": "2"`).
fn number(values: &Value, field: &str) -> Result<u8, String> {
    let value = &values[field];
    value
        .as_str()
        .and_then(|s| s.parse().ok())
        .or_else(|| value.as_u64().and_then(|n| u8::try_from(n).ok()))
        .ok_or_else(|| format!("missing or invalid {field}"))
}

/// A bundle effect value as written in `cards.json`.
fn rules_effect(effect: &Value) -> Result<Value, String> {
    let kind = effect["type"].as_str().ok_or("effect without a type")?;
    let params = required_params(kind)
        .ok_or_else(|| format!("`{kind}` is not a civ-draft effect type"))?;
    let mut out = Map::new();
    out.insert("type".into(), kind.into());
    for &param in params {
        let value = &effect[param];
        if is_empty(value) {
            return Err(format!("effect {kind}: missing {param}"));
        }
        out.insert(param.into(), value.clone());
    }
    match kind {
        "produce" => match &effect["untradeable"] {
            Value::Null | Value::Bool(false) => {}
            Value::Bool(true) => {
                out.insert("tradeable".into(), false.into());
            }
            _ => return Err("effect produce: untradeable must be true or false".into()),
        },
        "coins_per" | "points_per" => {
            let counter = list(Some(&effect["counter"]), "counter")?;
            let single = match counter {
                [one] => one.as_str().filter(|c| COUNTER_KINDS.contains(c)),
                _ => None,
            };
            // Mixed lists fail later: the other counters are no categories.
            let counter = match single {
                Some(kind) => json!({ "kind": kind }),
                None => json!({ "kind": "cards", "categories": counter }),
            };
            out.insert("counter".into(), counter);
        }
        "science_choice" => {
            let all: Vec<Value> = (0..NUM_SYMBOLS as u8)
                .map(|s| symbol_key(s).into())
                .collect();
            if let Some(symbols) = effect.get("symbols") {
                if symbols.as_array() != Some(&all) {
                    return Err(format!("science_choice gives all symbols, not {symbols}"));
                }
            }
        }
        _ => {}
    }
    Ok(out.into())
}

/// The rules of one copy: everything copies of a card must agree on.
#[derive(PartialEq)]
struct Rules {
    category: Value,
    cost: Map<String, Value>,
    /// Bundle card ids.
    chain_to: Vec<String>,
    effects: Vec<Value>,
}

fn rules(values: &Value) -> Result<Rules, String> {
    let cost = match &values["cost"] {
        Value::Null => Map::new(),
        Value::Object(o) => o
            .iter()
            .filter(|(_, n)| n.as_u64() != Some(0))
            .map(|(k, n)| (k.clone(), n.clone()))
            .collect(),
        _ => return Err("cost must be amounts".into()),
    };
    let chain_to = list(values.get("chain_to"), "chain_to")?
        .iter()
        .map(|c| c.as_str().map(str::to_string))
        .collect::<Option<_>>()
        .ok_or("chain_to must list card ids")?;
    let effects = list(values.get("effects"), "effects")?
        .iter()
        .map(rules_effect)
        .collect::<Result<_, _>>()?;
    Ok(Rules {
        category: text(values, "category")?.into(),
        cost,
        chain_to,
        effects,
    })
}

struct Group {
    key: String,
    age: u8,
    min_players: Vec<u8>,
    rules: Rules,
}

/// Converts a bundle into the card list in the `cards.json` shape. The result
/// is not validated against the rules yet (see
/// [`crate::data::CardSet::from_bundle`]).
pub(crate) fn cards_json(bundle: &str) -> Result<Value, String> {
    let bundle: Value = serde_json::from_str(bundle).map_err(|e| format!("not JSON: {e}"))?;
    if bundle["format"] != FORMAT {
        return Err(format!("format must be `{FORMAT}`"));
    }
    let cards = bundle["elements"]
        .as_array()
        .and_then(|all| all.iter().find(|e| e["id"] == ELEMENT))
        .and_then(|e| e["cards"].as_array())
        .ok_or_else(|| format!("no element `{ELEMENT}` with cards"))?;

    let mut groups: Vec<Group> = Vec::new();
    let mut owner: HashMap<&str, usize> = HashMap::new();
    for card in cards {
        let id = card["id"].as_str().ok_or("card without an id")?;
        let at = |e: String| format!("card {id}: {e}");
        let values = &card["values"];
        let key = text(values, "key").map_err(at)?;
        let age = number(values, "age").map_err(at)?;
        let players = number(values, "players").map_err(at)?;
        let rules = rules(values).map_err(at)?;
        let group = match groups.iter().position(|g| g.key == key && g.age == age) {
            Some(i) => {
                if groups[i].rules != rules {
                    return Err(format!("copies of {key} (age {age}) differ (card {id})"));
                }
                if groups[i].min_players.contains(&players) {
                    return Err(format!(
                        "{key} (age {age}) has two copies for {players}+ players"
                    ));
                }
                groups[i].min_players.push(players);
                i
            }
            None => {
                groups.push(Group {
                    key: key.to_string(),
                    age,
                    min_players: vec![players],
                    rules,
                });
                groups.len() - 1
            }
        };
        if owner.insert(id, group).is_some() {
            return Err(format!("card id {id} is used twice"));
        }
    }

    let mut out = Vec::with_capacity(groups.len());
    for (id, mut g) in groups.into_iter().enumerate() {
        let mut chain: Vec<usize> = Vec::new();
        for target in &g.rules.chain_to {
            let &target = owner.get(target.as_str()).ok_or_else(|| {
                format!(
                    "{} (age {}) chains to unknown card {target}",
                    g.key, g.age
                )
            })?;
            if !chain.contains(&target) {
                chain.push(target);
            }
        }
        g.min_players.sort_unstable();
        out.push(json!({
            "id": id,
            "key": g.key,
            "age": g.age,
            "min_players": g.min_players,
            "category": g.rules.category,
            "cost": g.rules.cost,
            "chain_to": chain,
            "effects": g.rules.effects,
        }));
    }
    Ok(out.into())
}
