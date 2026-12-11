//! Game setup: stands, goal, VIP and the start of the game.

use super::*;

pub(super) struct Setup {
    pub(super) players: usize,
    pub(super) owners: Vec<PlayerId>,
    pub(super) wires: Arc<Vec<WireType>>,
    pub(super) failure_limit: u32,
    pub(super) toggles: Toggles,
    pub(super) rules: Rules,
    pub(super) equipment: Arc<Vec<Equipment>>,
    pub(super) helpers: Arc<Vec<Helper>>,
}

impl WireCoop {
    pub(super) fn setup(config: &Config, num_players: usize) -> Result<Setup, WireError> {
        let range = config.mission.players;
        if num_players < range.min || num_players > range.max {
            return Err(WireError::BadPlayerCount {
                players: num_players,
                min: range.min,
                max: range.max,
            });
        }
        let mut table = resolve_wires(&config.registry, &config.mission)?;
        let def = &config.mission.rules;
        if let Some(goal) = &def.goal {
            prepare_goal(config, goal, num_players, &mut table)?;
        }
        if def.value_die {
            let bad = |m: &str| {
                Err(WireError::Data(DataError(format!(
                    "mission `{}`: `value_die` {m}",
                    config.mission.id
                ))))
            };
            if def.fuse {
                return bad("cannot be combined with `fuse`");
            }
            if matches!(def.goal, Some(GoalDef::RedHunt { .. })) {
                return bad("cannot be combined with the goal `red_hunt`");
            }
            if table.iter().any(|t| t.value.is_some_and(|v| v >= 64)) {
                return bad("needs values below 64");
            }
        }
        let helpers = if def.helpers {
            config.helpers.clone()
        } else {
            Vec::new()
        };
        let rules = Rules {
            hidden_tokens: def.hidden_tokens,
            sequence: resolve_sequence(&table, &config.mission)?,
            turn_limit: def.turn_limit,
            communication: def.communication,
            setup_marks: def.setup_marks,
            helpers: !helpers.is_empty(),
            mark_value: def.mark_value,
            goal: None,
            value_die: def.value_die,
            bet: def.bet,
            fuse: def.fuse,
            bomb_in_hand: def.bomb_in_hand,
            events: def.events.clone(),
        };
        let mut toggles = config.mission.toggles;
        toggles.solo_cut &= !def.no_solo_cut;
        Ok(Setup {
            players: num_players,
            owners: stand_owners(num_players),
            wires: Arc::new(table),
            failure_limit: config.mission.failure_limit_for(num_players),
            toggles,
            rules,
            equipment: Arc::new(config.equipment.clone()),
            helpers: Arc::new(helpers),
        })
    }

    /// Builds the state from dealt stands (`stands[s]` lists the wires of
    /// stand `s`); `helper_of` gives the helper card of each seat. The game
    /// is not started yet: call [`WireCoop::begin`].
    pub(super) fn from_stands(
        config: &Config,
        setup: Setup,
        stands: Vec<Vec<WireId>>,
        start: PlayerId,
        helper_of: Vec<usize>,
    ) -> Self {
        let players = setup.players;
        let stands = stands
            .into_iter()
            .map(|mut stand| {
                stand.sort_unstable();
                stand
                    .into_iter()
                    .map(|wire| Slot {
                        wire,
                        state: SlotState::Hidden,
                        mark: None,
                        not_values: 0,
                    })
                    .collect()
            })
            .collect();
        let tokens_left = setup
            .wires
            .iter()
            .map(|t| {
                if t.value.is_some() {
                    TOKENS_PER_VALUE
                } else {
                    0
                }
            })
            .collect();
        let helper_of = if setup.rules.helpers {
            helper_of
        } else {
            Vec::new()
        };
        let modules = ModuleState::new(&setup.rules);
        let chance = setup.rules.uses_chance().then(|| Rng::seed_from_u64(0));
        WireCoop {
            modules,
            chance,
            mission: config.mission.id.clone(),
            wires: setup.wires,
            failure_limit: setup.failure_limit,
            toggles: setup.toggles,
            rules: setup.rules,
            uses_left: setup.equipment.iter().map(|c| c.uses).collect(),
            equipment: setup.equipment,
            helpers: setup.helpers,
            helper_used: vec![false; helper_of.len()],
            helper_of,
            players,
            owners: setup.owners,
            announced: vec![false; players],
            peeks: Vec::new(),
            stands,
            tokens_left,
            marking: false,
            start,
            failures: 0,
            active: start,
            turn: 0,
            outcome: None,
            log: Vec::new(),
            streak: None,
        }
    }

    /// Makes the random choices of the mission's goal (without `rng`, as in a
    /// chosen deal, the first candidates are taken).
    pub(super) fn init_goal(&mut self, def: Option<&GoalDef>, mut rng: Option<&mut Rng>) {
        let Some(def) = def else { return };
        let goal = match def {
            GoalDef::RedHunt { forgiving } => Goal::RedHunt {
                target: self.players as u32 + 1,
                forgiving: *forgiving,
            },
            GoalDef::Streak { length, forgiving } => Goal::Streak {
                length: *length,
                forgiving: *forgiving,
            },
            GoalDef::Vip { seat } => Goal::Vip {
                seat: seat.unwrap_or_else(|| self.pick_vip(false, rng.as_deref_mut())),
            },
            GoalDef::Core { seat } => Goal::Core {
                seat: seat.unwrap_or_else(|| self.pick_vip(true, rng.as_deref_mut())),
            },
            GoalDef::Minefields { count, values } => {
                let mut mined = values.clone();
                if mined.is_empty() {
                    mined = numbered_values(&self.wires);
                    if let Some(rng) = rng {
                        rng.shuffle(&mut mined);
                    }
                    mined.truncate(*count as usize);
                }
                mined.sort_unstable();
                mined.dedup();
                Goal::Minefields { values: mined }
            }
            GoalDef::Collector { values } => Goal::Collector { values: *values },
        };
        self.rules.goal = Some(goal);
    }

    /// A seat for `vip` and `core`: one with a wire to cut and, for `core`,
    /// with two equal wires (if any seat has them).
    pub(super) fn pick_vip(&self, pair: bool, rng: Option<&mut Rng>) -> PlayerId {
        let mut seats: Vec<PlayerId> = (0..self.players).collect();
        if let Some(rng) = rng {
            rng.shuffle(&mut seats);
        }
        let has_wire = |p: PlayerId| {
            (0..self.wires.len()).any(|w| self.wires[w].must_cut() && self.held(p, w) > 0)
        };
        let has_pair = |p: PlayerId| (0..self.wires.len()).any(|w| self.held(p, w) >= 2);
        seats
            .iter()
            .copied()
            .find(|&p| has_wire(p) && (!pair || has_pair(p)))
            .or_else(|| seats.iter().copied().find(|&p| has_wire(p)))
            .unwrap_or(0)
    }

    /// Starts the game: the setup marks first (when the mission has them and
    /// somebody can mark), else the first turn.
    pub(super) fn begin(&mut self) {
        if self.rules.setup_marks {
            if let Some(p) = self.next_marker(0) {
                self.marking = true;
                self.active = p;
                return;
            }
        }
        self.marking = false;
        self.first_turn();
    }

    /// Starts a game with a chosen deal instead of a random one: `deal[s]`
    /// lists the wire keys (`number:3`, `hazard:3.5`) of stand `s` (there must
    /// be [`stand_count`] stands); seat 0 acts first, and seat `p` holds
    /// helper card `p` of the config. Nothing starts face up; a die and events
    /// draw from `chance` seeded with 0. Used for tests and puzzles.
    pub fn new_with_deal(
        config: &Config,
        players: usize,
        deal: &[Vec<&str>],
    ) -> Result<Self, WireError> {
        let setup = Self::setup(config, players)?;
        if deal.len() != setup.owners.len() {
            return Err(WireError::BadDeal(format!(
                "{players} players have {} stands, the deal has {}",
                setup.owners.len(),
                deal.len()
            )));
        }
        let mut left: Vec<u32> = setup.wires.iter().map(|t| t.copies).collect();
        let mut stands = Vec::new();
        for keys in deal {
            let mut stand = Vec::new();
            for key in keys {
                let Some(id) = setup.wires.iter().position(|t| t.key == *key) else {
                    return Err(WireError::BadDeal(format!("unknown wire `{key}`")));
                };
                if left[id] == 0 {
                    return Err(WireError::BadDeal(format!("too many `{key}`")));
                }
                left[id] -= 1;
                stand.push(id);
            }
            stands.push(stand);
        }
        if let Some(id) = left.iter().position(|&n| n > 0) {
            return Err(WireError::BadDeal(format!(
                "`{}` is missing from the deal",
                setup.wires[id].key
            )));
        }
        let cards = setup.helpers.len().max(1);
        let helper_of = (0..players).map(|p| p % cards).collect();
        let mut game = Self::from_stands(config, setup, stands, 0, helper_of);
        game.init_goal(config.mission.rules.goal.as_ref(), None);
        game.begin();
        Ok(game)
    }
}

/// The values of the numbered wires in the table, ascending.
pub(super) fn numbered_values(wires: &[WireType]) -> Vec<u32> {
    wires.iter().filter_map(|t| t.value).collect()
}

/// Whether wires of type `wire` are mined under `rules`.
pub(crate) fn is_mined(rules: &Rules, wires: &[WireType], wire: WireId) -> bool {
    match (&rules.goal, wires[wire].value) {
        (Some(Goal::Minefields { values }), Some(v)) => values.contains(&v),
        _ => false,
    }
}

/// Checks that `goal` can be played with the mission and adds the wires it
/// needs to the table.
pub(super) fn prepare_goal(
    config: &Config,
    goal: &GoalDef,
    players: usize,
    table: &mut Vec<WireType>,
) -> Result<(), WireError> {
    let id = &config.mission.id;
    let bad = |m: &str| {
        Err(WireError::Data(DataError(format!(
            "mission `{id}`: goal `{}` {m}",
            goal.id()
        ))))
    };
    let values = numbered_values(table);
    match goal {
        GoalDef::RedHunt { .. } => {
            add_hazards(&config.registry, id, table, players as u32 + 1)?;
        }
        GoalDef::Streak { length, .. } => {
            let possible = values
                .iter()
                .any(|&v| (v..v.saturating_add(*length)).all(|x| values.contains(&x)));
            if !possible {
                return bad("needs that many consecutive values");
            }
        }
        GoalDef::Vip { seat } | GoalDef::Core { seat } => {
            if seat.is_some_and(|s| s >= players) {
                return bad("names a seat that does not exist");
            }
            // A wire that is never cut would keep the other stands occupied.
            if matches!(goal, GoalDef::Core { .. }) && table.iter().any(|t| t.ends_game_on_cut) {
                return bad("cannot be played with game-ending wires");
            }
        }
        GoalDef::Minefields {
            count,
            values: mined,
        } => {
            let n = if mined.is_empty() {
                *count as usize
            } else {
                mined.len()
            };
            if n >= values.len() || mined.iter().any(|v| !values.contains(v)) {
                return bad("needs mined values in play and some value left to cut");
            }
        }
        GoalDef::Collector { values: need } => {
            let pairs = table
                .iter()
                .filter(|t| t.value.is_some() && t.copies >= 2)
                .count();
            if pairs < *need as usize {
                return bad("needs that many values with two copies");
            }
        }
    }
    Ok(())
}

pub(super) fn stands_of(owners: &[PlayerId], player: PlayerId) -> Vec<StandId> {
    (0..owners.len()).filter(|&s| owners[s] == player).collect()
}
