//! Rules data: resources, cards and wonder boards, loaded from `data/*.json`.
//!
//! The JSON files name resources and science symbols (`"wood"`, `"gear"`);
//! `data/resources.json` is the registry of those names. The loader maps the
//! names to numeric ids once, so the rules work on numbers only: resources
//! are ids `0..7` (see [`res`]), science symbols ids `0..3` (see [`sym`]);
//! cards and wonders are referenced by id. The only other text is each
//! card's and wonder's English `key`, used by the theme layer to join names,
//! icons and art.
//!
//! Unknown names or unsupported shapes in the data are a bug in the data
//! files: loading panics with a message naming the offending value.

use serde::de::{self, Deserializer, MapAccess, Visitor};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use std::sync::OnceLock;

/// Number of resource kinds (the registry without the currency).
pub const NUM_RESOURCES: usize = 7;
/// Number of science symbols.
pub const NUM_SYMBOLS: usize = 3;
/// Count of each resource id.
pub type Resources = [u8; NUM_RESOURCES];
/// Index into [`cards()`].
pub type CardId = u16;
/// Index into [`wonders()`].
pub type WonderId = u8;

/// Resource ids: the order of the non-currency entries of
/// `data/resources.json` (checked by the data tests).
pub mod res {
    pub const WOOD: u8 = 0;
    pub const CLAY: u8 = 1;
    pub const STONE: u8 = 2;
    pub const ORE: u8 = 3;
    pub const GLASS: u8 = 4;
    pub const LOOM: u8 = 5;
    pub const PAPYRUS: u8 = 6;
    /// Raw materials (brown cards), as opposed to manufactured goods (grey).
    pub fn is_raw(r: u8) -> bool {
        super::resource(r).kind == super::ResourceKind::Raw
    }
}

/// Science symbol ids: the order of `symbols` in `data/resources.json`.
pub mod sym {
    pub const COMPASS: u8 = 0;
    pub const GEAR: u8 = 1;
    pub const TABLET: u8 = 2;
}

// --- Resource registry (`data/resources.json`) --------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResourceKind {
    /// Coins: paid in costs (`"coin"`), never produced or traded.
    Currency,
    Raw,
    Manufactured,
}

/// One resource of the registry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResourceDef {
    /// Name used in the data files, e.g. `"wood"`.
    pub key: String,
    pub kind: ResourceKind,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawResourceDef {
    kind: ResourceKind,
}

/// Registry entries in file order (the order defines the ids).
struct OrderedResources(Vec<(String, RawResourceDef)>);

impl<'de> Deserialize<'de> for OrderedResources {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct OrderedVisitor;
        impl<'de> Visitor<'de> for OrderedVisitor {
            type Value = OrderedResources;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a map of resource name to {\"kind\": ...}")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut out: Vec<(String, RawResourceDef)> = Vec::new();
                while let Some((key, def)) = map.next_entry::<String, RawResourceDef>()? {
                    if out.iter().any(|(k, _)| *k == key) {
                        return Err(de::Error::custom(format!("duplicate resource `{key}`")));
                    }
                    out.push((key, def));
                }
                Ok(OrderedResources(out))
            }
        }
        d.deserialize_map(OrderedVisitor)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawRegistry {
    resources: OrderedResources,
    symbols: Vec<String>,
}

#[derive(Debug)]
struct Registry {
    /// Name of the currency (`"coin"`), the cost key for coins.
    currency: String,
    /// Non-currency resources; the index is the resource id.
    resources: Vec<ResourceDef>,
    /// Science symbol names; the index is the symbol id.
    symbols: Vec<String>,
}

fn parse_registry(json: &str) -> Result<Registry, String> {
    let raw: RawRegistry = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let mut currency = Vec::new();
    let mut resources = Vec::new();
    for (key, def) in raw.resources.0 {
        if def.kind == ResourceKind::Currency {
            currency.push(key);
        } else {
            resources.push(ResourceDef {
                key,
                kind: def.kind,
            });
        }
    }
    let [currency] = <[String; 1]>::try_from(currency)
        .map_err(|c| format!("expected exactly one currency resource, found {c:?}"))?;
    if resources.len() != NUM_RESOURCES {
        return Err(format!(
            "expected {NUM_RESOURCES} non-currency resources, found {}",
            resources.len()
        ));
    }
    if raw.symbols.len() != NUM_SYMBOLS {
        return Err(format!(
            "expected {NUM_SYMBOLS} science symbols, found {:?}",
            raw.symbols
        ));
    }
    for (i, s) in raw.symbols.iter().enumerate() {
        if raw.symbols[..i].contains(s) {
            return Err(format!("duplicate science symbol `{s}`"));
        }
    }
    Ok(Registry {
        currency,
        resources,
        symbols: raw.symbols,
    })
}

fn registry() -> &'static Registry {
    static REGISTRY: OnceLock<Registry> = OnceLock::new();
    REGISTRY.get_or_init(|| {
        parse_registry(include_str!("../data/resources.json"))
            .unwrap_or_else(|e| panic!("invalid data/resources.json: {e}"))
    })
}

/// One resource by id.
pub fn resource(id: u8) -> &'static ResourceDef {
    &registry().resources[id as usize]
}

/// Resource id by name (`None` for the currency and unknown names).
pub fn resource_id(key: &str) -> Option<u8> {
    registry()
        .resources
        .iter()
        .position(|r| r.key == key)
        .map(|i| i as u8)
}

/// Name of the currency in costs (`"coin"`).
pub fn currency_key() -> &'static str {
    &registry().currency
}

/// Science symbol id by name.
pub fn symbol_id(key: &str) -> Option<u8> {
    registry()
        .symbols
        .iter()
        .position(|s| s == key)
        .map(|i| i as u8)
}

/// Science symbol name by id.
pub fn symbol_key(id: u8) -> &'static str {
    &registry().symbols[id as usize]
}

/// Resource id of a produced or traded resource name.
fn resource_index(key: &str) -> Result<u8, String> {
    resource_id(key).ok_or_else(|| {
        if key == currency_key() {
            format!("`{key}` is the currency: it is only valid as a cost")
        } else {
            format!("unknown resource `{key}` (not in data/resources.json)")
        }
    })
}

fn de_resource<'de, D: Deserializer<'de>>(d: D) -> Result<u8, D::Error> {
    let key = String::deserialize(d)?;
    resource_index(&key).map_err(de::Error::custom)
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

/// A cost. In the data files a sparse map of resource name to amount,
/// coins included (`{"coin": 1, "wood": 2}`; free is `{}`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(try_from = "BTreeMap<String, u8>")]
pub struct Cost {
    pub coins: u8,
    pub resources: Resources,
}

impl Cost {
    pub fn is_free(&self) -> bool {
        self.coins == 0 && self.resources.iter().all(|&r| r == 0)
    }
}

impl TryFrom<BTreeMap<String, u8>> for Cost {
    type Error = String;

    fn try_from(map: BTreeMap<String, u8>) -> Result<Self, String> {
        let mut cost = Cost::default();
        for (key, n) in map {
            if n == 0 {
                return Err(format!("cost `{key}: 0`: leave zero amounts out"));
            }
            if key == currency_key() {
                cost.coins = n;
            } else {
                cost.resources[resource_index(&key)? as usize] = n;
            }
        }
        Ok(cost)
    }
}

/// A card or stage effect. Loaded from [`RawEffect`], the data-file shape.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(try_from = "RawEffect")]
pub enum Effect {
    /// Produces one of the `options` each turn. Each option is a bundle
    /// (units of each resource id), e.g. 2 wood and 1 stone. A single option
    /// is fixed production. Only tradeable production can be bought by
    /// neighbours.
    Produce {
        options: Vec<Resources>,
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

fn yes() -> bool {
    true
}

/// An effect as written in the data files: resources and symbols by name.
#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
enum RawEffect {
    /// `options` are alternative bundles (resource name to amount), one of
    /// which is produced each turn. `tradeable` is written only when false.
    Produce {
        options: Vec<BTreeMap<String, u8>>,
        #[serde(default = "yes")]
        tradeable: bool,
    },
    Points {
        points: i32,
    },
    Coins {
        coins: i32,
    },
    Shields {
        shields: u8,
    },
    Science {
        symbol: String,
    },
    ScienceChoice,
    TradeDiscount {
        resources: Vec<String>,
        sides: Vec<Side>,
    },
    CoinsPer {
        counter: Counter,
        scope: Scope,
        coins: i32,
    },
    PointsPer {
        counter: Counter,
        scope: Scope,
        points: i32,
    },
    FreeBuildOncePerAge,
    BuildFromDiscard,
    PlaySeventhCard,
    CopyNeighbourGuild,
}

/// Maps `produce` options (bundles of resource name to amount) to bundles of
/// resource ids. Every option needs at least one resource, amounts are
/// positive and no option may repeat another.
fn produce_options(options: &[BTreeMap<String, u8>]) -> Result<Vec<Resources>, String> {
    if options.is_empty() {
        return Err("produce needs at least one option".into());
    }
    let mut out: Vec<Resources> = Vec::new();
    for option in options {
        if option.is_empty() {
            return Err(format!(
                "produce options {options:?} contain an empty bundle"
            ));
        }
        let mut bundle = Resources::default();
        for (key, &n) in option {
            if n == 0 {
                return Err(format!("produce option {option:?} has amount 0"));
            }
            bundle[resource_index(key)? as usize] = n;
        }
        if out.contains(&bundle) {
            return Err(format!("produce options {options:?} repeat {option:?}"));
        }
        out.push(bundle);
    }
    Ok(out)
}

impl TryFrom<RawEffect> for Effect {
    type Error = String;

    fn try_from(raw: RawEffect) -> Result<Self, String> {
        Ok(match raw {
            RawEffect::Produce { options, tradeable } => Effect::Produce {
                options: produce_options(&options)?,
                tradeable,
            },
            RawEffect::Points { points } => Effect::Points { points },
            RawEffect::Coins { coins } => Effect::Coins { coins },
            RawEffect::Shields { shields } => Effect::Shields { shields },
            RawEffect::Science { symbol } => Effect::Science {
                symbol: symbol_id(&symbol).ok_or_else(|| {
                    format!("unknown science symbol `{symbol}` (not in data/resources.json)")
                })?,
            },
            RawEffect::ScienceChoice => Effect::ScienceChoice,
            RawEffect::TradeDiscount { resources, sides } => Effect::TradeDiscount {
                resources: resources
                    .iter()
                    .map(|r| resource_index(r))
                    .collect::<Result<_, _>>()?,
                sides,
            },
            RawEffect::CoinsPer {
                counter,
                scope,
                coins,
            } => Effect::CoinsPer {
                counter,
                scope,
                coins,
            },
            RawEffect::PointsPer {
                counter,
                scope,
                points,
            } => Effect::PointsPer {
                counter,
                scope,
                points,
            },
            RawEffect::FreeBuildOncePerAge => Effect::FreeBuildOncePerAge,
            RawEffect::BuildFromDiscard => Effect::BuildFromDiscard,
            RawEffect::PlaySeventhCard => Effect::PlaySeventhCard,
            RawEffect::CopyNeighbourGuild => Effect::CopyNeighbourGuild,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CardDef {
    pub id: CardId,
    /// Original English card name: the join key for the theme layer.
    pub key: String,
    pub age: u8,
    /// One entry per copy: the copy is used with at least this many players.
    pub min_players: Vec<u8>,
    pub category: Category,
    pub cost: Cost,
    /// Owning any of these cards makes this one free. Not in the data files:
    /// derived from `chain_to` at load.
    #[serde(skip)]
    pub chain_from: Vec<CardId>,
    /// Cards this one makes free.
    pub chain_to: Vec<CardId>,
    pub effects: Vec<Effect>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StageDef {
    pub cost: Cost,
    pub effects: Vec<Effect>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WonderSideDef {
    /// "A" or "B".
    pub side: String,
    pub stages: Vec<StageDef>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WonderDef {
    pub id: WonderId,
    /// English historic name: the join key for the theme layer.
    pub key: String,
    /// Resource id the board produces (tradeable); a name in the data files.
    #[serde(deserialize_with = "de_resource")]
    pub resource: u8,
    /// Side A at index 0, side B at index 1.
    pub sides: Vec<WonderSideDef>,
}

/// Parses `cards.json` and derives `chain_from` from `chain_to`.
fn parse_cards(json: &str) -> Result<Vec<CardDef>, String> {
    let mut cards: Vec<CardDef> = serde_json::from_str(json).map_err(|e| e.to_string())?;
    for (i, c) in cards.iter().enumerate() {
        if c.id as usize != i {
            return Err(format!(
                "card ids must equal their index ({} at {i})",
                c.key
            ));
        }
    }
    for i in 0..cards.len() {
        for t in cards[i].chain_to.clone() {
            let from = cards[i].id;
            let target = cards
                .get_mut(t as usize)
                .ok_or_else(|| format!("card {from} chains to unknown card {t}"))?;
            target.chain_from.push(from);
        }
    }
    Ok(cards)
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
        let cards = parse_cards(include_str!("../data/cards.json"))
            .unwrap_or_else(|e| panic!("invalid data/cards.json: {e}"));
        let wonders: Vec<WonderDef> = serde_json::from_str(include_str!("../data/wonders.json"))
            .unwrap_or_else(|e| panic!("invalid data/wonders.json: {e}"));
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

#[cfg(test)]
mod tests {
    use super::*;

    fn effect(json: &str) -> Result<Effect, String> {
        serde_json::from_str(json).map_err(|e| e.to_string())
    }

    fn cost(json: &str) -> Result<Cost, String> {
        serde_json::from_str(json).map_err(|e| e.to_string())
    }

    #[test]
    fn sparse_costs_include_coins() {
        assert_eq!(cost("{}").unwrap(), Cost::default());
        let c = cost(r#"{"coin": 1, "wood": 2, "papyrus": 1}"#).unwrap();
        assert_eq!(c.coins, 1);
        assert_eq!(c.resources, [2, 0, 0, 0, 0, 0, 1]);
        assert!(cost(r#"{"wod": 1}"#)
            .unwrap_err()
            .contains("unknown resource `wod`"));
        assert!(cost(r#"{"wood": 0}"#)
            .unwrap_err()
            .contains("leave zero amounts out"));
    }

    #[test]
    fn produce_options_map_to_bundles() {
        assert_eq!(
            effect(r#"{"type": "produce", "options": [{"stone": 1}, {"wood": 1}]}"#).unwrap(),
            Effect::Produce {
                options: vec![[0, 0, 1, 0, 0, 0, 0], [1, 0, 0, 0, 0, 0, 0]],
                tradeable: true
            }
        );
        assert_eq!(
            effect(r#"{"type": "produce", "options": [{"wood": 2}]}"#).unwrap(),
            Effect::Produce {
                options: vec![[2, 0, 0, 0, 0, 0, 0]],
                tradeable: true
            }
        );
        assert_eq!(
            effect(r#"{"type": "produce", "options": [{"glass": 1}], "tradeable": false}"#)
                .unwrap(),
            Effect::Produce {
                options: vec![[0, 0, 0, 0, 1, 0, 0]],
                tradeable: false
            }
        );
        // Bundles of several resources and alternatives of different sizes.
        assert_eq!(
            effect(r#"{"type": "produce", "options": [{"wood": 2, "stone": 1}]}"#).unwrap(),
            Effect::Produce {
                options: vec![[2, 0, 1, 0, 0, 0, 0]],
                tradeable: true
            }
        );
        assert_eq!(
            effect(r#"{"type": "produce", "options": [{"wood": 2}, {"clay": 1, "ore": 1}]}"#)
                .unwrap(),
            Effect::Produce {
                options: vec![[2, 0, 0, 0, 0, 0, 0], [0, 1, 0, 1, 0, 0, 0]],
                tradeable: true
            }
        );
        assert_eq!(res::WOOD, 0);
        assert_eq!(res::STONE, 2);
        assert_eq!(res::GLASS, 4);
    }

    #[test]
    fn invalid_produce_shapes_are_rejected() {
        let err = |json| effect(json).unwrap_err();
        assert!(err(r#"{"type": "produce", "options": []}"#).contains("at least one option"));
        assert!(err(r#"{"type": "produce", "options": [{}]}"#).contains("empty bundle"));
        assert!(err(r#"{"type": "produce", "options": [{"wood": 0}]}"#).contains("amount 0"));
        assert!(err(
            r#"{"type": "produce", "options": [{"wood": 1, "clay": 1}, {"clay": 1, "wood": 1}]}"#
        )
        .contains("repeat"));
        assert!(err(r#"{"type": "produce", "options": [{"coin": 1}]}"#).contains("currency"));
        assert!(err(r#"{"type": "produce", "options": [{"wod": 1}]}"#).contains("unknown resource"));
        // The old format is gone.
        assert!(
            err(r#"{"type": "produce", "options": [{"wood": 1}], "amount": 1}"#).contains("amount")
        );
    }

    #[test]
    fn symbols_and_discounts_use_names() {
        assert_eq!(
            effect(r#"{"type": "science", "symbol": "gear"}"#).unwrap(),
            Effect::Science { symbol: sym::GEAR }
        );
        assert!(effect(r#"{"type": "science", "symbol": "cog"}"#)
            .unwrap_err()
            .contains("unknown science symbol `cog`"));
        assert_eq!(
            effect(
                r#"{"type": "trade_discount", "resources": ["glass", "loom"], "sides": ["left"]}"#
            )
            .unwrap(),
            Effect::TradeDiscount {
                resources: vec![res::GLASS, res::LOOM],
                sides: vec![Side::Left]
            }
        );
    }

    #[test]
    fn chain_from_is_derived_and_not_read() {
        let card = |id: u16, chain_to: &str| {
            format!(
                r#"{{"id": {id}, "key": "C{id}", "age": 1, "min_players": [3], "category": "civilian",
                    "cost": {{}}, "chain_to": {chain_to}, "effects": [{{"type": "points", "points": 1}}]}}"#
            )
        };
        let json = format!(
            "[{}, {}, {}]",
            card(0, "[2]"),
            card(1, "[2]"),
            card(2, "[]")
        );
        let cards = parse_cards(&json).unwrap();
        assert_eq!(cards[2].chain_from, vec![0, 1]);
        assert!(cards[0].chain_from.is_empty());
        let bad = format!("[{}]", card(0, "[5]"));
        assert!(parse_cards(&bad).unwrap_err().contains("unknown card 5"));
        let old = format!("[{}]", card(0, "[]"))
            .replace("\"chain_to\"", "\"chain_from\": [], \"chain_to\"");
        assert!(parse_cards(&old).unwrap_err().contains("chain_from"));
    }

    #[test]
    fn registry_needs_one_currency_and_all_resources() {
        let ok = include_str!("../data/resources.json");
        assert!(parse_registry(ok).is_ok());
        let no_coin = ok.replace("\"coin\": {\"kind\": \"currency\"},", "");
        assert!(parse_registry(&no_coin)
            .unwrap_err()
            .contains("one currency"));
        let dup = ok.replace("\"clay\"", "\"wood\"");
        assert!(parse_registry(&dup)
            .unwrap_err()
            .contains("duplicate resource `wood`"));
    }
}
