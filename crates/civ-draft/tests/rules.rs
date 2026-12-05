//! Unit tests of individual rules on hand-built positions.
//!
//! Seats: `left(p) = p + 1`, `right(p) = p - 1` (mod n). With three players,
//! player 0's left neighbour is 1 and right neighbour is 2.

use civ_draft::data::{card_by_key, res, wonder_by_key, CardDef, CardId, Cost, Side};
use civ_draft::score::{science_points, score_with};
use civ_draft::trade::{payment_options, payment_options_with, prices, production, Neighbours};
use civ_draft::{Action, CivDraft, Payment, Phase};
use engine::{Game, PlayerId};

fn cid(key: &str, age: u8) -> CardId {
    card_by_key(key, age).unwrap_or_else(|| panic!("no card {key} in age {age}"))
}

/// Three players with the given (wonder key, side) boards and hands.
fn game(boards: [(&str, u8); 3], age: u8, hands: [Vec<CardId>; 3]) -> CivDraft {
    let players = boards
        .iter()
        .zip(hands)
        .map(|(&(w, side), hand)| {
            let mut p = CivDraft::new_player(wonder_by_key(w).expect("wonder"), side);
            p.hand = hand;
            p
        })
        .collect();
    CivDraft::from_parts(players, age, 7)
}

fn filler(age: u8, n: usize) -> Vec<CardId> {
    let pool = match age {
        1 => ["Stockade", "Barracks", "Guard Tower"],
        2 => ["Walls", "Stables", "Archery Range"],
        _ => ["Fortifications", "Arsenal", "Siege Workshop"],
    };
    pool[..n].iter().map(|k| cid(k, age)).collect()
}

/// Plays one step: the given actions, every other acting player discards.
fn step(g: &mut CivDraft, acting: &[(PlayerId, Action)]) {
    let joint: Vec<(PlayerId, Action)> = g
        .to_act()
        .into_iter()
        .map(|p| match acting.iter().find(|(q, _)| *q == p) {
            Some(&(_, a)) => (p, a),
            None => (
                p,
                Action::Discard {
                    card: g.players[p].hand[0],
                },
            ),
        })
        .collect();
    g.apply(&joint).expect("legal step");
}

const EPHESUS: &str = "Temple of Artemis";
const OLYMPIA: &str = "Statue of Zeus";
const RHODES: &str = "Colossus of Rhodes";
const GIZA: &str = "Pyramids of Giza";
const BABYLON: &str = "Hanging Gardens of Babylon";
const HALICARNASSUS: &str = "Mausoleum of Halicarnassus";
const ALEXANDRIA: &str = "Lighthouse of Alexandria";

// --- Trading ------------------------------------------------------------------

#[test]
fn trade_cost_with_both_neighbours_and_choice_resources() {
    let stables = cid("Stables", 2); // wood + clay + ore
    let mut g = game(
        [(EPHESUS, 0), (OLYMPIA, 0), (RHODES, 0)],
        2,
        [vec![stables, cid("Loom", 2)], filler(2, 2), filler(2, 2)],
    );
    g.players[0].coins = 10;
    g.players[1].built = vec![cid("Clay Pit", 1)]; // clay or ore
    let cost = &civ_draft::data::card(stables).cost;
    // Wood from the left board, clay from the left Clay Pit, ore from the right board.
    assert_eq!(payment_options(&g, 0, cost), vec![(4, 2)]);

    // West Trading Post: raw materials from the left cost 1.
    g.players[0].built = vec![cid("West Trading Post", 1)];
    assert_eq!(payment_options(&g, 0, cost), vec![(2, 2)]);
    // East Trading Post: raw materials from the right cost 1 too.
    g.players[0].built.push(cid("East Trading Post", 1));
    assert_eq!(payment_options(&g, 0, cost), vec![(2, 1)]);

    // Own choice cards cover two of the three resources; the last one can
    // come from either side (Pareto options).
    g.players[0].built = vec![cid("Tree Farm", 1), cid("Caravansery", 2)];
    assert_eq!(payment_options(&g, 0, cost), vec![(0, 2), (2, 0)]);

    // Not enough coins: no option, so no paid Build action.
    g.players[0].built.clear();
    g.players[0].coins = 5;
    assert!(payment_options(&g, 0, cost).is_empty());
    assert!(!g
        .legal_actions(0)
        .iter()
        .any(|a| matches!(a, Action::Build { card, .. } if *card == stables)));

    // Paying sends the coins to the neighbours.
    g.players[0].coins = 10;
    step(
        &mut g,
        &[(
            0,
            Action::Build {
                card: stables,
                payment: Payment::Trade { left: 4, right: 2 },
            },
        )],
    );
    assert_eq!(g.players[0].coins, 4);
    assert_eq!(g.players[1].coins, 3 + 3 + 4); // discard + trade
    assert_eq!(g.players[2].coins, 3 + 3 + 2);
}

#[test]
fn choice_resources_of_commercial_cards_cannot_be_bought() {
    let g = {
        let mut g = game(
            [(EPHESUS, 0), (OLYMPIA, 0), (RHODES, 0)],
            1,
            [filler(1, 2), filler(1, 2), filler(1, 2)],
        );
        g.players[1].built = vec![cid("Caravansery", 2)];
        g
    };
    // Guard Tower needs clay: only the left Caravansery could give it.
    let cost = &civ_draft::data::card(cid("Guard Tower", 1)).cost;
    assert!(payment_options(&g, 0, cost).is_empty());
}

#[test]
fn marketplace_discounts_manufactured_goods_on_both_sides() {
    let mut g = game(
        [(GIZA, 0), (HALICARNASSUS, 0), (EPHESUS, 0)],
        1,
        [filler(1, 2), filler(1, 2), filler(1, 2)],
    );
    let lodge = &civ_draft::data::card(cid("Lodge", 3)).cost; // 2 clay + loom + papyrus
    g.players[0].built = vec![cid("Brickyard", 2)];
    assert!(
        payment_options(&g, 0, lodge).is_empty(),
        "4 coins needed, 3 owned"
    );
    g.players[0].coins = 4;
    assert_eq!(payment_options(&g, 0, lodge), vec![(2, 2)]);
    g.players[0].built.push(cid("Marketplace", 1));
    assert_eq!(payment_options(&g, 0, lodge), vec![(1, 1)]);
}

#[test]
fn coin_costs_must_be_affordable() {
    let mut g = game(
        [(EPHESUS, 0), (OLYMPIA, 0), (RHODES, 0)],
        1,
        [filler(1, 2), filler(1, 2), filler(1, 2)],
    );
    let timber_yard = &civ_draft::data::card(cid("Timber Yard", 1)).cost;
    assert_eq!(payment_options(&g, 0, timber_yard), vec![(0, 0)]);
    g.players[0].coins = 0;
    assert!(payment_options(&g, 0, timber_yard).is_empty());
}

// --- Bundle production (synthetic cards, not in cards.json) ----------------------

/// A synthetic brown card with the given `produce` options (a JSON array of
/// bundles), built in the test only.
fn bundle_card(options: &str, tradeable: bool) -> CardDef {
    let tradeable = if tradeable {
        ""
    } else {
        r#", "tradeable": false"#
    };
    let json = format!(
        r#"{{"id": 900, "key": "Synthetic", "age": 1, "min_players": [3], "category": "raw",
            "cost": {{}}, "chain_to": [], "effects": [{{"type": "produce", "options": {options}{tradeable}}}]}}"#
    );
    serde_json::from_str(&json).expect("synthetic card")
}

fn cost(json: &str) -> Cost {
    serde_json::from_str(json).expect("cost")
}

/// 2 wood AND 1 stone.
const AND_BUNDLE: &str = r#"[{"wood": 2, "stone": 1}]"#;
/// 2 wood OR (1 clay AND 1 ore).
const OR_BUNDLES: &str = r#"[{"wood": 2}, {"clay": 1, "ore": 1}]"#;

/// Three boards without wood, clay or stone: player 0 Halicarnassus (loom),
/// left neighbour Alexandria (glass), right neighbour Rhodes (ore).
fn bundle_game(coins: i32) -> CivDraft {
    let mut g = game(
        [(HALICARNASSUS, 0), (ALEXANDRIA, 0), (RHODES, 0)],
        1,
        [filler(1, 2), filler(1, 2), filler(1, 2)],
    );
    g.players[0].coins = coins;
    g
}

/// Payment options of player 0 when every player also owns the synthetic
/// cards `extra[seat]`.
fn pay_with(g: &CivDraft, extra: [&[CardDef]; 3], cost: &Cost) -> Vec<(u8, u8)> {
    let mut own = production(g, 0, false);
    for e in extra[0].iter().flat_map(|c| &c.effects) {
        own.add_effect(e, false);
    }
    payment_options_with(g.players[0].coins, cost, &own, || {
        let mut n = Neighbours {
            left: production(g, 1, true),
            right: production(g, 2, true),
            prices: [prices(g, 0, Side::Left), prices(g, 0, Side::Right)],
        };
        for e in extra[1].iter().flat_map(|c| &c.effects) {
            n.left.add_effect(e, true);
        }
        for e in extra[2].iter().flat_map(|c| &c.effects) {
            n.right.add_effect(e, true);
        }
        n
    })
}

#[test]
fn and_bundle_is_fixed_production() {
    let g = bundle_game(10);
    let and = [bundle_card(AND_BUNDLE, true)];
    let mut own = production(&g, 0, false);
    for e in &and[0].effects {
        own.add_effect(e, false);
    }
    assert!(own.choices.is_empty());
    assert_eq!(own.fixed[res::WOOD as usize], 2);
    assert_eq!(own.fixed[res::STONE as usize], 1);
    assert_eq!(own.fixed[res::LOOM as usize], 1, "the board's own resource");

    // Own production covers both resources at once.
    assert_eq!(
        pay_with(&g, [&and, &[], &[]], &cost(r#"{"wood": 2, "stone": 1}"#)),
        vec![(0, 0)]
    );
    // A third wood is missing and nobody sells wood.
    assert!(pay_with(&g, [&and, &[], &[]], &cost(r#"{"wood": 3}"#)).is_empty());
    // The right neighbour's Lumber Yard sells it.
    let mut g2 = bundle_game(10);
    g2.players[2].built = vec![cid("Lumber Yard", 1)];
    assert_eq!(
        pay_with(&g2, [&and, &[], &[]], &cost(r#"{"wood": 3, "stone": 1}"#)),
        vec![(0, 2)]
    );
}

#[test]
fn and_bundle_of_a_neighbour_can_be_bought_in_part() {
    let and = [bundle_card(AND_BUNDLE, true)];
    let g = bundle_game(10);
    // All of it, or only some of its units.
    assert_eq!(
        pay_with(&g, [&[], &and, &[]], &cost(r#"{"wood": 2, "stone": 1}"#)),
        vec![(6, 0)]
    );
    assert_eq!(
        pay_with(&g, [&[], &and, &[]], &cost(r#"{"wood": 1, "stone": 1}"#)),
        vec![(4, 0)]
    );
    // Not more than the bundle.
    assert!(pay_with(&g, [&[], &and, &[]], &cost(r#"{"stone": 2}"#)).is_empty());
    // 5 coins are not enough for 3 units.
    let poor = bundle_game(5);
    assert!(pay_with(&poor, [&[], &and, &[]], &cost(r#"{"wood": 2, "stone": 1}"#)).is_empty());

    // With one more wood on the right, the wood can be split between sides.
    let mut g = bundle_game(10);
    g.players[2].built = vec![cid("Lumber Yard", 1)];
    assert_eq!(
        pay_with(&g, [&[], &and, &[]], &cost(r#"{"wood": 2}"#)),
        vec![(2, 2), (4, 0)]
    );
    // West Trading Post: raw materials from the left cost 1.
    g.players[0].built = vec![cid("West Trading Post", 1)];
    assert_eq!(
        pay_with(&g, [&[], &and, &[]], &cost(r#"{"wood": 2, "stone": 1}"#)),
        vec![(2, 2), (3, 0)]
    );
}

#[test]
fn or_bundles_give_one_bundle_per_turn() {
    let or = [bundle_card(OR_BUNDLES, true)];
    let mut own = production(&bundle_game(10), 0, false);
    for e in &or[0].effects {
        own.add_effect(e, false);
    }
    assert_eq!(own.choices.len(), 1);
    assert_eq!(own.choices[0].len(), 2);
    assert_eq!(own.fixed[res::WOOD as usize], 0);

    let g = bundle_game(0);
    // Either bundle alone is free.
    assert_eq!(
        pay_with(&g, [&or, &[], &[]], &cost(r#"{"wood": 2}"#)),
        vec![(0, 0)]
    );
    assert_eq!(
        pay_with(&g, [&or, &[], &[]], &cost(r#"{"clay": 1, "ore": 1}"#)),
        vec![(0, 0)]
    );
    // Not both, and without coins nothing can be bought.
    assert!(pay_with(&g, [&or, &[], &[]], &cost(r#"{"wood": 1, "clay": 1}"#)).is_empty());

    // Own wood bundle; clay from the left copy, ore from the left copy or
    // from the right board (ore).
    let g = bundle_game(10);
    assert_eq!(
        pay_with(
            &g,
            [&or, &or, &[]],
            &cost(r#"{"wood": 2, "clay": 1, "ore": 1}"#)
        ),
        vec![(2, 2), (4, 0)]
    );
}

#[test]
fn or_bundles_of_a_neighbour_can_be_bought_from_one_bundle() {
    let or = [bundle_card(OR_BUNDLES, true)];
    let g = bundle_game(10);
    assert_eq!(
        pay_with(&g, [&[], &or, &[]], &cost(r#"{"wood": 1}"#)),
        vec![(2, 0)]
    );
    assert_eq!(
        pay_with(&g, [&[], &or, &[]], &cost(r#"{"wood": 2}"#)),
        vec![(4, 0)]
    );
    assert_eq!(
        pay_with(&g, [&[], &or, &[]], &cost(r#"{"clay": 1}"#)),
        vec![(2, 0)]
    );
    // Wood and clay are in different bundles: only one of them is sold.
    assert!(pay_with(&g, [&[], &or, &[]], &cost(r#"{"wood": 1, "clay": 1}"#)).is_empty());
    // Clay and ore come from the same bundle, or the ore from the right board.
    assert_eq!(
        pay_with(&g, [&[], &or, &[]], &cost(r#"{"clay": 1, "ore": 1}"#)),
        vec![(2, 2), (4, 0)]
    );
    // A copy on each side sells one bundle each.
    assert_eq!(
        pay_with(&g, [&[], &or, &or], &cost(r#"{"wood": 2, "clay": 1}"#)),
        vec![(2, 4), (4, 2)]
    );
}

#[test]
fn non_tradeable_bundles_serve_only_their_owner() {
    let g = bundle_game(10);
    let and = [bundle_card(AND_BUNDLE, false)];
    let or = [bundle_card(OR_BUNDLES, false)];
    let wood_stone = cost(r#"{"wood": 2, "stone": 1}"#);
    assert_eq!(pay_with(&g, [&and, &[], &[]], &wood_stone), vec![(0, 0)]);
    assert!(pay_with(&g, [&[], &and, &and], &wood_stone).is_empty());
    let wood = cost(r#"{"wood": 1}"#);
    assert_eq!(pay_with(&g, [&or, &[], &[]], &wood), vec![(0, 0)]);
    assert!(pay_with(&g, [&[], &or, &or], &wood).is_empty());
    // Tradeable production next to it is still sold.
    let tradeable = [bundle_card(OR_BUNDLES, true)];
    let both: Vec<CardDef> = or.iter().chain(&tradeable).cloned().collect();
    assert_eq!(pay_with(&g, [&[], &both, &[]], &wood), vec![(2, 0)]);
}

// --- Chains and duplicates -------------------------------------------------------

#[test]
fn chain_builds_for_free() {
    let temple = cid("Temple", 2); // wood + clay + glass, chained from Altar
    let mut g = game(
        [(EPHESUS, 0), (OLYMPIA, 0), (RHODES, 0)],
        2,
        [vec![temple, cid("Loom", 2)], filler(2, 2), filler(2, 2)],
    );
    g.players[0].coins = 0;
    let legal = g.legal_actions(0);
    let chain = Action::Build {
        card: temple,
        payment: Payment::Chain,
    };
    assert!(!legal.contains(&chain), "no Altar yet");
    g.players[0].built = vec![cid("Altar", 1)];
    let legal = g.legal_actions(0);
    assert!(legal.contains(&chain));
    step(&mut g, &[(0, chain)]);
    assert!(g.players[0].built.contains(&temple));
    assert_eq!(g.players[0].coins, 0);
}

#[test]
fn identical_structures_cannot_be_built_twice() {
    let loom2 = cid("Loom", 2);
    let mut g = game(
        [(EPHESUS, 0), (OLYMPIA, 0), (RHODES, 0)],
        2,
        [vec![loom2, cid("Walls", 2)], filler(2, 2), filler(2, 2)],
    );
    assert!(g
        .legal_actions(0)
        .iter()
        .any(|a| matches!(a, Action::Build { card, .. } if *card == loom2)));
    g.players[0].built = vec![cid("Loom", 1)];
    assert!(!g
        .legal_actions(0)
        .iter()
        .any(|a| matches!(a, Action::Build { card, .. } if *card == loom2)));
    assert!(g
        .legal_actions(0)
        .contains(&Action::Discard { card: loom2 }));
}

// --- Commercial coins ---------------------------------------------------------------

#[test]
fn vineyard_counts_brown_cards_of_self_and_neighbours_played_this_turn() {
    let vineyard = cid("Vineyard", 2);
    let sawmill = cid("Sawmill", 2);
    let mut g = game(
        [(EPHESUS, 0), (OLYMPIA, 0), (RHODES, 0)],
        2,
        [
            vec![vineyard, cid("Walls", 2)],
            vec![sawmill, cid("Walls", 2)],
            filler(2, 2),
        ],
    );
    g.players[0].built = vec![cid("Lumber Yard", 1)];
    g.players[1].built = vec![cid("Ore Vein", 1), cid("Clay Pool", 1)];
    step(
        &mut g,
        &[
            (
                0,
                Action::Build {
                    card: vineyard,
                    payment: Payment::Trade { left: 0, right: 0 },
                },
            ),
            (
                1,
                Action::Build {
                    card: sawmill,
                    payment: Payment::Trade { left: 0, right: 0 },
                },
            ),
        ],
    );
    assert_eq!(g.players[0].coins, 3 + 4); // own 1 + left 2 + Sawmill played this turn
    assert_eq!(g.players[1].coins, 3 - 1);
}

// --- Military ----------------------------------------------------------------------

#[test]
fn military_conflicts_at_the_end_of_each_age() {
    let mut g = game(
        [(EPHESUS, 0), (OLYMPIA, 0), (RHODES, 0)],
        1,
        [filler(1, 2), filler(1, 2), filler(1, 2)],
    );
    g.players[0].built = vec![cid("Stockade", 1), cid("Barracks", 1)];
    g.players[1].built = vec![cid("Guard Tower", 1)];
    g.players[2].built = vec![cid("Guard Tower", 1)];
    step(&mut g, &[]); // everyone discards, the age ends
    assert_eq!(g.age, 2);
    assert_eq!(
        (g.players[0].military_victories, g.players[0].defeats),
        (2, 0)
    );
    assert_eq!(
        (g.players[1].military_victories, g.players[1].defeats),
        (0, 1)
    );
    assert_eq!(
        (g.players[2].military_victories, g.players[2].defeats),
        (0, 1)
    );

    let mut g = game(
        [(EPHESUS, 0), (OLYMPIA, 0), (RHODES, 1)],
        3,
        [filler(3, 2), filler(3, 2), filler(3, 2)],
    );
    g.players[0].built = vec![cid("Walls", 2)];
    g.players[2].stages_built = 1; // Rhodes B stage 1: one shield
    assert_eq!(g.shields(2), 1);
    step(&mut g, &[]);
    assert_eq!(g.phase, Phase::Over);
    assert_eq!(
        (g.players[0].military_victories, g.players[0].defeats),
        (10, 0)
    );
    assert_eq!(
        (g.players[1].military_victories, g.players[1].defeats),
        (0, 2)
    );
    assert_eq!(
        (g.players[2].military_victories, g.players[2].defeats),
        (5, 1)
    );
    let military: Vec<i32> = g.score_breakdown().iter().map(|s| s.military).collect();
    assert_eq!(military, vec![10, -2, 4]);
}

// --- Science -----------------------------------------------------------------------

#[test]
fn science_scoring_with_wild_symbols() {
    assert_eq!(science_points([1, 1, 1], 0), 10);
    assert_eq!(science_points([2, 1, 0], 0), 5);
    assert_eq!(science_points([1, 1, 0], 1), 10);
    assert_eq!(science_points([3, 3, 2], 1), 48); // complete the third set
    assert_eq!(science_points([0, 0, 0], 2), 4); // two of a kind beats a pair of singles
    assert_eq!(science_points([4, 0, 0], 2), 36); // 6 compasses beat 4+1+1 (16+1+1+7)

    let mut g = game(
        [(EPHESUS, 0), (OLYMPIA, 0), (RHODES, 0)],
        3,
        [filler(3, 2), filler(3, 2), filler(3, 2)],
    );
    g.players[0].built = vec![
        cid("Apothecary", 1),
        cid("Workshop", 1),
        cid("Scriptorium", 1),
        cid("Library", 2),
        cid("Scientists Guild", 3),
    ];
    // compass 1, gear 1, tablet 2, plus a wild symbol: 1/1/3 (1+1+9+7) beats 2/1/2 (4+1+4+7).
    assert_eq!(g.score_breakdown()[0].science, 18);
}

// --- Wonder powers -------------------------------------------------------------------

#[test]
fn olympia_a_builds_one_card_for_free_each_age() {
    let baths = cid("Baths", 1);
    let mut g = game(
        [(OLYMPIA, 0), (EPHESUS, 0), (RHODES, 0)],
        1,
        [
            vec![baths, cid("Altar", 1), cid("Theatre", 1)],
            filler(1, 3),
            filler(1, 3),
        ],
    );
    g.players[0].stages_built = 2;
    g.players[0].coins = 0;
    let free = Action::Build {
        card: baths,
        payment: Payment::FreeBuild,
    };
    assert!(g.legal_actions(0).contains(&free));
    step(&mut g, &[(0, free)]);
    assert!(g.players[0].built.contains(&baths));
    assert!(!g.free_build_available(0));
    assert!(!g.legal_actions(0).iter().any(|a| matches!(
        a,
        Action::Build {
            payment: Payment::FreeBuild,
            ..
        }
    )));
    // Available again in the next age.
    g.age = 2;
    assert!(g.free_build_available(0));
}

#[test]
fn olympia_b_trades_raw_materials_for_one_coin() {
    let mut g = game(
        [(OLYMPIA, 1), (GIZA, 0), (HALICARNASSUS, 0)],
        1,
        [filler(1, 2), filler(1, 2), filler(1, 2)],
    );
    let baths = &civ_draft::data::card(cid("Baths", 1)).cost; // stone
    let apothecary = &civ_draft::data::card(cid("Apothecary", 1)).cost; // loom
    assert_eq!(payment_options(&g, 0, baths), vec![(2, 0)]);
    g.players[0].stages_built = 1;
    assert_eq!(payment_options(&g, 0, baths), vec![(1, 0)]);
    assert_eq!(
        payment_options(&g, 0, apothecary),
        vec![(0, 2)],
        "goods are not discounted"
    );
}

#[test]
fn olympia_b_copies_the_best_neighbour_guild() {
    let mut g = game(
        [(OLYMPIA, 1), (EPHESUS, 0), (RHODES, 0)],
        3,
        [filler(3, 2), filler(3, 2), filler(3, 2)],
    );
    g.players[1].built = vec![
        cid("Spies Guild", 3),
        cid("Stockade", 1),
        cid("Workers Guild", 3),
    ];
    g.players[2].built = vec![cid("Barracks", 1), cid("Guard Tower", 1)];
    assert_eq!(g.score_breakdown()[0].guilds, 0);
    g.players[0].stages_built = 3;
    // Spies Guild: 1 per red card of the neighbours (1 + 2); Workers Guild: 0.
    assert_eq!(g.score_breakdown()[0].guilds, 3);
    assert_eq!(score_with(&g, 0, None).guilds, 0);
}

#[test]
fn halicarnassus_builds_from_the_discard_pile() {
    let palace = cid("Palace", 3);
    let mut g = game(
        [(HALICARNASSUS, 0), (EPHESUS, 0), (GIZA, 0)],
        1,
        [
            vec![cid("Altar", 1), cid("Theatre", 1), cid("Baths", 1)],
            filler(1, 3), // discards Stockade
            vec![
                cid("Barracks", 1),
                cid("Stockade", 1),
                cid("Guard Tower", 1),
            ],
        ],
    );
    g.players[0].stages_built = 1;
    g.players[0].built = vec![cid("Foundry", 2), cid("Ore Vein", 1)]; // stage 2 costs 3 ore
    g.discard = vec![palace, cid("Lumber Yard", 1)];
    let stage = Action::Wonder {
        card: cid("Altar", 1),
        left: 0,
        right: 0,
    };
    assert!(g.legal_actions(0).contains(&stage));
    step(&mut g, &[(0, stage)]);
    assert_eq!(g.phase, Phase::DiscardBuild);
    assert_eq!(g.to_act(), vec![0]);
    let legal = g.legal_actions(0);
    assert_eq!(
        legal.len(),
        4,
        "two old discards and the two from this turn"
    );
    assert!(g.legal_actions(1).is_empty());
    // The pile is visible to the builder only.
    assert!(g.view(0).discard.is_some());
    assert!(g.view(1).discard.is_none());
    let coins = g.players[0].coins;
    g.apply(&[(0, Action::BuildFromDiscard { card: palace })])
        .unwrap();
    assert!(g.players[0].built.contains(&palace));
    assert!(!g.discard.contains(&palace));
    assert_eq!(g.players[0].coins, coins, "free");
    assert_eq!(g.phase, Phase::Draft);
}

#[test]
fn babylon_b_plays_the_seventh_card() {
    let stone_pit = cid("Stone Pit", 1);
    let mut g = game(
        [(BABYLON, 1), (EPHESUS, 0), (GIZA, 0)],
        1,
        [
            vec![cid("Lumber Yard", 1), stone_pit],
            filler(1, 2),
            filler(1, 2),
        ],
    );
    g.players[0].stages_built = 2;
    step(
        &mut g,
        &[(
            0,
            Action::Build {
                card: cid("Lumber Yard", 1),
                payment: Payment::Trade { left: 0, right: 0 },
            },
        )],
    );
    assert_eq!(g.phase, Phase::SeventhCard);
    assert_eq!(g.to_act(), vec![0]);
    let play = Action::Build {
        card: stone_pit,
        payment: Payment::Trade { left: 0, right: 0 },
    };
    assert!(g.legal_actions(0).contains(&play));
    g.apply(&[(0, play)]).unwrap();
    assert!(g.players[0].built.contains(&stone_pit));
    assert_eq!(
        g.discard.len(),
        4,
        "two discards plus the other players' 7th cards"
    );
    assert_eq!(g.age, 2);

    // Without the power the 7th card is discarded.
    let mut g = game(
        [(BABYLON, 1), (EPHESUS, 0), (GIZA, 0)],
        1,
        [
            vec![cid("Lumber Yard", 1), stone_pit],
            filler(1, 2),
            filler(1, 2),
        ],
    );
    g.players[0].stages_built = 1;
    step(&mut g, &[]);
    assert_eq!(g.age, 2);
    assert!(g.discard.contains(&stone_pit));
}

#[test]
fn babylon_a_gives_a_science_symbol_of_choice() {
    let mut g = game(
        [(BABYLON, 0), (EPHESUS, 0), (GIZA, 0)],
        3,
        [filler(3, 2), filler(3, 2), filler(3, 2)],
    );
    g.players[0].built = vec![cid("Apothecary", 1), cid("Workshop", 1)];
    g.players[0].stages_built = 1;
    assert_eq!(g.score_breakdown()[0].science, 2);
    g.players[0].stages_built = 2;
    assert_eq!(g.score_breakdown()[0].science, 10);
}

#[test]
fn alexandria_stage_produces_any_raw_material() {
    let mut g = game(
        [(ALEXANDRIA, 0), (EPHESUS, 0), (HALICARNASSUS, 0)],
        1,
        [filler(1, 2), filler(1, 2), filler(1, 2)],
    );
    let baths = &civ_draft::data::card(cid("Baths", 1)).cost;
    assert!(payment_options(&g, 0, baths).is_empty());
    g.players[0].stages_built = 2;
    assert_eq!(payment_options(&g, 0, baths), vec![(0, 0)]);
}

#[test]
fn ephesus_stage_gives_coins() {
    let mut g = game(
        [(EPHESUS, 0), (OLYMPIA, 0), (RHODES, 0)],
        2,
        [
            vec![cid("Walls", 2), cid("Loom", 2)],
            filler(2, 2),
            filler(2, 2),
        ],
    );
    g.players[0].stages_built = 1;
    g.players[0].built = vec![cid("Sawmill", 2)]; // stage 2 costs 2 wood
    step(
        &mut g,
        &[(
            0,
            Action::Wonder {
                card: cid("Walls", 2),
                left: 0,
                right: 0,
            },
        )],
    );
    assert_eq!(g.players[0].stages_built, 2);
    assert_eq!(g.players[0].coins, 3 + 9);
}

#[test]
fn final_score_breakdown() {
    let mut g = game(
        [(GIZA, 0), (EPHESUS, 0), (RHODES, 0)],
        3,
        [filler(3, 2), filler(3, 2), filler(3, 2)],
    );
    g.players[0].coins = 10; // 3 points
    g.players[0].stages_built = 3; // 3 + 5 + 7
    g.players[0].built = vec![
        cid("Palace", 3),     // 8
        cid("Lighthouse", 3), // 1 per yellow: Lighthouse + Tavern = 2
        cid("Tavern", 1),
        cid("Builders Guild", 3), // 3 own stages
        cid("Lumber Yard", 1),
    ];
    let s = g.score_breakdown()[0];
    assert_eq!(s.treasury, 3);
    assert_eq!(s.wonder, 15);
    assert_eq!(s.civilian, 8);
    assert_eq!(s.commercial, 2);
    assert_eq!(s.guilds, 3);
    assert_eq!(s.total, 31);
}
