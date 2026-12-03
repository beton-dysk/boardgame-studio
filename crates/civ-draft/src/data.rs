//! Rules data: cards and wonder boards, loaded from `data/*.json`.
//!
//! Everything is numeric. Resources are ids `0..7` (see [`res`]), science
//! symbols ids `0..3` (see [`sym`]); cards and wonders are referenced by id.
//! The only text is each card's and wonder's English `key`, used by the theme
//! layer to join names, icons and art.

use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

/// Number of resource kinds.
pub const NUM_RESOURCES: usize = 7;
/// Count of each resource id.
pub type Resources = [u8; NUM_RESOURCES];
/// Index into [`cards()`].
pub type CardId = u16;
/// Index into [`wonders()`].
pub type WonderId = u8;

/// Resource ids.
pub mod res {
    pub const WOOD: u8 = 0;
    pub const CLAY: u8 = 1;
    pub const STONE: u8 = 2;
    pub const ORE: u8 = 3;
    pub const GLASS: u8 = 4;
    pub const LOOM: u8 = 5;
    pub const PAPYRUS: u8 = 6;
    /// Raw materials (brown cards) are `0..=3`, manufactured goods (grey) `4..=6`.
    pub fn is_raw(r: u8) -> bool {
        r <= ORE
    }
}

/// Science symbol ids.
pub mod sym {
    pub const COMPASS: u8 = 0;
    pub const GEAR: u8 = 1;
    pub const TABLET: u8 = 2;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    Raw,
    Manufactured,
    Civilian,
    Commercial,
    Military,
    Scientific,
    Guild,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    #[serde(rename = "self")]
    Own,
    Neighbours,
    SelfAndNeighbours,
}

/// What a per-unit effect counts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Counter {
    Cards { categories: Vec<Category> },
    WonderStages,
    DefeatTokens,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cost {
    pub coins: u8,
    pub resources: Resources,
}

impl Cost {
    pub fn is_free(&self) -> bool {
        self.coins == 0 && self.resources.iter().all(|&r| r == 0)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Effect {
    /// Produces `amount` units of one of `resources` each turn. Only
    /// tradeable production can be bought by neighbours.
    Produce {
        resources: Vec<u8>,
        amount: u8,
        tradeable: bool,
    },
    Points {
        points: i32,
    },
    /// Coins taken once, when built.
    Coins {
        coins: i32,
    },
    Shields {
        shields: u8,
    },
    Science {
        symbol: u8,
    },
    /// One science symbol of the owner's choice, chosen at scoring.
    ScienceChoice,
    /// Buying `resources` from the neighbours on `sides` costs 1 coin.
    TradeDiscount {
        resources: Vec<u8>,
        sides: Vec<Side>,
    },
    /// Coins taken once, when built, per counted unit.
    CoinsPer {
        counter: Counter,
        scope: Scope,
        coins: i32,
    },
    /// Victory points at the end of the game per counted unit.
    PointsPer {
        counter: Counter,
        scope: Scope,
        points: i32,
    },
    /// Once per age, build a card for free.
    FreeBuildOncePerAge,
    /// At the end of the turn, build one card from the discard pile for free.
    BuildFromDiscard,
    /// Play the 7th card of each age instead of discarding it.
    PlaySeventhCard,
    /// At the end of the game, copy one guild built by a neighbour.
    CopyNeighbourGuild,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CardDef {
    pub id: CardId,
    /// Original English card name: the join key for the theme layer.
    pub key: String,
    pub age: u8,
    /// One entry per copy: the copy is used with at least this many players.
    pub min_players: Vec<u8>,
    pub category: Category,
    pub cost: Cost,
    /// Owning any of these cards makes this one free.
    pub chain_from: Vec<CardId>,
    /// Cards this one makes free.
    pub chain_to: Vec<CardId>,
    pub effects: Vec<Effect>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StageDef {
    pub cost: Cost,
    pub effects: Vec<Effect>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WonderSideDef {
    /// "A" or "B".
    pub side: String,
    pub stages: Vec<StageDef>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WonderDef {
    pub id: WonderId,
    /// English historic name: the join key for the theme layer.
    pub key: String,
    /// Resource id the board produces (tradeable).
    pub resource: u8,
    /// Side A at index 0, side B at index 1.
    pub sides: Vec<WonderSideDef>,
}

struct Data {
    cards: Vec<CardDef>,
    wonders: Vec<WonderDef>,
    /// Cards with the same key (e.g. the Age I and Age II Loom) are the same
    /// structure: a player may own only one of them.
    structure: Vec<CardId>,
}

fn data() -> &'static Data {
    static DATA: OnceLock<Data> = OnceLock::new();
    DATA.get_or_init(|| {
        let cards: Vec<CardDef> =
            serde_json::from_str(include_str!("../data/cards.json")).expect("valid cards.json");
        let wonders: Vec<WonderDef> =
            serde_json::from_str(include_str!("../data/wonders.json")).expect("valid wonders.json");
        for (i, c) in cards.iter().enumerate() {
            assert_eq!(c.id as usize, i, "card ids must equal their index");
        }
        for (i, w) in wonders.iter().enumerate() {
            assert_eq!(w.id as usize, i, "wonder ids must equal their index");
            assert_eq!(w.sides.len(), 2, "wonder {} needs sides A and B", w.id);
        }
        let structure = cards
            .iter()
            .map(|c| cards.iter().find(|o| o.key == c.key).expect("self").id)
            .collect();
        Data {
            cards,
            wonders,
            structure,
        }
    })
}

/// All cards, indexed by id.
pub fn cards() -> &'static [CardDef] {
    &data().cards
}

/// One card by id.
pub fn card(id: CardId) -> &'static CardDef {
    &data().cards[id as usize]
}

/// All wonder boards, indexed by id.
pub fn wonders() -> &'static [WonderDef] {
    &data().wonders
}

/// One wonder board by id.
pub fn wonder(id: WonderId) -> &'static WonderDef {
    &data().wonders[id as usize]
}

/// Structure id of a card: equal for cards that count as the same building.
pub fn structure(id: CardId) -> CardId {
    data().structure[id as usize]
}

/// Card id by key and age (test and tooling helper).
pub fn card_by_key(key: &str, age: u8) -> Option<CardId> {
    cards()
        .iter()
        .find(|c| c.key == key && c.age == age)
        .map(|c| c.id)
}

/// Wonder id by key (test and tooling helper).
pub fn wonder_by_key(key: &str) -> Option<WonderId> {
    wonders().iter().find(|w| w.key == key).map(|w| w.id)
}

/// The non-guild cards of `age` used with `players` players, one id per copy.
pub fn age_deck_base(age: u8, players: usize) -> Vec<CardId> {
    let mut deck = Vec::new();
    for c in cards() {
        if c.age == age && c.category != Category::Guild {
            for &mp in &c.min_players {
                if mp as usize <= players {
                    deck.push(c.id);
                }
            }
        }
    }
    deck
}

/// All guild card ids.
pub fn guilds() -> Vec<CardId> {
    cards()
        .iter()
        .filter(|c| c.category == Category::Guild)
        .map(|c| c.id)
        .collect()
}
