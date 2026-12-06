//! Mark slots (`mark_value`), equipment numbers and unlock conditions, the
//! progress track and the helper card state of the view.

mod common;

use common::{act, at, bare, mission, plain, wire, with_cards};
use engine::{Agent, Game, Rng};
use wire_coop::knowledge::{Knowledge, SlotKnowledge};
use wire_coop::{
    Action, CardSide, Config, CutCondition, DeductionAgent, EquipmentSet, Event, HelperCard,
    MarkValue, MissionSet, Outcome, SlotState, Unlock, UnlockProgress, WireCoop, WireError,
};

// ---------------------------------------------------------------------------
// Mark slots
// ---------------------------------------------------------------------------

/// Seats 0 and 1 hold two stands each: s0 [1], s1 [2], s2 [3], s3 [1, 2, 3].
fn marks_game(extra_rules: &str) -> WireCoop {
    let mut cfg = mission(
        r#"{"number:1": 2, "number:2": 2, "number:3": 2}"#,
        &format!(r#""rules": {{{extra_rules}"helpers": false}}"#),
    );
    cfg.mission.rules.helpers = false;
    WireCoop::new_with_deal(
        &cfg,
        2,
        &[
            vec!["number:1"],
            vec!["number:2"],
            vec!["number:3"],
            vec!["number:1", "number:2", "number:3"],
        ],
    )
    .unwrap()
}

#[test]
fn a_mark_stays_in_its_slot_after_the_wire_is_cut() {
    let mut g = marks_game("");
    // Both seats mark their first wire: 1 (seat 0) and 2 (seat 1).
    act(&mut g, 0, Action::Mark { own: at(0, 0) }).unwrap();
    act(&mut g, 1, Action::Mark { own: at(1, 0) }).unwrap();
    assert!(!g.marking);
    let n1 = wire(&g, "number:1");
    let n2 = wire(&g, "number:2");
    let mark = g.stands[0][0].mark.expect("the setup mark is in its slot");
    assert_eq!((mark.value, mark.exact), (n1, true));
    // Seat 0 cuts the pair of 1s: its own marked wire and the hidden 1 on s3.
    act(
        &mut g,
        0,
        Action::Guess {
            target: at(3, 0),
            own: at(0, 0),
        },
    )
    .unwrap();
    assert_eq!(g.stands[0][0].state, SlotState::Cut);
    assert_eq!(g.stands[3][0].state, SlotState::Cut);
    // The token on the cut wire stays, and is not returned to the pool.
    assert_eq!(g.stands[0][0].mark.map(|m| m.value), Some(n1));
    assert_eq!(g.tokens_left[n1], 1);
    // Everybody, the owner too, sees it on the cut wire.
    for p in 0..2 {
        let s = g.view(p).stands[0][0];
        assert_eq!(s.state, SlotState::Cut);
        assert_eq!(s.mark.map(|m| m.value), Some(n1), "seat {p}");
    }
    // A mark on a wire of the other seat that is cut later persists as well.
    let s = g.view(0).stands[1][0];
    assert_eq!(s.mark.map(|m| m.value), Some(n2));
}

#[test]
fn the_owner_sees_the_marks_on_their_own_wires() {
    let mut g = marks_game("");
    act(&mut g, 0, Action::Mark { own: at(2, 0) }).unwrap();
    let n3 = wire(&g, "number:3");
    let owner = g.view(0).stands[2][0];
    assert_eq!(owner.wire, Some(n3));
    assert_eq!(owner.mark.map(|m| m.value), Some(n3));
    let other = g.view(1).stands[2][0];
    assert_eq!(other.wire, Some(n3));
    assert_eq!(other.mark.map(|m| m.value), Some(n3));
    // Unmarked wires of the other seat have no mark.
    assert_eq!(g.view(1).stands[0][0].mark, None);
}

#[test]
fn exact_is_the_default_and_marks_show_the_wire() {
    let g = marks_game("");
    assert_eq!(g.rules.mark_value, MarkValue::Exact);
    assert_eq!(MarkValue::default(), MarkValue::Exact);
    // Under `exact` the other marking actions do not exist.
    let n1 = wire(&g, "number:1");
    let legal = g.legal_actions(0);
    assert!(!legal.is_empty());
    assert!(legal.iter().all(|a| matches!(a, Action::Mark { .. })));
    let mut g = g;
    let n2 = wire(&g, "number:2");
    assert!(matches!(
        act(
            &mut g,
            0,
            Action::MarkAs {
                own: at(0, 0),
                shown: n2
            }
        ),
        Err(WireError::Illegal(_))
    ));
    assert_eq!(g.stands[0][0].mark, None);
    assert_eq!(g.tokens_left[n1], 2);
}

#[test]
fn the_mark_value_rule_loads_from_json() {
    let set = MissionSet::from_json(
        r#"{"missions": [
            {"id": "a", "players": {"min": 2, "max": 4}, "wires": {"number": 1},
             "rules": {"mark_value": "adjacent"}},
            {"id": "b", "players": {"min": 2, "max": 4}, "wires": {"number": 1}}
        ]}"#,
    )
    .unwrap();
    assert_eq!(set.missions[0].rules.mark_value, MarkValue::Adjacent);
    assert_eq!(set.missions[1].rules.mark_value, MarkValue::Exact);
    // The round trip keeps the rule; the default stays out of the file.
    let json = serde_json::to_string(&set).unwrap();
    assert_eq!(MissionSet::from_json(&json).unwrap(), set);
    assert!(MissionSet::from_json(
        r#"{"missions": [{"id": "a", "players": {"min": 2, "max": 4},
                "wires": {"number": 1}, "rules": {"mark_value": "wild"}}]}"#
    )
    .is_err());
}

#[test]
fn adjacent_marks_may_show_a_value_one_off() {
    let mut g = marks_game(r#""mark_value": "adjacent", "#);
    let (n1, n2, n3) = (
        wire(&g, "number:1"),
        wire(&g, "number:2"),
        wire(&g, "number:3"),
    );
    // Seat 0, wire 1 at (0, 0): shows 1 or 2 (there is no 0).
    let legal = g.legal_actions(0);
    let shown_on = |at_: wire_coop::SlotRef| -> Vec<usize> {
        legal
            .iter()
            .filter_map(|a| match *a {
                Action::Mark { own } if own == at_ => Some(g.stands[own.stand][own.slot].wire),
                Action::MarkAs { own, shown } if own == at_ => Some(shown),
                _ => None,
            })
            .collect()
    };
    let mut on_one = shown_on(at(0, 0));
    on_one.sort_unstable();
    assert_eq!(on_one, vec![n1, n2]);
    // Seat 0, wire 3 at (2, 0): shows 3 or 2 (there is no 4).
    let mut on_three = shown_on(at(2, 0));
    on_three.sort_unstable();
    assert_eq!(on_three, vec![n2, n3]);
    // Three steps away or the wire's own value through `MarkAs` are illegal.
    assert!(matches!(
        act(
            &mut g,
            0,
            Action::MarkAs {
                own: at(0, 0),
                shown: n3
            }
        ),
        Err(WireError::Illegal(_))
    ));
    assert!(matches!(
        act(
            &mut g,
            0,
            Action::MarkAs {
                own: at(0, 0),
                shown: n1
            }
        ),
        Err(WireError::Illegal(_))
    ));
    // A wire in the middle of the range offers all three values.
    act(&mut g, 0, Action::Mark { own: at(0, 0) }).unwrap();
    let on_two = g
        .legal_actions(1)
        .into_iter()
        .filter(
            |a| matches!(a, Action::Mark { own } | Action::MarkAs { own, .. } if *own == at(1, 0)),
        )
        .count();
    assert_eq!(on_two, 3);
}

#[test]
fn an_adjacent_mark_is_stored_apart_from_the_wire() {
    let mut g = marks_game(r#""mark_value": "adjacent", "#);
    let (n1, n2, n3) = (
        wire(&g, "number:1"),
        wire(&g, "number:2"),
        wire(&g, "number:3"),
    );
    // Seat 0 marks its 1 truthfully, seat 1 marks its 2 as a 3.
    act(&mut g, 0, Action::Mark { own: at(0, 0) }).unwrap();
    act(
        &mut g,
        1,
        Action::MarkAs {
            own: at(1, 0),
            shown: n3,
        },
    )
    .unwrap();
    let lie = g.stands[1][0];
    assert_eq!(lie.wire, n2);
    assert_eq!(lie.state, SlotState::Marked);
    let mark = lie.mark.unwrap();
    assert_eq!((mark.value, mark.exact), (n3, false));
    // The token came from the pool of the shown value.
    assert_eq!(g.tokens_left[n3], 1);
    assert_eq!(g.tokens_left[n2], 2);
    // Under `adjacent` even a truthful setup mark is not known to be true.
    let truth = g.stands[0][0].mark.unwrap();
    assert_eq!((truth.value, truth.exact), (n1, false));
    assert!(matches!(
        g.log[1],
        Event::Mark { actor: 1, wire: w, .. } if w == n3
    ));
    // The owner sees the real wire and the shown value; the others see only
    // the token.
    let own_view = g.view(1).stands[1][0];
    assert_eq!(own_view.wire, Some(n2));
    assert_eq!(own_view.mark.map(|m| m.value), Some(n3));
    let other_view = g.view(0).stands[1][0];
    assert_eq!(other_view.wire, None);
    assert_eq!(other_view.state, SlotState::Marked);
    assert_eq!(other_view.mark.map(|m| m.value), Some(n3));
}

#[test]
fn a_false_mark_keeps_its_value_after_the_wire_is_cut() {
    // s0 [1], s1 [2], s2 [2], s3 [1, 3, 3]: seat 0 holds a 1 and a 2.
    let mut cfg = mission(
        r#"{"number:1": 2, "number:2": 2, "number:3": 2}"#,
        r#""rules": {"mark_value": "adjacent", "helpers": false}"#,
    );
    cfg.mission.rules.helpers = false;
    let mut g = WireCoop::new_with_deal(
        &cfg,
        2,
        &[
            vec!["number:1"],
            vec!["number:2"],
            vec!["number:2"],
            vec!["number:1", "number:3", "number:3"],
        ],
    )
    .unwrap();
    let (n2, n3) = (wire(&g, "number:2"), wire(&g, "number:3"));
    act(&mut g, 0, Action::Mark { own: at(0, 0) }).unwrap();
    act(
        &mut g,
        1,
        Action::MarkAs {
            own: at(1, 0),
            shown: n3,
        },
    )
    .unwrap();
    // Seat 0 names its 2 and cuts the falsely marked 2.
    act(
        &mut g,
        0,
        Action::Guess {
            target: at(1, 0),
            own: at(2, 0),
        },
    )
    .unwrap();
    let s = g.stands[1][0];
    assert_eq!((s.state, s.wire), (SlotState::Cut, n2));
    let m = s.mark.unwrap();
    assert_eq!((m.value, m.exact), (n3, false), "the token still shows 3");
    // Everybody sees the cut wire (a 2) and the token (a 3) side by side.
    for p in 0..2 {
        let v = g.view(p).stands[1][0];
        assert_eq!((v.wire, v.mark.map(|m| m.value)), (Some(n2), Some(n3)));
    }
}

#[test]
fn a_failed_guess_still_places_a_true_token_under_adjacent() {
    let mut g = marks_game(r#""mark_value": "adjacent", "#);
    let n2 = wire(&g, "number:2");
    act(&mut g, 0, Action::Mark { own: at(0, 0) }).unwrap();
    act(&mut g, 1, Action::Mark { own: at(1, 0) }).unwrap();
    // Seat 0 (to act) points at the hidden 2 on s3 but names its 3 at (2, 0).
    act(
        &mut g,
        0,
        Action::Guess {
            target: at(3, 1),
            own: at(2, 0),
        },
    )
    .unwrap();
    let s = g.stands[3][1];
    assert_eq!(s.state, SlotState::Marked);
    let m = s.mark.unwrap();
    assert_eq!(
        (m.value, m.exact),
        (n2, true),
        "only setup marks may differ"
    );
    assert_eq!(g.view(0).stands[3][1].wire, Some(n2));
}

#[test]
fn knowledge_does_not_assume_mark_equals_wire_under_adjacent() {
    let mut g = marks_game(r#""mark_value": "adjacent", "#);
    let (n1, n2, n3) = (
        wire(&g, "number:1"),
        wire(&g, "number:2"),
        wire(&g, "number:3"),
    );
    act(&mut g, 0, Action::Mark { own: at(0, 0) }).unwrap();
    act(
        &mut g,
        1,
        Action::MarkAs {
            own: at(1, 0),
            shown: n3,
        },
    )
    .unwrap();
    let view = g.view(0);
    let k = Knowledge::new(&view);
    assert!(k.consistent);
    let SlotKnowledge::Unknown(i) = k.slot(1, 0) else {
        panic!("the marked wire of the other seat is not known under `adjacent`")
    };
    // Within one of the shown 3: a 2 or a 3, and nothing else.
    let bit = |w: usize| 1u128 << w;
    assert_ne!(k.domains[i] & bit(n2), 0, "the real wire stays possible");
    assert_ne!(k.domains[i] & bit(n3), 0, "the shown value stays possible");
    assert_eq!(k.domains[i] & bit(n1), 0, "two steps away is excluded");
    // Determinizations draw both: the mark is no certainty.
    let mut rng = Rng::seed_from_u64(7);
    let (mut as_two, mut as_three) = (0, 0);
    for _ in 0..200 {
        let d = WireCoop::determinize(&view, &mut rng);
        let w = d.stands[1][0].wire;
        assert!(w == n2 || w == n3);
        assert_eq!(d.stands[1][0].mark, g.stands[1][0].mark, "the mark is kept");
        if w == n2 {
            as_two += 1;
        } else {
            as_three += 1;
        }
    }
    assert!(as_two > 0 && as_three > 0, "{as_two} / {as_three}");
    // Under `exact` the same position is simply known.
    let mut e = marks_game("");
    act(&mut e, 0, Action::Mark { own: at(0, 0) }).unwrap();
    act(&mut e, 1, Action::Mark { own: at(1, 0) }).unwrap();
    let view = e.view(0);
    assert_eq!(Knowledge::new(&view).slot(1, 0), SlotKnowledge::Known(n2));
}

#[test]
fn the_bot_plays_adjacent_missions_to_the_end() {
    let mut cfg = mission(r#"{"number": 3}"#, r#""rules": {"mark_value": "adjacent"}"#);
    cfg.mission.rules.helpers = true;
    for seed in 0..12 {
        let mut g = WireCoop::new_game(&cfg, 3 + (seed as usize % 2), seed).unwrap();
        let mut agents: Vec<DeductionAgent> =
            (0..4).map(|p| DeductionAgent::new(p + seed)).collect();
        let mut steps = 0;
        while g.outcome.is_none() {
            steps += 1;
            assert!(steps < 500, "seed {seed} does not finish");
            let p = g.active;
            let legal = g.legal_actions(p);
            let a = agents[p].choose(&g.view(p), &legal);
            assert!(legal.contains(&a));
            act(&mut g, p, a).unwrap();
        }
    }
}

// ---------------------------------------------------------------------------
// Equipment numbers and unlock conditions
// ---------------------------------------------------------------------------

fn unlock_cards() -> &'static str {
    r#"{"equipment": [
        {"id": "lens", "number": 1, "uses": 2,
         "unlock": {"cut": {"value": 2, "count": 2}}, "effect": {"type": "peek"}},
        {"id": "fuse", "number": 2, "uses": 1,
         "unlock": {"cut": {"value": 1, "count": 2}}, "effect": {"type": "absorb_failure"}},
        {"id": "open", "number": 3, "uses": 1, "effect": {"type": "peek"}}
    ]}"#
}

#[test]
fn equipment_data_has_numbers_and_unlocks() {
    let set = EquipmentSet::from_json(unlock_cards()).unwrap();
    assert_eq!(set.equipment[0].number, Some(1));
    assert_eq!(
        set.equipment[0].unlock,
        Some(Unlock::Cut(CutCondition { value: 2, count: 2 }))
    );
    assert_eq!(set.equipment[2].unlock, None);
    // The round trip keeps both.
    let json = serde_json::to_string(&set).unwrap();
    assert!(
        json.contains(r#""unlock":{"cut":{"value":2,"count":2}}"#),
        "{json}"
    );
    assert_eq!(EquipmentSet::from_json(&json).unwrap(), set);
    // Cards without number and unlock stay valid (ad hoc data).
    let plain =
        EquipmentSet::from_json(r#"[{"id": "x", "uses": 1, "effect": {"type": "peek"}}]"#).unwrap();
    assert_eq!(plain.equipment[0].number, None);
    assert_eq!(plain.equipment[0].unlock, None);
}

#[test]
fn equipment_data_errors_are_clear() {
    let card = |extra: &str| {
        format!(r#"[{{"id": "x", "uses": 1, "effect": {{"type": "peek"}}, {extra}}}]"#)
    };
    for (extra, needle) in [
        (r#""number": 0"#, "number 0"),
        (r#""unlock": {"cut": {"value": 0, "count": 1}}"#, "unlock"),
        (r#""unlock": {"cut": {"value": 1, "count": 0}}"#, "unlock"),
        (r#""unlock": {"cut": {"value": 1}}"#, "count"),
        (
            r#""unlock": {"cut": {"value": 1, "count": 1, "x": 2}}"#,
            "x",
        ),
        (r#""unlock": {"burn": {"value": 1, "count": 1}}"#, "burn"),
    ] {
        let e = EquipmentSet::from_json(&card(extra)).unwrap_err();
        assert!(e.0.contains(needle), "{extra}: {e}");
    }
    let dup = EquipmentSet::from_json(
        r#"[{"id": "a", "number": 4, "uses": 1, "effect": {"type": "peek"}},
            {"id": "b", "number": 4, "uses": 1, "effect": {"type": "peek"}}]"#,
    )
    .unwrap_err();
    assert!(dup.0.contains("number 4"), "{dup}");
}

#[test]
fn the_builtin_cards_are_numbered_and_some_are_locked() {
    let set = EquipmentSet::builtin();
    let numbers: Vec<Option<u32>> = set.equipment.iter().map(|c| c.number).collect();
    assert!(numbers.iter().all(Option::is_some), "{numbers:?}");
    assert!(set.equipment.iter().any(|c| c.unlock.is_some()));
    assert!(set.equipment.iter().any(|c| c.unlock.is_none()));
    assert_eq!(
        set.get("example-parity-probe").unwrap().unlock,
        Some(Unlock::Cut(CutCondition { value: 1, count: 2 }))
    );
}

/// s0 [1, 2, 3], s1 [1, 2, 3], two copies of each: seat 0 owns s0 and s2.
fn unlock_game() -> WireCoop {
    let cfg = with_cards(
        bare(r#"{"number:1": 2, "number:2": 2, "number:3": 2}"#, ""),
        unlock_cards(),
    );
    WireCoop::new_with_deal(
        &cfg,
        2,
        &[
            vec!["number:1", "number:2", "number:3"],
            vec!["number:1", "number:2", "number:3"],
            vec![],
            vec![],
        ],
    )
    .unwrap()
}

fn has_card_action(g: &WireCoop, player: usize, card: usize) -> bool {
    g.legal_actions(player).iter().any(|a| match *a {
        Action::Peek { card: c, .. }
        | Action::RevealParity { card: c, .. }
        | Action::Compare { card: c, .. }
        | Action::SwapWires { card: c, .. }
        | Action::DoubleGuess { card: c, .. } => c == card,
        _ => false,
    })
}

#[test]
fn a_locked_card_is_not_legal_until_its_condition_holds() {
    let mut g = unlock_game();
    let (lens, open) = (0, 2);
    assert!(!g.is_unlocked(lens));
    assert!(g.is_unlocked(open));
    assert!(!has_card_action(&g, 0, lens), "locked: not a legal action");
    assert!(has_card_action(&g, 0, open), "no condition: usable");
    let locked = act(
        &mut g,
        0,
        Action::Peek {
            card: lens,
            target: at(1, 0),
        },
    );
    assert!(matches!(locked, Err(WireError::Illegal(m)) if m.contains("locked")));
    assert_eq!(g.uses_left[lens], 2, "a refused use costs nothing");

    // Cutting the pair of 1s does not count for a condition on 2s.
    act(
        &mut g,
        0,
        Action::Guess {
            target: at(1, 0),
            own: at(0, 0),
        },
    )
    .unwrap();
    assert_eq!(g.cut_count(1), 2);
    assert_eq!(g.cut_count(2), 0);
    assert!(!g.is_unlocked(lens));
    assert!(!has_card_action(&g, 1, lens));

    // The pair of 2s unlocks it (seat 1 cuts it).
    act(
        &mut g,
        1,
        Action::Guess {
            target: at(0, 1),
            own: at(1, 1),
        },
    )
    .unwrap();
    assert_eq!(g.cut_count(2), 2);
    assert!(g.is_unlocked(lens));
    assert!(has_card_action(&g, 0, lens));
    act(
        &mut g,
        0,
        Action::Peek {
            card: lens,
            target: at(1, 2),
        },
    )
    .unwrap();
    assert_eq!(g.uses_left[lens], 1);
}

#[test]
fn a_locked_absorb_card_does_not_work_by_itself() {
    let mut g = unlock_game();
    let fuse = 1;
    // Seat 0 misses (the 2 at (1,1) is not a 1) while the fuse is locked.
    act(
        &mut g,
        0,
        Action::Guess {
            target: at(1, 1),
            own: at(0, 0),
        },
    )
    .unwrap();
    assert_eq!(g.failures, 1, "a locked fuse does not absorb");
    assert_eq!(g.uses_left[fuse], 1);
    // Seat 1 cuts the 1s: the fuse unlocks.
    act(
        &mut g,
        1,
        Action::Guess {
            target: at(0, 0),
            own: at(1, 0),
        },
    )
    .unwrap();
    assert!(g.is_unlocked(fuse));
    // The next miss is absorbed.
    act(
        &mut g,
        0,
        Action::Guess {
            target: at(1, 2),
            own: at(0, 1),
        },
    )
    .unwrap();
    assert_eq!(g.failures, 1);
    assert_eq!(g.uses_left[fuse], 0);
    assert!(g.log.iter().any(|e| matches!(e, Event::Absorb { card: 1 })));
}

#[test]
fn locked_cards_of_every_kind_are_refused() {
    let cards = r#"{"equipment": [
        {"id": "a", "uses": 1, "unlock": {"cut": {"value": 12, "count": 2}},
         "effect": {"type": "reveal_parity"}},
        {"id": "b", "uses": 1, "unlock": {"cut": {"value": 12, "count": 2}},
         "effect": {"type": "compare"}},
        {"id": "c", "uses": 1, "unlock": {"cut": {"value": 12, "count": 2}},
         "effect": {"type": "double_guess"}},
        {"id": "d", "uses": 1, "unlock": {"cut": {"value": 12, "count": 2}},
         "effect": {"type": "swap_wires"}},
        {"id": "e", "uses": 1, "unlock": {"cut": {"value": 12, "count": 2}},
         "effect": {"type": "peek"}}
    ]}"#;
    let cfg = with_cards(bare(r#"{"number": 2}"#, ""), cards);
    let g = WireCoop::new_game(&cfg, 3, 5).unwrap();
    let p = g.active;
    for card in 0..5 {
        assert!(!has_card_action(&g, p, card), "card {card}");
    }
    let target = (0..g.stands.len())
        .find(|&s| g.owners[s] != p && !g.stands[s].is_empty())
        .map(|s| at(s, 0))
        .unwrap();
    let mine = g
        .stands_of(p)
        .into_iter()
        .find(|&s| g.stands[s].len() >= 2)
        .unwrap();
    for action in [
        Action::RevealParity { card: 0, target },
        Action::Compare {
            card: 1,
            a: target,
            b: at(mine, 0),
        },
        Action::DoubleGuess {
            card: 2,
            target,
            own: at(mine, 0),
            other: at(mine, 1),
        },
        Action::SwapWires {
            card: 3,
            a: target,
            b: at(mine, 0),
        },
        Action::Peek { card: 4, target },
    ] {
        let mut copy = g.clone();
        assert!(
            matches!(act(&mut copy, p, action), Err(WireError::Illegal(_))),
            "{action:?}"
        );
    }
}

#[test]
fn the_view_shows_lock_state_and_progress() {
    let mut g = unlock_game();
    let v = g.view(1);
    assert_eq!(v.equipment_status.len(), 3);
    assert!(!v.equipment_status[0].unlocked);
    assert_eq!(
        v.equipment_status[0].progress,
        Some(UnlockProgress { have: 0, need: 2 })
    );
    assert!(v.equipment_status[2].unlocked);
    assert_eq!(v.equipment_status[2].progress, None);
    assert_eq!(v.equipment[0].number, Some(1));
    assert_eq!(
        v.equipment[0].unlock,
        Some(Unlock::Cut(CutCondition { value: 2, count: 2 }))
    );
    act(
        &mut g,
        0,
        Action::Guess {
            target: at(1, 0),
            own: at(0, 0),
        },
    )
    .unwrap();
    let v = g.view(0);
    assert_eq!(
        v.equipment_status[1].progress,
        Some(UnlockProgress { have: 2, need: 2 })
    );
    assert!(v.equipment_status[1].unlocked);
    assert!(!v.equipment_status[0].unlocked);
    // A determinization of the view agrees with it.
    let d = WireCoop::determinize(&v, &mut Rng::seed_from_u64(1));
    assert_eq!(d.view(0).equipment_status, v.equipment_status);
    assert_eq!(d.view(0).track, v.track);
}

#[test]
fn the_bot_only_uses_unlocked_cards() {
    let cfg = with_cards(
        bare(r#"{"number": 3}"#, ""),
        r#"{"equipment": [
            {"id": "lens", "uses": 2, "unlock": {"cut": {"value": 3, "count": 2}},
             "effect": {"type": "peek"}},
            {"id": "twin", "uses": 1, "unlock": {"cut": {"value": 5, "count": 3}},
             "effect": {"type": "double_guess"}},
            {"id": "fuse", "uses": 1, "unlock": {"cut": {"value": 1, "count": 2}},
             "effect": {"type": "absorb_failure"}},
            {"id": "probe", "uses": 2, "effect": {"type": "reveal_parity"}}
        ]}"#,
    );
    let mut locked_uses = 0;
    for seed in 0..16u64 {
        let players = 3 + (seed as usize % 3);
        let mut g = WireCoop::new_game(&cfg, players, seed).unwrap();
        let mut agents: Vec<DeductionAgent> = (0..players)
            .map(|p| DeductionAgent::new(seed * 7 + p as u64).with_threshold(1.0))
            .collect();
        let mut steps = 0;
        while g.outcome.is_none() {
            steps += 1;
            assert!(steps < 800, "seed {seed} does not finish");
            let p = g.active;
            let legal = g.legal_actions(p);
            let a = agents[p].choose(&g.view(p), &legal);
            assert!(legal.contains(&a), "seed {seed}: {a:?} is not legal");
            if let Action::Peek { card, .. }
            | Action::RevealParity { card, .. }
            | Action::Compare { card, .. }
            | Action::DoubleGuess { card, .. } = a
            {
                if !g.is_unlocked(card) {
                    locked_uses += 1;
                }
            }
            act(&mut g, p, a).unwrap();
        }
    }
    assert_eq!(locked_uses, 0);
}

// ---------------------------------------------------------------------------
// The progress track and the helper cards
// ---------------------------------------------------------------------------

#[test]
fn the_track_counts_cut_wires_per_value() {
    let mut g = unlock_game();
    let t = g.view(0).track;
    assert_eq!(t.numbers.len(), 12, "values 1 to 12");
    assert_eq!(t.numbers[0].value, 1);
    assert_eq!(t.numbers[11].value, 12);
    assert_eq!((t.numbers[0].total, t.numbers[0].cut), (2, 0));
    assert_eq!(
        (t.numbers[3].total, t.numbers[3].cut),
        (0, 0),
        "value 4 is not in play"
    );
    assert!(t.specials.is_empty());
    act(
        &mut g,
        0,
        Action::Guess {
            target: at(1, 0),
            own: at(0, 0),
        },
    )
    .unwrap();
    for p in 0..2 {
        let t = g.view(p).track;
        assert_eq!((t.numbers[0].total, t.numbers[0].cut), (2, 2), "seat {p}");
        assert_eq!((t.numbers[1].total, t.numbers[1].cut), (2, 0));
    }
}

#[test]
fn the_track_counts_solo_cuts() {
    let cfg = bare(r#"{"number:1": 2, "number:2": 2}"#, "");
    let mut g = WireCoop::new_with_deal(
        &cfg,
        2,
        &[
            vec!["number:1", "number:1"],
            vec!["number:2"],
            vec![],
            vec!["number:2"],
        ],
    )
    .unwrap();
    let n1 = wire(&g, "number:1");
    act(&mut g, 0, Action::SoloCut { wire: n1 }).unwrap();
    assert_eq!(g.view(1).track.numbers[0].cut, 2);
}

#[test]
fn the_track_lists_special_wires_with_positions_and_state() {
    let cfg = bare(
        r#"{"number:1": 2, "number:2": 2, "neutral:1.25": 2, "hazard:1.5": 1}"#,
        "",
    );
    let mut g = WireCoop::new_with_deal(
        &cfg,
        2,
        &[
            vec!["number:1", "neutral:1.25", "number:2"],
            vec!["number:1", "neutral:1.25", "hazard:1.5", "number:2"],
            vec![],
            vec![],
        ],
    )
    .unwrap();
    let t = g.view(0).track;
    let keys: Vec<(&str, f64, u32)> = t
        .specials
        .iter()
        .map(|s| (s.key.as_str(), s.pos, s.total))
        .collect();
    assert_eq!(
        keys,
        vec![("neutral:1.25", 1.25, 2), ("hazard:1.5", 1.5, 1)]
    );
    assert!(t.specials.iter().all(|s| s.cut == 0 && s.revealed == 0));
    assert!(!t.specials[0].ends_game_on_cut);
    assert!(t.specials[1].ends_game_on_cut);
    assert_eq!(t.specials[0].wire, wire(&g, "neutral:1.25"));

    // A failed guess at a neutral wire reveals it with a token.
    act(
        &mut g,
        0,
        Action::Guess {
            target: at(1, 1),
            own: at(0, 0),
        },
    )
    .unwrap();
    let s = g.view(0).track.specials[0].clone();
    assert_eq!((s.cut, s.revealed), (0, 1));
    // Seat 1 cuts the pair of neutral wires: revealed turns into cut.
    act(
        &mut g,
        1,
        Action::Guess {
            target: at(0, 1),
            own: at(1, 1),
        },
    )
    .unwrap();
    let s = g.view(1).track.specials[0].clone();
    assert_eq!((s.cut, s.revealed), (2, 0));
    // Revealing the hazard (a failed guess) shows on the track and loses.
    act(
        &mut g,
        0,
        Action::Guess {
            target: at(1, 2),
            own: at(0, 0),
        },
    )
    .unwrap();
    assert!(matches!(g.outcome, Some(Outcome::Lost { .. })));
    let h = g.view(0).track.specials[1].clone();
    assert_eq!((h.cut, h.revealed), (0, 1));
}

#[test]
fn helpers_are_listed_as_unused_or_used_cards() {
    let cfg = plain(mission(r#"{"number:1": 2, "number:2": 2}"#, ""), true);
    let mut g = WireCoop::new_with_deal(
        &cfg,
        2,
        &[
            vec!["number:1", "number:2"],
            vec!["number:1", "number:2"],
            vec![],
            vec![],
        ],
    )
    .unwrap();
    let v = g.view(0);
    assert_eq!(v.helper_cards.len(), 2);
    for (seat, c) in v.helper_cards.iter().enumerate() {
        assert_eq!(
            *c,
            HelperCard {
                seat,
                card: v.helper_of[seat],
                used: false,
                side: CardSide::Front
            }
        );
    }
    act(
        &mut g,
        0,
        Action::DoubleDetector {
            a: at(1, 0),
            b: at(1, 1),
            own: at(0, 0),
        },
    )
    .unwrap();
    for p in 0..2 {
        let cards = g.view(p).helper_cards;
        assert_eq!(
            (cards[0].used, cards[0].side),
            (true, CardSide::Back),
            "seat {p}"
        );
        assert_eq!((cards[1].used, cards[1].side), (false, CardSide::Front));
    }
    // No helpers in the mission: no cards.
    let none = WireCoop::new_game(&Config::default(), 3, 1).unwrap();
    assert_eq!(none.view(0).helper_cards.len(), none.helper_of.len());
    let mut cfg = Config::default();
    cfg.mission.rules.helpers = false;
    let none = WireCoop::new_game(&cfg, 3, 1).unwrap();
    assert!(none.view(0).helper_cards.is_empty());
}
