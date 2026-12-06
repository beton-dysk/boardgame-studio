//! Helpers shared by the integration tests.
#![allow(dead_code)]

use engine::Game;
use wire_coop::{
    Action, Config, HelperSet, MissionSet, Registry, SlotRef, SlotState, WireCoop, WireError,
    WireId,
};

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
        helpers: HelperSet::builtin().helpers,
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

/// The same config without the setup marks (the game starts with the first
/// turn) and without helpers when `helpers` is false.
pub fn plain(mut config: Config, helpers: bool) -> Config {
    config.mission.rules.setup_marks = false;
    config.mission.rules.helpers = helpers;
    config
}

/// A mission without setup marks and without helpers.
pub fn bare(wires: &str, extra: &str) -> Config {
    plain(mission(wires, extra), false)
}

/// The id of the wire type with this key.
pub fn wire(g: &WireCoop, key: &str) -> WireId {
    g.wires
        .iter()
        .position(|t| t.key == key)
        .unwrap_or_else(|| panic!("no wire {key}"))
}

/// Shorthand for a place on the stands.
pub fn at(stand: usize, slot: usize) -> SlotRef {
    SlotRef { stand, slot }
}

/// Applies `action` for `player`.
pub fn act(g: &mut WireCoop, player: usize, action: Action) -> Result<(), WireError> {
    g.apply(&[(player, action)])
}

/// The place of an own uncut wire of `player` with this key: a face-down one
/// if there is one, else a marked one.
pub fn own(g: &WireCoop, player: usize, key: &str) -> SlotRef {
    let w = wire(g, key);
    let mut found: Option<SlotRef> = None;
    for stand in g.stands_of(player) {
        for (slot, s) in g.stands[stand].iter().enumerate() {
            if s.wire != w || s.state == SlotState::Cut {
                continue;
            }
            let better = found.is_none_or(|f| {
                g.stands[f.stand][f.slot].state != SlotState::Hidden && s.state == SlotState::Hidden
            });
            if better {
                found = Some(SlotRef { stand, slot });
            }
        }
    }
    found.unwrap_or_else(|| panic!("seat {player} holds no uncut {key}"))
}

/// Applies a guess of `player` at `target` naming the own wire with this key.
pub fn guess_at(
    g: &mut WireCoop,
    player: usize,
    target: SlotRef,
    key: &str,
) -> Result<(), WireError> {
    let action = guess(g, player, target, key);
    act(g, player, action)
}

/// A guess of `player` at `target` naming the own wire with this key.
pub fn guess(g: &WireCoop, player: usize, target: SlotRef, key: &str) -> Action {
    Action::Guess {
        target,
        own: own(g, player, key),
    }
}
