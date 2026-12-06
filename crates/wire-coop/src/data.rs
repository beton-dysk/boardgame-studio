//! Data formats: the wire registry (`data/wires.json`) and missions
//! (`data/missions.json`).
//!
//! Both files use string keys, registries and sparse maps, like the data of
//! `civ-draft`. The engine never looks at names: [`resolve_wires`] turns a
//! registry plus a mission into a compact table of [`WireType`]s sorted by
//! position, and from then on a wire is its index in that table (`WireId`).
//! Because the table is sorted, comparing ids compares sort positions.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::fmt;

/// Built-in wire registry.
pub const WIRES_JSON: &str = include_str!("../data/wires.json");
/// Built-in example missions.
pub const MISSIONS_JSON: &str = include_str!("../data/missions.json");
/// Mission used by `Config::default()`.
pub const DEFAULT_MISSION: &str = "example-basic";
/// Most wire types in one mission (domains are `u128` bit sets).
pub const MAX_TYPES: usize = 128;

/// Error while loading or resolving data.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DataError(pub String);

impl fmt::Display for DataError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for DataError {}

fn err<T>(msg: impl Into<String>) -> Result<T, DataError> {
    Err(DataError(msg.into()))
}

/// One entry of the wire registry: a kind of wire with one or more types.
///
/// `values` makes numbered wires (`number:3`), `sort_pos` makes special wires
/// without a number at a fractional sort position (`hazard:3.5`). Both give
/// every type its place in the sorted rows.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KindDef {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub values: Vec<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sort_pos: Vec<f64>,
    /// Copies of each type that exist (the most a mission may use).
    pub copies: u32,
    /// Revealing a wire of this kind loses the game; such wires cannot be named.
    #[serde(default)]
    pub ends_game_on_cut: bool,
    /// Whether a player can name this kind (default: unless it ends the game).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nameable: Option<bool>,
}

/// Registry of wire kinds: `{"kinds": {"number": {...}, ...}}`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Registry {
    pub kinds: BTreeMap<String, KindDef>,
}

/// One wire type in play: the unit of the sparse count maps and of the rows.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WireType {
    /// `kind:position`, e.g. `number:3` or `hazard:3.5`.
    pub key: String,
    pub kind: String,
    /// The number of a numbered wire.
    pub value: Option<u32>,
    pub pos: f64,
    /// Copies in play in this mission.
    pub copies: u32,
    pub ends_game_on_cut: bool,
    pub nameable: bool,
}

impl WireType {
    /// Whether the mission can only be won by cutting this wire.
    pub fn must_cut(&self) -> bool {
        !self.ends_game_on_cut
    }
}

fn pos_key(kind: &str, pos: f64) -> String {
    format!("{kind}:{pos}")
}

impl Registry {
    /// The built-in registry (`data/wires.json`).
    pub fn builtin() -> Registry {
        Registry::from_json(WIRES_JSON).expect("built-in wires.json is valid")
    }

    /// Parses and validates a registry file.
    pub fn from_json(json: &str) -> Result<Registry, DataError> {
        let registry: Registry =
            serde_json::from_str(json).map_err(|e| DataError(format!("wires: {e}")))?;
        registry.validate()?;
        Ok(registry)
    }

    fn validate(&self) -> Result<(), DataError> {
        let mut seen: Vec<(f64, String)> = Vec::new();
        for (kind, def) in &self.kinds {
            if kind.is_empty() || kind.contains(':') {
                return err(format!(
                    "wires: kind name `{kind}` must be non-empty and have no `:`"
                ));
            }
            if def.values.is_empty() && def.sort_pos.is_empty() {
                return err(format!("wires: kind `{kind}` needs `values` or `sort_pos`"));
            }
            if def.copies == 0 {
                return err(format!("wires: kind `{kind}` needs at least 1 copy"));
            }
            for pos in def.positions() {
                if !pos.is_finite() {
                    return err(format!("wires: kind `{kind}` has a non-finite position"));
                }
                if let Some((_, other)) = seen.iter().find(|(p, _)| *p == pos) {
                    return err(format!(
                        "wires: position {pos} is used twice (`{other}` and `{kind}`); every wire type needs its own sort position"
                    ));
                }
                seen.push((pos, kind.clone()));
            }
        }
        Ok(())
    }

    /// All wire types of the registry, sorted by position.
    fn all_types(&self) -> Vec<WireType> {
        let mut types = Vec::new();
        for (kind, def) in &self.kinds {
            let numbered = def.values.iter().map(|&v| (Some(v), v as f64));
            let special = def.sort_pos.iter().map(|&p| (None, p));
            for (value, pos) in numbered.chain(special) {
                types.push(WireType {
                    key: pos_key(kind, pos),
                    kind: kind.clone(),
                    value,
                    pos,
                    copies: def.copies,
                    ends_game_on_cut: def.ends_game_on_cut,
                    nameable: def.nameable.unwrap_or(!def.ends_game_on_cut),
                });
            }
        }
        types.sort_by(|a, b| a.pos.total_cmp(&b.pos));
        types
    }
}

impl KindDef {
    fn positions(&self) -> impl Iterator<Item = f64> + '_ {
        self.values
            .iter()
            .map(|&v| v as f64)
            .chain(self.sort_pos.iter().copied())
    }
}

/// Number of players a mission supports.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlayerRange {
    pub min: usize,
    pub max: usize,
}

/// Rule switches of a mission.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Toggles {
    /// Players may solo-cut all remaining copies of a value they hold.
    #[serde(default = "yes")]
    pub solo_cut: bool,
    /// The value named in a failed guess is public (the speaker said it aloud).
    #[serde(default = "yes")]
    pub public_claims: bool,
}

fn yes() -> bool {
    true
}

impl Default for Toggles {
    fn default() -> Self {
        Toggles {
            solo_cut: true,
            public_claims: true,
        }
    }
}

/// One mission: which wires are in play and the rule settings.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mission {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub players: PlayerRange,
    /// Sparse map of copies in play. A kind name (`"number": 4`) sets every
    /// type of that kind; a type key (`"hazard:3.5": 1`) sets one type and
    /// overrides the kind entry. Absent means 0.
    pub wires: BTreeMap<String, u32>,
    /// Failures that lose the game; absent means the number of players.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure_limit: Option<u32>,
    #[serde(default)]
    pub toggles: Toggles,
    /// Free-form object for later setup effects (ignored by the engine).
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    pub setup: Map<String, Value>,
    /// Free-form object for later rule effects (ignored by the engine).
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    pub rules: Map<String, Value>,
}

impl Mission {
    /// Failure limit for `players` seats.
    pub fn failure_limit_for(&self, players: usize) -> u32 {
        self.failure_limit.unwrap_or(players as u32)
    }
}

/// A list of missions: `{"missions": [...]}` (a bare array is accepted too).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MissionSet {
    pub missions: Vec<Mission>,
}

impl MissionSet {
    /// The built-in example missions (`data/missions.json`).
    pub fn builtin() -> MissionSet {
        MissionSet::from_json(MISSIONS_JSON).expect("built-in missions.json is valid")
    }

    /// Parses and validates a missions file.
    pub fn from_json(json: &str) -> Result<MissionSet, DataError> {
        let value: Value =
            serde_json::from_str(json).map_err(|e| DataError(format!("missions: {e}")))?;
        let value = if value.is_array() {
            serde_json::json!({ "missions": value })
        } else {
            value
        };
        let set: MissionSet =
            serde_json::from_value(value).map_err(|e| DataError(format!("missions: {e}")))?;
        set.validate()?;
        Ok(set)
    }

    fn validate(&self) -> Result<(), DataError> {
        for (i, m) in self.missions.iter().enumerate() {
            if m.id.is_empty() {
                return err(format!("missions: mission #{i} has an empty id"));
            }
            if self.missions[..i].iter().any(|o| o.id == m.id) {
                return err(format!("missions: duplicate mission id `{}`", m.id));
            }
            if m.players.min < 2 || m.players.min > m.players.max {
                return err(format!(
                    "missions: `{}` needs 2 <= players.min <= players.max",
                    m.id
                ));
            }
            if m.failure_limit == Some(0) {
                return err(format!("missions: `{}` has failure_limit 0", m.id));
            }
        }
        Ok(())
    }

    /// Mission by id.
    pub fn get(&self, id: &str) -> Option<&Mission> {
        self.missions.iter().find(|m| m.id == id)
    }
}

/// Resolves the sparse wire counts of `mission` against `registry` into the
/// table of wire types in play, sorted by position (the index is the `WireId`).
pub fn resolve_wires(registry: &Registry, mission: &Mission) -> Result<Vec<WireType>, DataError> {
    let all = registry.all_types();
    let mut counts = vec![0u32; all.len()];
    // Kind entries first, then type entries override them.
    for (key, &count) in &mission.wires {
        if key.contains(':') {
            continue;
        }
        let Some(def) = registry.kinds.get(key) else {
            return err(format!(
                "mission `{}`: unknown wire kind `{key}`",
                mission.id
            ));
        };
        for (i, t) in all.iter().enumerate() {
            if &t.kind == key {
                counts[i] = count;
            }
        }
        if count > def.copies {
            return err(format!(
                "mission `{}`: `{key}` asks for {count} copies, only {} exist",
                mission.id, def.copies
            ));
        }
    }
    for (key, &count) in &mission.wires {
        let Some((kind, pos)) = key.split_once(':') else {
            continue;
        };
        let pos: f64 = pos
            .parse()
            .map_err(|_| DataError(format!("mission `{}`: bad wire key `{key}`", mission.id)))?;
        let Some(i) = all.iter().position(|t| t.kind == kind && t.pos == pos) else {
            return err(format!("mission `{}`: unknown wire `{key}`", mission.id));
        };
        if count > all[i].copies {
            return err(format!(
                "mission `{}`: `{key}` asks for {count} copies, only {} exist",
                mission.id, all[i].copies
            ));
        }
        counts[i] = count;
    }
    let mut table = Vec::new();
    for (mut t, count) in all.into_iter().zip(counts) {
        if count > 0 {
            t.copies = count;
            table.push(t);
        }
    }
    if table.len() > MAX_TYPES {
        return err(format!(
            "mission `{}` uses {} wire types, at most {MAX_TYPES} are supported",
            mission.id,
            table.len()
        ));
    }
    if !table.iter().any(|t| t.must_cut()) {
        return err(format!("mission `{}` has no wire to cut", mission.id));
    }
    Ok(table)
}
