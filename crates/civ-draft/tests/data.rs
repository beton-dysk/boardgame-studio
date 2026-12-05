//! Rules data checks: ids, keys, chains and deck sizes.

use civ_draft::data::{
    age_deck_base, card, cards, currency_key, guilds, res, resource, resource_id, sym, symbol_id,
    symbol_key, wonders, Category, ResourceKind, NUM_RESOURCES,
};
use civ_draft::{CivDraft, Config};
use engine::Game;

#[test]
fn registry_order_defines_the_ids() {
    assert_eq!(currency_key(), "coin");
    assert_eq!(resource_id("coin"), None, "coins are not a resource id");
    let names = ["wood", "clay", "stone", "ore", "glass", "loom", "papyrus"];
    let ids = [
        res::WOOD,
        res::CLAY,
        res::STONE,
        res::ORE,
        res::GLASS,
        res::LOOM,
        res::PAPYRUS,
    ];
    for (name, id) in names.into_iter().zip(ids) {
        assert_eq!(resource_id(name), Some(id), "{name}");
        assert_eq!(resource(id).key, name);
    }
    for r in 0..NUM_RESOURCES as u8 {
        let raw = r <= res::ORE;
        assert_eq!(res::is_raw(r), raw);
        let kind = if raw {
            ResourceKind::Raw
        } else {
            ResourceKind::Manufactured
        };
        assert_eq!(resource(r).kind, kind);
    }
    for (name, id) in [
        ("compass", sym::COMPASS),
        ("gear", sym::GEAR),
        ("tablet", sym::TABLET),
    ] {
        assert_eq!(symbol_id(name), Some(id));
        assert_eq!(symbol_key(id), name);
    }
}

#[test]
fn deck_sizes_are_seven_per_player_in_every_age() {
    for players in 3..=7 {
        for age in 1..=3u8 {
            let mut size = age_deck_base(age, players).len();
            if age == 3 {
                size += players + 2; // guilds
            }
            assert_eq!(size, 7 * players, "age {age}, {players} players");
        }
    }
}

#[test]
fn setup_deals_seven_cards_to_everyone() {
    for players in 3..=7 {
        let g = CivDraft::new_game(&Config::default(), players, 1).unwrap();
        assert!(g.players.iter().all(|p| p.hand.len() == 7));
        let mut boards: Vec<_> = g.players.iter().map(|p| p.wonder).collect();
        boards.sort();
        boards.dedup();
        assert_eq!(boards.len(), players, "each player gets a different wonder");
    }
    assert!(CivDraft::new_game(&Config::default(), 2, 1).is_err());
    assert!(CivDraft::new_game(&Config::default(), 8, 1).is_err());
}

#[test]
fn ten_guilds() {
    assert_eq!(guilds().len(), 10);
    assert!(guilds().iter().all(|&g| card(g).age == 3));
}

#[test]
fn card_ids_keys_and_chains_are_consistent() {
    for (i, c) in cards().iter().enumerate() {
        assert_eq!(c.id as usize, i);
        assert!((1..=3).contains(&c.age));
        assert!(!c.min_players.is_empty());
        assert!(c.min_players.iter().all(|&m| (3..=7).contains(&m)));
        assert!(
            c.key.is_ascii() && !c.key.is_empty(),
            "keys are plain English names"
        );
        assert!(!c.effects.is_empty(), "{} has no effects", c.key);
        assert!(c.cost.resources.iter().all(|&r| r <= 4));
        for &f in &c.chain_from {
            assert_eq!(
                card(f).age + 1,
                c.age,
                "{} chains from the previous age",
                c.key
            );
            assert!(card(f).chain_to.contains(&c.id));
        }
        for &t in &c.chain_to {
            assert!(card(t).chain_from.contains(&c.id));
        }
        // Only the grey cards repeat (Age I and Age II) under one key.
        let same_key = cards().iter().filter(|o| o.key == c.key).count();
        assert!(
            same_key == 1 || c.category == Category::Manufactured,
            "{}",
            c.key
        );
    }
}

#[test]
fn seven_wonders_with_two_sides() {
    assert_eq!(wonders().len(), 7);
    let mut base: Vec<u8> = wonders().iter().map(|w| w.resource).collect();
    base.sort();
    assert_eq!(
        base,
        (0..7).collect::<Vec<u8>>(),
        "each board produces a different resource"
    );
    for w in wonders() {
        assert!(w.key.is_ascii());
        assert_eq!(w.sides[0].side, "A");
        assert_eq!(w.sides[1].side, "B");
        assert!(w.sides.iter().all(|s| (2..=4).contains(&s.stages.len())));
    }
}
