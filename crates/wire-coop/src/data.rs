//! Data formats: the wire registry (`data/wires.json`), missions
//! (`data/missions.json`), equipment (`data/equipment.json`) and helper cards
//! (`data/helpers.json`).
//!
//! All files use string keys, registries and sparse maps, like the data of
//! `civ-draft`. The engine never looks at names: [`resolve_wires`] turns a
//! registry plus a mission into a compact table of [`WireType`]s sorted by
//! position, and from then on a wire is its index in that table (`WireId`).
//! Because the table is sorted, comparing ids compares sort positions.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fmt;

/// Built-in wire registry.
pub const WIRES_JSON: &str = include_str!("../data/wires.json");
/// Built-in example missions.
pub const MISSIONS_JSON: &str = include_str!("../data/missions.json");
/// Built-in Christmas campaign missions (101+), tuned with `wire-sim`.
pub const CHRISTMAS_MISSIONS_JSON: &str = include_str!("../data/christmas-missions.json");
/// Built-in example equipment cards.
pub const EQUIPMENT_JSON: &str = include_str!("../data/equipment.json");
/// Built-in helper cards (one per player).
pub const HELPERS_JSON: &str = include_str!("../data/helpers.json");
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
    /// Position of the mission in the campaign (1..n, unique). Missions
    /// written ad hoc (tests, experiments) may leave it out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub number: Option<u32>,
    /// Polish title of the mission (user-facing).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Mission card with Polish texts (user-facing).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card: Option<MissionCard>,
    /// English note for developers.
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
    /// Setup options (`face_up_start`).
    #[serde(default)]
    pub setup: SetupDef,
    /// Rule options (`hidden_tokens`, `sequence`, `turn_limit`, `no_solo_cut`,
    /// `communication`, `setup_marks`, `helpers`, `mark_value`, `goal`,
    /// `value_die`, `bet`, `fuse`, `bomb_in_hand`, `events`).
    #[serde(default)]
    pub rules: RulesDef,
}

/// The two sides of a mission card, in Polish: `front` is the short setup
/// (players, wires, special wires, failure limit, what is new), `back` the
/// full rules of the mission in plain language.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MissionCard {
    pub front: String,
    pub back: String,
}

/// Setup options of a mission (`setup` object).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetupDef {
    /// Wires per stand that start face up (with a public info token).
    #[serde(default)]
    pub face_up_start: u32,
}

/// One entry of a `sequence` group: a number (`3` means `number:3`) or a wire
/// type key (`"neutral:6.25"`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum SeqEntry {
    Number(u32),
    Key(String),
}

impl SeqEntry {
    fn key(&self) -> String {
        match self {
            SeqEntry::Number(n) => format!("number:{n}"),
            SeqEntry::Key(k) => k.clone(),
        }
    }
}

/// What a setup mark may show (mission rule `mark_value`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MarkValue {
    /// The token shows the value of its wire (default).
    #[default]
    Exact,
    /// A setup mark may show the value of its wire or the value one below or
    /// above it (only values that are in play, and only while the pool of the
    /// shown value has a token). Tokens of every other kind (failed guesses,
    /// announcements, face-up wires) always show the true value.
    Adjacent,
}

/// Rule options of a mission (`rules` object); all are optional.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RulesDef {
    /// A wrong guess leaves the pointed-at wire face down (no info token).
    #[serde(default)]
    pub hidden_tokens: bool,
    /// Ordered groups of wire types: a type may only be named once every wire
    /// of the groups before its group is cut. Types in no group are free.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sequence: Vec<Vec<SeqEntry>>,
    /// The team loses when this many actions are done without a win.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn_limit: Option<u32>,
    /// Same as `toggles.solo_cut = false`.
    #[serde(default)]
    pub no_solo_cut: bool,
    /// Every player may publicly announce one of their wires once per game.
    #[serde(default)]
    pub communication: bool,
    /// Before the first turn every player marks one own wire with a public
    /// info token (default on).
    #[serde(default = "yes")]
    pub setup_marks: bool,
    /// Every player gets a helper card with a one-use ability (default on).
    #[serde(default = "yes")]
    pub helpers: bool,
    /// What a setup mark may show: `exact` (default) or `adjacent`.
    #[serde(default, skip_serializing_if = "is_exact")]
    pub mark_value: MarkValue,
    /// Optional goal that replaces the default win condition (default: none).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goal: Option<GoalDef>,
    /// Turns are driven by a 2d6 roll that picks the value to cut.
    #[serde(default, skip_serializing_if = "is_false")]
    pub value_die: bool,
    /// A guess may be doubled: a hit gives a life back, a miss costs two.
    #[serde(default, skip_serializing_if = "is_false")]
    pub bet: bool,
    /// A round without any cut costs a life.
    #[serde(default, skip_serializing_if = "is_false")]
    pub fuse: bool,
    /// One seat holds a bomb token and may not guess; it moves on every cut.
    #[serde(default, skip_serializing_if = "is_false")]
    pub bomb_in_hand: bool,
    /// Random abilities drawn when a value is closed or a guess misses.
    #[serde(default, skip_serializing_if = "EventsDef::is_empty")]
    pub events: EventsDef,
}

fn is_false(b: &bool) -> bool {
    !*b
}

/// An ability that an event may draw (`rules.events`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ability {
    /// The actor secretly sees a random face-down wire of another seat.
    Peek,
    /// The actor gets one guess that costs nothing and does not end the turn.
    FreeGuess,
    /// A life comes back (never above the mission limit).
    ExtraLife,
    /// The actor may put an info token on one own wire.
    FreeToken,
    /// A life is lost.
    LoseLife,
    /// Two adjacent face-down, unmarked wires of a stand change places.
    SwapAdjacent,
    /// Two players swap one stand each.
    SwapStands,
}

impl Ability {
    pub const ALL: [Ability; 7] = [
        Ability::Peek,
        Ability::FreeGuess,
        Ability::ExtraLife,
        Ability::FreeToken,
        Ability::LoseLife,
        Ability::SwapAdjacent,
        Ability::SwapStands,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Ability::Peek => "peek",
            Ability::FreeGuess => "free_guess",
            Ability::ExtraLife => "extra_life",
            Ability::FreeToken => "free_token",
            Ability::LoseLife => "lose_life",
            Ability::SwapAdjacent => "swap_adjacent",
            Ability::SwapStands => "swap_stands",
        }
    }

    pub fn from_id(id: &str) -> Option<Ability> {
        Ability::ALL.into_iter().find(|a| a.id() == id)
    }
}

/// The ability lists of `rules.events`. An empty list switches its trigger
/// off; an ability listed twice is drawn twice as often.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EventsDef {
    /// Drawn for every value whose last wire is cut.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub on_value_closed: Vec<Ability>,
    /// Drawn after every missed guess.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub on_miss: Vec<Ability>,
}

impl EventsDef {
    pub fn is_empty(&self) -> bool {
        self.on_value_closed.is_empty() && self.on_miss.is_empty()
    }
}

/// Goal of a mission (`rules.goal`, tagged by `type`). It replaces the default
/// win condition (every wire that must be cut is cut); see the README.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum GoalDef {
    /// Win by cutting `players + 1` game-ending wires with the extra
    /// declaration action. A mission with fewer of them gets more from the
    /// registry.
    RedHunt {
        /// A wrong declaration costs 2 failures instead of losing the game.
        #[serde(default)]
        forgiving: bool,
    },
    /// Win by cutting `length` consecutive values in ascending order.
    Streak {
        #[serde(default = "six")]
        length: u32,
        /// A miss steps back one and other cuts do not break the streak.
        #[serde(default)]
        forgiving: bool,
    },
    /// Win when the stands of one seat are empty.
    Vip {
        /// The seat; absent means a random one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        seat: Option<usize>,
    },
    /// Like `vip`, but the last wire of the seat cannot be cut while another
    /// seat holds a wire.
    Core {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        seat: Option<usize>,
    },
    /// Some values are mined; win when every other wire is cut.
    Minefields {
        /// How many random values are mined.
        #[serde(default = "two")]
        count: u32,
        /// The mined values; when given, `count` is ignored.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        values: Vec<u32>,
    },
    /// Win after cutting a pair of `values` different values.
    Collector {
        #[serde(default = "eight")]
        values: u32,
    },
}

fn six() -> u32 {
    6
}

fn eight() -> u32 {
    8
}

impl GoalDef {
    /// Ids of the ready-made goals (lab scenarios and `wire-sim --goal`).
    pub const PRESETS: [&'static str; 8] = [
        "red_hunt",
        "red_hunt_forgiving",
        "streak",
        "streak_forgiving",
        "vip",
        "core",
        "minefields",
        "collector",
    ];

    /// The ready-made goal with this id, with the default numbers.
    pub fn preset(id: &str) -> Option<GoalDef> {
        Some(match id {
            "red_hunt" => GoalDef::RedHunt { forgiving: false },
            "red_hunt_forgiving" => GoalDef::RedHunt { forgiving: true },
            "streak" => GoalDef::Streak {
                length: six(),
                forgiving: false,
            },
            "streak_forgiving" => GoalDef::Streak {
                length: six(),
                forgiving: true,
            },
            "vip" => GoalDef::Vip { seat: None },
            "core" => GoalDef::Core { seat: None },
            "minefields" => GoalDef::Minefields {
                count: two(),
                values: Vec::new(),
            },
            "collector" => GoalDef::Collector { values: eight() },
            _ => return None,
        })
    }

    /// The id of the goal's kind and variant (numbers are not part of it).
    pub fn id(&self) -> &'static str {
        match self {
            GoalDef::RedHunt { forgiving: false } => "red_hunt",
            GoalDef::RedHunt { forgiving: true } => "red_hunt_forgiving",
            GoalDef::Streak {
                forgiving: false, ..
            } => "streak",
            GoalDef::Streak {
                forgiving: true, ..
            } => "streak_forgiving",
            GoalDef::Vip { .. } => "vip",
            GoalDef::Core { .. } => "core",
            GoalDef::Minefields { .. } => "minefields",
            GoalDef::Collector { .. } => "collector",
        }
    }
}

fn is_exact(v: &MarkValue) -> bool {
    *v == MarkValue::Exact
}

impl Default for RulesDef {
    fn default() -> Self {
        RulesDef {
            hidden_tokens: false,
            sequence: Vec::new(),
            turn_limit: None,
            no_solo_cut: false,
            communication: false,
            setup_marks: true,
            helpers: true,
            mark_value: MarkValue::Exact,
            goal: None,
            value_die: false,
            bet: false,
            fuse: false,
            bomb_in_hand: false,
            events: EventsDef::default(),
        }
    }
}

impl RulesDef {
    /// Ids of the switchable turn rules (lab scenarios and `wire-sim
    /// --rules`).
    pub const TURN_RULES: [&'static str; 4] = ["value_die", "bet", "fuse", "bomb_in_hand"];

    /// Switches the turn rule with this id on. False for an unknown id.
    pub fn enable(&mut self, id: &str) -> bool {
        match id {
            "value_die" => self.value_die = true,
            "bet" => self.bet = true,
            "fuse" => self.fuse = true,
            "bomb_in_hand" => self.bomb_in_hand = true,
            _ => return false,
        }
        true
    }

    /// The turn rules and event lists that are on, as short texts (for the
    /// simulator output).
    pub fn modules(&self) -> Vec<String> {
        let on = [self.value_die, self.bet, self.fuse, self.bomb_in_hand];
        let mut out: Vec<String> = Self::TURN_RULES
            .iter()
            .zip(on)
            .filter(|(_, on)| *on)
            .map(|(id, _)| id.to_string())
            .collect();
        for (name, list) in [
            ("on_value_closed", &self.events.on_value_closed),
            ("on_miss", &self.events.on_miss),
        ] {
            if !list.is_empty() {
                let ids: Vec<&str> = list.iter().map(|a| a.id()).collect();
                out.push(format!("{name}={}", ids.join("+")));
            }
        }
        out
    }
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

    /// The Christmas campaign (`data/christmas-missions.json`, numbers 101+).
    pub fn christmas() -> MissionSet {
        MissionSet::from_json(CHRISTMAS_MISSIONS_JSON)
            .expect("built-in christmas-missions.json is valid")
    }

    /// Every mission a room or a lab run can pick: the built-in examples,
    /// then the Christmas campaign.
    pub fn available() -> MissionSet {
        let mut set = MissionSet::builtin();
        set.missions.extend(MissionSet::christmas().missions);
        set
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
            if m.rules.turn_limit == Some(0) {
                return err(format!("missions: `{}` has turn_limit 0", m.id));
            }
            if m.rules.sequence.iter().any(Vec::is_empty) {
                return err(format!(
                    "missions: `{}` has an empty group in `sequence`",
                    m.id
                ));
            }
            let bad_goal = match &m.rules.goal {
                Some(GoalDef::Streak { length, .. }) => *length < 2,
                Some(GoalDef::Minefields { count, values }) => *count == 0 && values.is_empty(),
                Some(GoalDef::Collector { values }) => *values == 0,
                _ => false,
            };
            if bad_goal {
                return err(format!("missions: `{}` has a goal that is too small", m.id));
            }
            if m.title.as_deref().is_some_and(|t| t.trim().is_empty()) {
                return err(format!("missions: `{}` has an empty title", m.id));
            }
            if m.card
                .as_ref()
                .is_some_and(|c| c.front.trim().is_empty() || c.back.trim().is_empty())
            {
                return err(format!(
                    "missions: `{}` needs a non-empty card front and back",
                    m.id
                ));
            }
            if m.number == Some(0) {
                return err(format!(
                    "missions: `{}` has number 0 (numbers start at 1)",
                    m.id
                ));
            }
            if let Some(n) = m.number {
                if let Some(prev) = self.missions[..i].iter().rev().find_map(|o| o.number) {
                    if prev == n {
                        return err(format!("missions: mission number {n} is used twice"));
                    }
                    if prev > n {
                        return err(format!(
                            "missions: `{}` (number {n}) is listed after number {prev}; sort the list by number",
                            m.id
                        ));
                    }
                }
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

/// Adds game-ending wires of the registry (one copy of types the mission does
/// not use, spread over the sort positions) until `table` holds `need` of
/// them. The table stays sorted.
pub fn add_hazards(
    registry: &Registry,
    mission: &str,
    table: &mut Vec<WireType>,
    need: u32,
) -> Result<(), DataError> {
    let have: u32 = table
        .iter()
        .filter(|t| t.ends_game_on_cut)
        .map(|t| t.copies)
        .sum();
    let missing = need.saturating_sub(have) as usize;
    if missing == 0 {
        return Ok(());
    }
    let free: Vec<WireType> = registry
        .all_types()
        .into_iter()
        .filter(|t| t.ends_game_on_cut && !table.iter().any(|o| o.key == t.key))
        .collect();
    if free.len() < missing || table.len() + missing > MAX_TYPES {
        return err(format!(
            "mission `{mission}`: the goal needs {need} game-ending wires, the registry has too few"
        ));
    }
    for i in 0..missing {
        let mut t = free[(2 * i + 1) * free.len() / (2 * missing)].clone();
        t.copies = 1;
        table.push(t);
    }
    table.sort_by(|a, b| a.pos.total_cmp(&b.pos));
    Ok(())
}

/// Resolves the `sequence` of `mission` against the wire `table`: one list of
/// wire ids per group.
pub fn resolve_sequence(
    table: &[WireType],
    mission: &Mission,
) -> Result<Vec<Vec<usize>>, DataError> {
    let mut seen = vec![false; table.len()];
    let mut groups = Vec::new();
    for group in &mission.rules.sequence {
        let mut ids = Vec::new();
        for entry in group {
            let key = entry.key();
            let Some(id) = table.iter().position(|t| t.key == key) else {
                return err(format!(
                    "mission `{}`: `sequence` names `{key}`, which is not in play",
                    mission.id
                ));
            };
            if table[id].ends_game_on_cut {
                return err(format!(
                    "mission `{}`: `sequence` names `{key}`, which is never cut",
                    mission.id
                ));
            }
            if std::mem::replace(&mut seen[id], true) {
                return err(format!(
                    "mission `{}`: `sequence` names `{key}` twice",
                    mission.id
                ));
            }
            ids.push(id);
        }
        groups.push(ids);
    }
    Ok(groups)
}

/// What an equipment card does. Cards are held by the team; each use spends
/// one of the card's `uses`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Effect {
    /// Free action: the table learns the residue of the number of one face
    /// down wire of another player modulo `modulus` (2 = odd or even). A wire
    /// without a number has no residue, which the table learns as well.
    RevealParity {
        #[serde(default = "two")]
        modulus: u32,
    },
    /// Free action: the table learns whether face-down wire A sorts below wire
    /// B (`or_equal`: below or equal).
    Compare {
        #[serde(default)]
        or_equal: bool,
    },
    /// Main action: one guess names two own wires of different types; it is a
    /// hit if the wire is either type, and the own wire of that type is cut.
    DoubleGuess {},
    /// Passive: a wrong guess does not advance the failure counter (a game
    /// ending wire is not absorbed). Each absorbed failure spends one use.
    AbsorbFailure {},
    /// Free action: two players swap one face-down wire each, blindly; both
    /// rows are sorted again.
    SwapWires {},
    /// Free action: the actor secretly sees one face-down wire of another
    /// player.
    Peek {},
}

fn two() -> u32 {
    2
}

/// When a shared equipment card becomes usable. Until the condition holds the
/// card is locked: it is not legal to use (not even a passive card works).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Unlock {
    /// Usable once at least `count` wires of the numbered `value` are cut:
    /// `{"cut": {"value": 1, "count": 2}}`.
    Cut(CutCondition),
}

/// The condition of [`Unlock::Cut`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CutCondition {
    /// The number of the wires that count.
    pub value: u32,
    /// How many of them must be cut.
    pub count: u32,
}

/// One equipment card.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Equipment {
    pub id: String,
    /// Number of the card (unique among the cards that have one).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub number: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Unlock condition; absent means the card is usable from the start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unlock: Option<Unlock>,
    /// How many times the card can be used in a game.
    pub uses: u32,
    pub effect: Effect,
}

/// A list of equipment cards: `{"equipment": [...]}` (a bare array is
/// accepted too).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EquipmentSet {
    pub equipment: Vec<Equipment>,
}

impl EquipmentSet {
    /// The built-in example cards (`data/equipment.json`).
    pub fn builtin() -> EquipmentSet {
        EquipmentSet::from_json(EQUIPMENT_JSON).expect("built-in equipment.json is valid")
    }

    /// Parses and validates an equipment file.
    pub fn from_json(json: &str) -> Result<EquipmentSet, DataError> {
        let value: Value =
            serde_json::from_str(json).map_err(|e| DataError(format!("equipment: {e}")))?;
        let value = if value.is_array() {
            serde_json::json!({ "equipment": value })
        } else {
            value
        };
        let set: EquipmentSet =
            serde_json::from_value(value).map_err(|e| DataError(format!("equipment: {e}")))?;
        set.validate()?;
        Ok(set)
    }

    fn validate(&self) -> Result<(), DataError> {
        for (i, c) in self.equipment.iter().enumerate() {
            if c.id.is_empty() {
                return err(format!("equipment: card #{i} has an empty id"));
            }
            if self.equipment[..i].iter().any(|o| o.id == c.id) {
                return err(format!("equipment: duplicate card id `{}`", c.id));
            }
            if c.uses == 0 {
                return err(format!("equipment: `{}` needs at least 1 use", c.id));
            }
            if c.number == Some(0) {
                return err(format!(
                    "equipment: `{}` has number 0 (numbers start at 1)",
                    c.id
                ));
            }
            if let Some(n) = c.number {
                if self.equipment[..i].iter().any(|o| o.number == Some(n)) {
                    return err(format!("equipment: card number {n} is used twice"));
                }
            }
            if let Some(Unlock::Cut(cond)) = c.unlock {
                if cond.value == 0 || cond.count == 0 {
                    return err(format!(
                        "equipment: `{}` needs unlock.cut value and count >= 1",
                        c.id
                    ));
                }
            }
            if let Effect::RevealParity { modulus } = c.effect {
                if modulus < 2 {
                    return err(format!("equipment: `{}` needs modulus >= 2", c.id));
                }
            }
        }
        Ok(())
    }

    /// Card by id.
    pub fn get(&self, id: &str) -> Option<&Equipment> {
        self.equipment.iter().find(|c| c.id == id)
    }

    /// The cards with these ids, in this order.
    pub fn pick<S: AsRef<str>>(&self, ids: &[S]) -> Result<Vec<Equipment>, DataError> {
        ids.iter()
            .map(|id| {
                self.get(id.as_ref())
                    .cloned()
                    .ok_or_else(|| DataError(format!("unknown equipment `{}`", id.as_ref())))
            })
            .collect()
    }
}

/// What a helper card does. Every player holds one helper card; its ability
/// can be used once per game.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum HelperEffect {
    /// Main action, once: point at two uncut wires on one stand of another
    /// player and name one own wire. It is a hit if either target wire has
    /// that wire's type: the target with the lower index is cut, and the own
    /// wire. A miss costs what a normal failed guess costs, applied to the
    /// first pointed wire.
    DoubleDetector {},
}

/// One helper card (Polish name and text, user-facing).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Helper {
    pub id: String,
    pub name: String,
    pub description: String,
    pub effect: HelperEffect,
}

/// A list of helper cards: `{"helpers": [...]}` (a bare array is accepted
/// too).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HelperSet {
    pub helpers: Vec<Helper>,
}

impl HelperSet {
    /// The built-in helper cards (`data/helpers.json`).
    pub fn builtin() -> HelperSet {
        HelperSet::from_json(HELPERS_JSON).expect("built-in helpers.json is valid")
    }

    /// Parses and validates a helpers file.
    pub fn from_json(json: &str) -> Result<HelperSet, DataError> {
        let value: Value =
            serde_json::from_str(json).map_err(|e| DataError(format!("helpers: {e}")))?;
        let value = if value.is_array() {
            serde_json::json!({ "helpers": value })
        } else {
            value
        };
        let set: HelperSet =
            serde_json::from_value(value).map_err(|e| DataError(format!("helpers: {e}")))?;
        set.validate()?;
        Ok(set)
    }

    fn validate(&self) -> Result<(), DataError> {
        for (i, h) in self.helpers.iter().enumerate() {
            if h.id.is_empty() {
                return err(format!("helpers: card #{i} has an empty id"));
            }
            if self.helpers[..i].iter().any(|o| o.id == h.id) {
                return err(format!("helpers: duplicate card id `{}`", h.id));
            }
            if h.name.trim().is_empty() || h.description.trim().is_empty() {
                return err(format!(
                    "helpers: `{}` needs a name and a description",
                    h.id
                ));
            }
        }
        Ok(())
    }

    /// Card by id.
    pub fn get(&self, id: &str) -> Option<&Helper> {
        self.helpers.iter().find(|h| h.id == id)
    }
}
