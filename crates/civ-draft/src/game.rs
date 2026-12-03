//! Game state, actions, turn flow and per-player views.

use crate::data::{
    age_deck_base, card, guilds, structure, wonder, wonders, CardId, Category, Counter, Effect,
    Scope, StageDef, WonderId,
};
use crate::score;
use crate::trade::payment_options;
use engine::{Game, PlayerId, Rng};
use serde::{Deserialize, Serialize};
use std::fmt;

pub const MIN_PLAYERS: usize = 3;
pub const MAX_PLAYERS: usize = 7;
pub const HAND_SIZE: usize = 7;
pub const STARTING_COINS: i32 = 3;
pub const DISCARD_COINS: i32 = 3;
/// Victory token value for winning a conflict in Age I, II, III.
pub const MILITARY_VICTORY: [i32; 3] = [1, 3, 5];

/// How wonder board sides are assigned at setup.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SidePolicy {
    A,
    B,
    #[default]
    Random,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Config {
    pub sides: SidePolicy,
}

/// How a card build is paid.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Payment {
    /// Free: the player owns a card that chains to this one.
    Chain,
    /// Free: the once-per-age free build power of a wonder.
    FreeBuild,
    /// The card's coin cost, plus `left`/`right` coins paid to the
    /// neighbours for the resources bought from them.
    Trade { left: u8, right: u8 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Action {
    /// Build `card` from the hand.
    Build { card: CardId, payment: Payment },
    /// Use `card` from the hand to build the next wonder stage, paying the
    /// stage's coin cost plus `left`/`right` coins to the neighbours.
    Wonder { card: CardId, left: u8, right: u8 },
    /// Discard `card` from the hand for coins.
    Discard { card: CardId },
    /// Build `card` from the discard pile for free (wonder power).
    BuildFromDiscard { card: CardId },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Phase {
    /// Every player picks a card from the hand at the same time.
    Draft,
    /// Players with the 7th-card power play the last card of the age.
    SeventhCard,
    /// The first player of `pending_discard_builds` builds from the discard.
    DiscardBuild,
    Over,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerState {
    pub wonder: WonderId,
    /// 0 = side A, 1 = side B.
    pub side: u8,
    pub stages_built: u8,
    pub coins: i32,
    pub built: Vec<CardId>,
    pub hand: Vec<CardId>,
    /// Sum of military victory tokens (1/3/5).
    pub military_victories: i32,
    /// Number of defeat tokens (-1 each).
    pub defeats: u8,
    /// Age in which the once-per-age free build was used (0 = never).
    pub free_build_used_age: u8,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CivDraft {
    pub num_players: usize,
    /// 1..=3.
    pub age: u8,
    /// 1..=6 within the age.
    pub turn: u8,
    pub phase: Phase,
    pub players: Vec<PlayerState>,
    /// Discard pile (hidden from players).
    pub discard: Vec<CardId>,
    /// Cards used to build wonder stages (hidden from players).
    pub buried: Vec<CardId>,
    /// Players waiting to build from the discard pile, in order.
    pub pending_discard_builds: Vec<PlayerId>,
    /// Players playing their 7th card in the current [`Phase::SeventhCard`].
    pub seventh_players: Vec<PlayerId>,
    /// The 7th-card step of the current age has been handled.
    pub seventh_done: bool,
    rng: Rng,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CivError {
    PlayerCount(usize),
    /// The joint action does not match [`Game::to_act`].
    WrongActors,
    Illegal {
        player: PlayerId,
    },
}

impl fmt::Display for CivError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CivError::PlayerCount(n) => {
                write!(
                    f,
                    "{n} players: the game needs {MIN_PLAYERS} to {MAX_PLAYERS}"
                )
            }
            CivError::WrongActors => {
                write!(f, "the joint action does not match the acting players")
            }
            CivError::Illegal { player } => write!(f, "illegal action of player {player}"),
        }
    }
}

impl std::error::Error for CivError {}

/// Public part of one player's state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublicPlayer {
    pub wonder: WonderId,
    pub side: u8,
    pub stages_built: u8,
    pub coins: i32,
    pub built: Vec<CardId>,
    pub hand_size: usize,
    pub military_victories: i32,
    pub defeats: u8,
    pub free_build_used_age: u8,
}

/// What one player may know.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct View {
    pub player: PlayerId,
    pub num_players: usize,
    pub age: u8,
    pub turn: u8,
    pub phase: Phase,
    pub to_act: Vec<PlayerId>,
    pub hand: Vec<CardId>,
    pub players: Vec<PublicPlayer>,
    pub discard_count: usize,
    /// The discard pile, visible only to a player building from it.
    pub discard: Option<Vec<CardId>>,
    pub pending_discard_builds: Vec<PlayerId>,
    pub seventh_players: Vec<PlayerId>,
    pub seventh_done: bool,
}

impl CivDraft {
    /// Neighbour on the left (receives the hand in Ages I and III).
    pub fn left(&self, p: PlayerId) -> PlayerId {
        (p + 1) % self.num_players
    }

    /// Neighbour on the right (receives the hand in Age II).
    pub fn right(&self, p: PlayerId) -> PlayerId {
        (p + self.num_players - 1) % self.num_players
    }

    /// Stages of the player's wonder side.
    pub fn stages(&self, p: PlayerId) -> &'static [StageDef] {
        let ps = &self.players[p];
        &wonder(ps.wonder).sides[ps.side as usize].stages
    }

    /// Next wonder stage to build, if any.
    pub fn next_stage(&self, p: PlayerId) -> Option<&'static StageDef> {
        self.stages(p).get(self.players[p].stages_built as usize)
    }

    /// Effects of the built wonder stages.
    pub fn stage_effects(&self, p: PlayerId) -> impl Iterator<Item = &'static Effect> + '_ {
        self.stages(p)[..self.players[p].stages_built as usize]
            .iter()
            .flat_map(|s| s.effects.iter())
    }

    /// Effects of built cards and built wonder stages.
    pub fn effects(&self, p: PlayerId) -> impl Iterator<Item = &'static Effect> + '_ {
        self.players[p]
            .built
            .iter()
            .flat_map(|&c| card(c).effects.iter())
            .chain(self.stage_effects(p))
    }

    pub fn has_effect(&self, p: PlayerId, effect: &Effect) -> bool {
        self.stage_effects(p).any(|e| e == effect)
    }

    /// True if the player owns a card of the same structure (same key).
    pub fn owns_structure(&self, p: PlayerId, c: CardId) -> bool {
        let s = structure(c);
        self.players[p].built.iter().any(|&b| structure(b) == s)
    }

    pub fn free_build_available(&self, p: PlayerId) -> bool {
        self.players[p].free_build_used_age != self.age
            && self.has_effect(p, &Effect::FreeBuildOncePerAge)
    }

    pub fn shields(&self, p: PlayerId) -> i32 {
        self.effects(p)
            .map(|e| match e {
                Effect::Shields { shields } => *shields as i32,
                _ => 0,
            })
            .sum()
    }

    pub fn count_categories(&self, p: PlayerId, categories: &[Category]) -> i32 {
        self.players[p]
            .built
            .iter()
            .filter(|&&c| categories.contains(&card(c).category))
            .count() as i32
    }

    /// Value of `counter` for player `p` over `scope`.
    pub fn count(&self, p: PlayerId, counter: &Counter, scope: Scope) -> i32 {
        let one = |q: PlayerId| match counter {
            Counter::Cards { categories } => self.count_categories(q, categories),
            Counter::WonderStages => self.players[q].stages_built as i32,
            Counter::DefeatTokens => self.players[q].defeats as i32,
        };
        match scope {
            Scope::Own => one(p),
            Scope::Neighbours => one(self.left(p)) + one(self.right(p)),
            Scope::SelfAndNeighbours => one(p) + one(self.left(p)) + one(self.right(p)),
        }
    }

    /// Coins a just-built card or stage gives now.
    pub(crate) fn immediate_coins(&self, p: PlayerId, effects: &[Effect]) -> i32 {
        effects
            .iter()
            .map(|e| match e {
                Effect::Coins { coins } => *coins,
                Effect::CoinsPer {
                    counter,
                    scope,
                    coins,
                } => coins * self.count(p, counter, *scope),
                _ => 0,
            })
            .sum()
    }

    /// Distinct discard-pile cards the player could build for free.
    pub fn discard_build_options(&self, p: PlayerId) -> Vec<CardId> {
        let mut out: Vec<CardId> = Vec::new();
        for &c in &self.discard {
            if !out.contains(&c) && !self.owns_structure(p, c) {
                out.push(c);
            }
        }
        out
    }

    fn draft_actions(&self, p: PlayerId) -> Vec<Action> {
        let ps = &self.players[p];
        let stage_options = self
            .next_stage(p)
            .map(|s| payment_options(self, p, &s.cost))
            .unwrap_or_default();
        let mut out = Vec::new();
        let mut seen: Vec<CardId> = Vec::new();
        for &c in &ps.hand {
            if seen.contains(&c) {
                continue;
            }
            seen.push(c);
            let def = card(c);
            if !self.owns_structure(p, c) {
                if def.chain_from.iter().any(|f| ps.built.contains(f)) {
                    out.push(Action::Build {
                        card: c,
                        payment: Payment::Chain,
                    });
                } else {
                    for (left, right) in payment_options(self, p, &def.cost) {
                        out.push(Action::Build {
                            card: c,
                            payment: Payment::Trade { left, right },
                        });
                    }
                    if self.free_build_available(p) && !def.cost.is_free() {
                        out.push(Action::Build {
                            card: c,
                            payment: Payment::FreeBuild,
                        });
                    }
                }
            }
            for &(left, right) in &stage_options {
                out.push(Action::Wonder {
                    card: c,
                    left,
                    right,
                });
            }
            out.push(Action::Discard { card: c });
        }
        out
    }

    fn take_from_hand(&mut self, p: PlayerId, c: CardId) {
        let hand = &mut self.players[p].hand;
        let i = hand.iter().position(|&h| h == c).expect("card in hand");
        hand.swap_remove(i);
    }

    /// Resolves simultaneous plays from the hands, then pays income.
    fn resolve_plays(&mut self, plays: &[(PlayerId, Action)]) {
        let mut income = vec![0i32; self.num_players];
        let mut gained: Vec<(PlayerId, &'static [Effect])> = Vec::new();
        for &(p, action) in plays {
            let (left, right) = (self.left(p), self.right(p));
            match action {
                Action::Build { card: c, payment } => {
                    self.take_from_hand(p, c);
                    match payment {
                        Payment::Chain => {}
                        Payment::FreeBuild => self.players[p].free_build_used_age = self.age,
                        Payment::Trade { left: l, right: r } => {
                            self.players[p].coins -=
                                card(c).cost.coins as i32 + l as i32 + r as i32;
                            income[left] += l as i32;
                            income[right] += r as i32;
                        }
                    }
                    self.players[p].built.push(c);
                    gained.push((p, &card(c).effects));
                }
                Action::Wonder {
                    card: c,
                    left: l,
                    right: r,
                } => {
                    let stage = self.next_stage(p).expect("stage left");
                    self.take_from_hand(p, c);
                    self.players[p].coins -= stage.cost.coins as i32 + l as i32 + r as i32;
                    income[left] += l as i32;
                    income[right] += r as i32;
                    self.buried.push(c);
                    self.players[p].stages_built += 1;
                    if stage.effects.contains(&Effect::BuildFromDiscard) {
                        self.pending_discard_builds.push(p);
                    }
                    gained.push((p, &stage.effects));
                }
                Action::Discard { card: c } => {
                    self.take_from_hand(p, c);
                    self.discard.push(c);
                    income[p] += DISCARD_COINS;
                }
                Action::BuildFromDiscard { .. } => unreachable!("checked by legal_actions"),
            }
        }
        // Coin effects count every card placed this turn, the neighbours' too.
        for (p, effects) in gained {
            income[p] += self.immediate_coins(p, effects);
        }
        for (p, coins) in income.into_iter().enumerate() {
            self.players[p].coins += coins;
        }
    }

    fn pass_hands(&mut self) {
        let n = self.num_players;
        let hands: Vec<Vec<CardId>> = self
            .players
            .iter_mut()
            .map(|p| std::mem::take(&mut p.hand))
            .collect();
        for (p, hand) in hands.into_iter().enumerate() {
            let to = if self.age == 2 {
                (p + n - 1) % n
            } else {
                (p + 1) % n
            };
            self.players[to].hand = hand;
        }
    }

    fn start_age(&mut self, age: u8) {
        self.age = age;
        self.turn = 1;
        self.seventh_done = false;
        let n = self.num_players;
        let mut deck = age_deck_base(age, n);
        if age == 3 {
            let mut g = guilds();
            self.rng.shuffle(&mut g);
            deck.extend(g.into_iter().take(n + 2));
        }
        assert_eq!(deck.len(), HAND_SIZE * n, "deck size of age {age}");
        self.rng.shuffle(&mut deck);
        for (p, hand) in deck.chunks(HAND_SIZE).enumerate() {
            self.players[p].hand = hand.to_vec();
        }
    }

    fn resolve_military(&mut self) {
        let win = MILITARY_VICTORY[self.age as usize - 1];
        let shields: Vec<i32> = (0..self.num_players).map(|p| self.shields(p)).collect();
        for p in 0..self.num_players {
            for q in [self.left(p), self.right(p)] {
                if shields[p] > shields[q] {
                    self.players[p].military_victories += win;
                } else if shields[p] < shields[q] {
                    self.players[p].defeats += 1;
                }
            }
        }
    }

    /// Runs the automatic steps until a decision is needed or the game ends.
    fn advance(&mut self) {
        loop {
            let last_card = self.players.iter().any(|p| p.hand.len() == 1);
            if last_card && !self.seventh_done {
                self.seventh_done = true;
                self.seventh_players = (0..self.num_players)
                    .filter(|&p| {
                        self.players[p].hand.len() == 1
                            && self.has_effect(p, &Effect::PlaySeventhCard)
                    })
                    .collect();
                if !self.seventh_players.is_empty() {
                    self.phase = Phase::SeventhCard;
                    return;
                }
                continue;
            }
            if last_card {
                self.seventh_players.clear();
                for p in 0..self.num_players {
                    let hand = std::mem::take(&mut self.players[p].hand);
                    self.discard.extend(hand);
                }
                continue;
            }
            if let Some(&p) = self.pending_discard_builds.first() {
                if self.discard_build_options(p).is_empty() {
                    self.pending_discard_builds.remove(0);
                    continue;
                }
                self.phase = Phase::DiscardBuild;
                return;
            }
            if self.players.iter().all(|p| p.hand.is_empty()) {
                self.resolve_military();
                if self.age == 3 {
                    self.phase = Phase::Over;
                    return;
                }
                self.start_age(self.age + 1);
                continue;
            }
            self.phase = Phase::Draft;
            return;
        }
    }

    /// Score breakdown of every player.
    pub fn score_breakdown(&self) -> Vec<score::ScoreBreakdown> {
        (0..self.num_players)
            .map(|p| score::best_score(self, p))
            .collect()
    }

    /// Builds a position from explicit players (tests and tools): the game
    /// continues in `age` from the players' current hands, which should all
    /// have the same size (2 or more).
    pub fn from_parts(players: Vec<PlayerState>, age: u8, seed: u64) -> Self {
        let num_players = players.len();
        let mut g = CivDraft {
            num_players,
            age,
            turn: 1,
            phase: Phase::Draft,
            players,
            discard: Vec::new(),
            buried: Vec::new(),
            pending_discard_builds: Vec::new(),
            seventh_players: Vec::new(),
            seventh_done: false,
            rng: Rng::seed_from_u64(seed),
        };
        g.advance();
        g
    }

    /// Fresh player state with a wonder board, no cards and starting coins.
    pub fn new_player(wonder: WonderId, side: u8) -> PlayerState {
        PlayerState {
            wonder,
            side,
            stages_built: 0,
            coins: STARTING_COINS,
            built: Vec::new(),
            hand: Vec::new(),
            military_victories: 0,
            defeats: 0,
            free_build_used_age: 0,
        }
    }
}

/// Removes one occurrence of `c` from `pool`; returns false if absent.
fn remove_one(pool: &mut Vec<CardId>, c: CardId) -> bool {
    match pool.iter().position(|&x| x == c) {
        Some(i) => {
            pool.swap_remove(i);
            true
        }
        None => false,
    }
}

impl Game for CivDraft {
    type Config = Config;
    type Action = Action;
    type View = View;
    type Error = CivError;

    fn new_game(config: &Config, num_players: usize, seed: u64) -> Result<Self, CivError> {
        if !(MIN_PLAYERS..=MAX_PLAYERS).contains(&num_players) {
            return Err(CivError::PlayerCount(num_players));
        }
        let mut rng = Rng::seed_from_u64(seed);
        let mut boards: Vec<WonderId> = wonders().iter().map(|w| w.id).collect();
        rng.shuffle(&mut boards);
        let players = boards[..num_players]
            .iter()
            .map(|&w| {
                let side = match config.sides {
                    SidePolicy::A => 0,
                    SidePolicy::B => 1,
                    SidePolicy::Random => rng.below(2) as u8,
                };
                CivDraft::new_player(w, side)
            })
            .collect();
        let mut g = CivDraft {
            num_players,
            age: 1,
            turn: 1,
            phase: Phase::Draft,
            players,
            discard: Vec::new(),
            buried: Vec::new(),
            pending_discard_builds: Vec::new(),
            seventh_players: Vec::new(),
            seventh_done: false,
            rng,
        };
        g.start_age(1);
        Ok(g)
    }

    fn num_players(&self) -> usize {
        self.num_players
    }

    fn to_act(&self) -> Vec<PlayerId> {
        match self.phase {
            Phase::Draft => (0..self.num_players).collect(),
            Phase::SeventhCard => self.seventh_players.clone(),
            Phase::DiscardBuild => vec![self.pending_discard_builds[0]],
            Phase::Over => Vec::new(),
        }
    }

    fn legal_actions(&self, p: PlayerId) -> Vec<Action> {
        if !self.to_act().contains(&p) {
            return Vec::new();
        }
        match self.phase {
            Phase::Draft | Phase::SeventhCard => self.draft_actions(p),
            Phase::DiscardBuild => self
                .discard_build_options(p)
                .into_iter()
                .map(|card| Action::BuildFromDiscard { card })
                .collect(),
            Phase::Over => Vec::new(),
        }
    }

    fn apply(&mut self, joint: &[(PlayerId, Action)]) -> Result<(), CivError> {
        let mut actors: Vec<PlayerId> = joint.iter().map(|&(p, _)| p).collect();
        actors.sort_unstable();
        if actors != self.to_act() {
            return Err(CivError::WrongActors);
        }
        for (p, a) in joint {
            if !self.legal_actions(*p).contains(a) {
                return Err(CivError::Illegal { player: *p });
            }
        }
        match self.phase {
            Phase::Draft => {
                self.resolve_plays(joint);
                if self.players.iter().all(|p| p.hand.len() > 1) {
                    self.pass_hands();
                    self.turn += 1;
                }
            }
            Phase::SeventhCard => self.resolve_plays(joint),
            Phase::DiscardBuild => {
                let (p, action) = joint[0];
                let Action::BuildFromDiscard { card: c } = action else {
                    unreachable!("checked by legal_actions")
                };
                self.pending_discard_builds.remove(0);
                remove_one(&mut self.discard, c);
                self.players[p].built.push(c);
                let coins = self.immediate_coins(p, &card(c).effects);
                self.players[p].coins += coins;
            }
            Phase::Over => unreachable!("no actors when over"),
        }
        self.advance();
        Ok(())
    }

    fn view(&self, player: PlayerId) -> View {
        let discard_visible = self.phase == Phase::DiscardBuild
            && self.pending_discard_builds.first() == Some(&player);
        View {
            player,
            num_players: self.num_players,
            age: self.age,
            turn: self.turn,
            phase: self.phase,
            to_act: self.to_act(),
            hand: self.players[player].hand.clone(),
            players: self
                .players
                .iter()
                .map(|ps| PublicPlayer {
                    wonder: ps.wonder,
                    side: ps.side,
                    stages_built: ps.stages_built,
                    coins: ps.coins,
                    built: ps.built.clone(),
                    hand_size: ps.hand.len(),
                    military_victories: ps.military_victories,
                    defeats: ps.defeats,
                    free_build_used_age: ps.free_build_used_age,
                })
                .collect(),
            discard_count: self.discard.len(),
            discard: discard_visible.then(|| self.discard.clone()),
            pending_discard_builds: self.pending_discard_builds.clone(),
            seventh_players: self.seventh_players.clone(),
            seventh_done: self.seventh_done,
        }
    }

    fn scores(&self) -> Vec<i32> {
        self.score_breakdown().iter().map(|s| s.total).collect()
    }

    fn determinize(view: &View, rng: &mut Rng) -> Self {
        let n = view.num_players;
        // Cards the viewer can see, which are not in the hidden pools.
        let mut known: Vec<CardId> = view
            .players
            .iter()
            .flat_map(|p| p.built.iter().copied())
            .collect();
        known.extend(view.hand.iter().copied());
        if let Some(d) = &view.discard {
            known.extend(d.iter().copied());
        }
        // Hidden pools: every dealt deck minus the known cards.
        let mut pools: Vec<Vec<CardId>> = Vec::new();
        for age in 1..=view.age {
            let mut deck = age_deck_base(age, n);
            if age == 3 {
                let all = guilds();
                let mut seen: Vec<CardId> =
                    all.iter().copied().filter(|g| known.contains(g)).collect();
                let mut unseen: Vec<CardId> =
                    all.iter().copied().filter(|g| !known.contains(g)).collect();
                rng.shuffle(&mut unseen);
                let missing = (n + 2).saturating_sub(seen.len());
                seen.extend(unseen.into_iter().take(missing));
                deck.extend(seen);
            }
            for &c in &known {
                if card(c).age == age {
                    remove_one(&mut deck, c);
                }
            }
            rng.shuffle(&mut deck);
            pools.push(deck);
        }
        // Other players' hands come from the current age's pool.
        let mut current = pools.pop().unwrap_or_default();
        let mut players: Vec<PlayerState> = Vec::with_capacity(n);
        for (q, pp) in view.players.iter().enumerate() {
            let hand = if q == view.player {
                view.hand.clone()
            } else {
                let k = pp.hand_size.min(current.len());
                current.split_off(current.len() - k)
            };
            players.push(PlayerState {
                wonder: pp.wonder,
                side: pp.side,
                stages_built: pp.stages_built,
                coins: pp.coins,
                built: pp.built.clone(),
                hand,
                military_victories: pp.military_victories,
                defeats: pp.defeats,
                free_build_used_age: pp.free_build_used_age,
            });
        }
        // The rest is split between the discard pile and wonder stages.
        let mut rest: Vec<CardId> = pools.into_iter().flatten().chain(current).collect();
        rng.shuffle(&mut rest);
        let discard = match &view.discard {
            Some(d) => d.clone(),
            None => {
                let k = view.discard_count.min(rest.len());
                rest.split_off(rest.len() - k)
            }
        };
        CivDraft {
            num_players: n,
            age: view.age,
            turn: view.turn,
            phase: view.phase,
            players,
            discard,
            buried: rest,
            pending_discard_builds: view.pending_discard_builds.clone(),
            seventh_players: view.seventh_players.clone(),
            seventh_done: view.seventh_done,
            rng: rng.fork(),
        }
    }
}
