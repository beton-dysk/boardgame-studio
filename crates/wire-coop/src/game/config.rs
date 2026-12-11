//! Mission rules, goals, game setup choice and errors.

use super::*;

/// Mission rules after resolution: wire keys became wire ids.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rules {
    /// A wrong guess leaves the wire face down.
    pub hidden_tokens: bool,
    /// Ordered groups of wire ids; a type can only be named once every wire
    /// of the groups before it is cut.
    pub sequence: Vec<Vec<WireId>>,
    /// Actions after which an unwon game is lost.
    pub turn_limit: Option<u32>,
    /// Players may announce one wire each.
    pub communication: bool,
    /// Every player marks one own wire before the first turn.
    pub setup_marks: bool,
    /// Every player holds a helper card.
    pub helpers: bool,
    /// What a setup mark may show.
    pub mark_value: MarkValue,
    /// The goal of the game, if the mission has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goal: Option<Goal>,
    /// A 2d6 roll picks the value of every turn.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub value_die: bool,
    /// Guesses may be doubled.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub bet: bool,
    /// A round without a cut costs a life.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fuse: bool,
    /// The holder of the bomb token may not guess.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub bomb_in_hand: bool,
    /// The abilities that closed values and misses draw.
    #[serde(default, skip_serializing_if = "EventsDef::is_empty")]
    pub events: EventsDef,
}

impl Rules {
    /// Whether any turn rule or event list is on.
    pub fn has_modules(&self) -> bool {
        self.value_die || self.bet || self.fuse || self.bomb_in_hand || !self.events.is_empty()
    }

    /// Whether the game draws random numbers after the deal.
    pub fn uses_chance(&self) -> bool {
        self.value_die || !self.events.is_empty()
    }
}

/// The goal of a game after setup: [`GoalDef`] with the random choices made.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Goal {
    /// Cut `target` game-ending wires by declaring them.
    RedHunt { target: u32, forgiving: bool },
    /// Cut `length` consecutive values in ascending order.
    Streak { length: u32, forgiving: bool },
    /// Empty the stands of `seat`.
    Vip { seat: PlayerId },
    /// Empty the stands of `seat`, its last wire not before all other stands.
    Core { seat: PlayerId },
    /// Wires of these values are mined; cut all other wires.
    Minefields { values: Vec<u32> },
    /// Cut at least two wires of `values` different values.
    Collector { values: u32 },
}

/// The running streak of the `streak` goal.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StreakState {
    /// The value the streak ends on; the next one is `value + 1`.
    pub value: u32,
    /// Values in the streak so far.
    pub length: u32,
}

/// Game setup choice: the wire registry, the mission to play, the equipment
/// cards of the team and the pool of helper cards.
#[derive(Clone, Debug)]
pub struct Config {
    pub registry: Registry,
    pub mission: Mission,
    pub equipment: Vec<Equipment>,
    /// Helper cards; player `p` gets one of them (a shuffled order). Unused
    /// when the mission switches helpers off.
    pub helpers: Vec<Helper>,
}

impl Config {
    /// Config for `mission` with the built-in registry and helpers and no
    /// equipment.
    pub fn new(mission: Mission) -> Config {
        Config {
            registry: Registry::builtin(),
            mission,
            equipment: Vec::new(),
            helpers: HelperSet::builtin().helpers,
        }
    }

    /// The same config with these equipment cards.
    pub fn with_equipment(mut self, equipment: Vec<Equipment>) -> Config {
        self.equipment = equipment;
        self
    }

    /// Looks up a built-in mission by id.
    pub fn builtin_mission(id: &str) -> Option<Config> {
        MissionSet::available().get(id).cloned().map(Config::new)
    }
}

impl Default for Config {
    fn default() -> Self {
        Config::builtin_mission(DEFAULT_MISSION).expect("default mission exists")
    }
}

/// Setup or illegal-action error.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WireError {
    Data(DataError),
    BadPlayerCount {
        players: usize,
        min: usize,
        max: usize,
    },
    TooFewWires {
        wires: usize,
        stands: usize,
    },
    BadDeal(String),
    GameOver,
    NotYourTurn,
    Illegal(String),
}

impl fmt::Display for WireError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WireError::Data(e) => write!(f, "{e}"),
            WireError::BadPlayerCount { players, min, max } => {
                write!(f, "{players} players, the mission needs {min}-{max}")
            }
            WireError::TooFewWires { wires, stands } => {
                write!(f, "{wires} wires cannot be dealt to {stands} stands")
            }
            WireError::BadDeal(m) => write!(f, "bad deal: {m}"),
            WireError::GameOver => write!(f, "the game is over"),
            WireError::NotYourTurn => write!(f, "that player does not act now"),
            WireError::Illegal(m) => write!(f, "illegal action: {m}"),
        }
    }
}

impl std::error::Error for WireError {}

impl From<DataError> for WireError {
    fn from(e: DataError) -> Self {
        WireError::Data(e)
    }
}
