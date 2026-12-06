//! Helpers shared by the integration tests.
#![allow(dead_code)]

use wire_coop::{Config, MissionSet, Registry};

/// Builds a config from a registry (or the built-in one) and one mission.
pub fn config_with(registry: Option<&str>, mission_json: &str) -> Config {
    let registry = match registry {
        Some(json) => Registry::from_json(json).expect("registry"),
        None => Registry::builtin(),
    };
    let missions =
        MissionSet::from_json(&format!("{{\"missions\": [{mission_json}]}}")).expect("mission");
    Config {
        registry,
        mission: missions.missions[0].clone(),
        equipment: Vec::new(),
    }
}

/// `config` with the equipment cards given as JSON (`{"equipment": [...]}`).
pub fn with_cards(mut config: Config, cards: &str) -> Config {
    config.equipment = wire_coop::EquipmentSet::from_json(cards)
        .expect("equipment")
        .equipment;
    config
}

/// A mission with the given sparse wire map and extra fields (may be empty).
pub fn mission(wires: &str, extra: &str) -> Config {
    let extra = if extra.is_empty() {
        String::new()
    } else {
        format!(", {extra}")
    };
    config_with(
        None,
        &format!(
            "{{\"id\": \"t\", \"players\": {{\"min\": 2, \"max\": 5}}, \"wires\": {wires}{extra}}}"
        ),
    )
}
