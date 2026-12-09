//! Reads Wire Co-op missions from the published Card Forge game data.

use engine::Game;
use serde::Deserialize;
use serde_json::json;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use wire_coop::{Config, MissionSet, WireCoop};

#[derive(Deserialize)]
struct Bundle {
    format: String,
    id: Option<String>,
    sets: Vec<String>,
    game: BundleGame,
    elements: Vec<Element>,
}

#[derive(Deserialize)]
struct BundleGame {
    #[serde(default)]
    expansions: HashMap<String, Expansion>,
}

#[derive(Deserialize)]
struct Expansion {
    #[serde(default)]
    variants: Vec<Variant>,
}

#[derive(Deserialize)]
struct Variant {
    element: String,
    base: String,
    card: String,
}

#[derive(Deserialize)]
struct Element {
    id: String,
    set: String,
    cards: Vec<Card>,
}

#[derive(Deserialize)]
struct Card {
    id: String,
    set: Option<String>,
    values: serde_json::Value,
}

#[derive(Deserialize)]
struct MissionValues {
    number: u32,
    title: Option<String>,
    story: String,
    components: String,
    setup: String,
    two_players: Option<String>,
    rules: String,
    min_players: usize,
    max_players: usize,
    wire_copies: u32,
    failure_limit: u32,
}

fn parse(text: &str) -> Result<(MissionSet, Option<String>), String> {
    let bundle: Bundle = serde_json::from_str(text).map_err(|e| e.to_string())?;
    if bundle.format != "card-forge-game/1" {
        return Err(format!("unsupported bundle format {:?}", bundle.format));
    }
    let element = bundle.elements
        .into_iter()
        .find(|element| element.id == "missions")
        .ok_or_else(|| "missing missions element".to_owned())?;
    let card_sets: HashMap<_, _> = element
        .cards
        .iter()
        .map(|card| (card.id.as_str(), card.set.as_deref().unwrap_or(&element.set)))
        .collect();
    let mut replacements = HashMap::new();
    let mut alternatives = HashSet::new();
    let included: HashSet<_> = bundle.sets.iter().map(String::as_str).collect();
    if included.contains("base") {
        for set in &bundle.sets {
            let Some(expansion) = set
                .strip_prefix("expansion:")
                .and_then(|id| bundle.game.expansions.get(id))
            else {
                continue;
            };
            for variant in &expansion.variants {
                if variant.element == element.id
                    && card_sets.get(variant.base.as_str()) == Some(&"base")
                    && card_sets.get(variant.card.as_str()) == Some(&set.as_str())
                {
                    replacements.insert(variant.base.as_str(), variant.card.as_str());
                    alternatives.insert(variant.card.as_str());
                }
            }
        }
    }
    let active: HashSet<_> = replacements.values().copied().collect();
    let mut cards = Vec::new();
    for card in element.cards {
        let set = card.set.as_deref().unwrap_or(&element.set);
        if set == "draft"
            || !included.contains(set)
            || replacements.contains_key(card.id.as_str())
            || (alternatives.contains(card.id.as_str()) && !active.contains(card.id.as_str()))
        {
            continue;
        }
        let v: MissionValues = serde_json::from_value(card.values)
            .map_err(|e| format!("mission {:?}: {e}", card.id))?;
        if !(2..=5).contains(&v.min_players)
            || !(2..=5).contains(&v.max_players)
            || !(1..=4).contains(&v.wire_copies)
        {
            return Err(format!(
                "mission {:?}: expected 2–5 players and 1–4 copies per wire",
                card.id
            ));
        }
        let mut front = format!(
            "{}\n\n**Potrzebne elementy:** {}\n\n**Przygotowanie:** {}",
            v.story, v.components, v.setup
        );
        if let Some(two) = v.two_players.filter(|s| !s.trim().is_empty()) {
            front.push_str(&format!("\n\n**Dla 2 osób:** {two}"));
        }
        cards.push((v.number, json!({
            "id": card.id,
            "number": v.number,
            "title": v.title.filter(|s| !s.trim().is_empty()).unwrap_or_else(|| format!("Misja {}", v.number)),
            "card": {"front": front, "back": v.rules},
            "players": {"min": v.min_players, "max": v.max_players},
            "wires": {"number": v.wire_copies},
            "failure_limit": v.failure_limit,
        })));
    }
    cards.sort_by_key(|(number, _)| *number);
    let rows: Vec<_> = cards.into_iter().map(|(_, row)| row).collect();
    let missions = MissionSet::from_json(&json!(rows).to_string()).map_err(|e| e.to_string())?;
    for mission in &missions.missions {
        for players in mission.players.min..=mission.players.max {
            WireCoop::new_game(&Config::new(mission.clone()), players, 0)
                .map_err(|e| format!("mission {:?}, {players} players: {e}", mission.id))?;
        }
    }
    let deck = bundle.id.filter(|id| {
        !id.is_empty() && id.len() <= 40
            && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
    }).map(|id| format!("{id}-missions"));
    Ok((missions, deck))
}

pub(crate) struct WireCatalog {
    pub missions: MissionSet,
    pub published_deck: Option<String>,
    pub built_in_count: usize,
}

impl WireCatalog {
    pub fn builtin() -> Self {
        let missions = MissionSet::builtin();
        Self { built_in_count: missions.missions.len(), missions, published_deck: None }
    }
}

/// Reads a consistent snapshot for a catalog request or a new room. Existing rooms own their mission.
pub(crate) fn load(path: Option<&Path>) -> WireCatalog {
    let mut catalog = WireCatalog::builtin();
    let Some(path) = path else {
        return catalog;
    };
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return catalog,
        Err(err) => {
            eprintln!("wire mission bundle {}: {err}", path.display());
            return catalog;
        }
    };
    match parse(&text) {
        Ok((custom, deck))
            if custom.missions.iter().all(|mission| catalog.missions.get(&mission.id).is_none()) =>
        {
            catalog.missions.missions.extend(custom.missions);
            catalog.published_deck = deck;
        }
        Ok(_) => eprintln!("wire mission bundle {} contains a built-in mission id", path.display()),
        Err(err) => eprintln!("wire mission bundle {}: {err}", path.display()),
    }
    catalog
}
