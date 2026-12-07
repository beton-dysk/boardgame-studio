//! The equipment effects: `reveal_parity`, `compare`, `double_guess`,
//! `absorb_failure`, `swap_wires` and `peek` on stands with own-wire choice,
//! and the equipment data format.

mod common;

use common::{act, at, bare, guess_at, with_cards};
use engine::{Agent, Game, RandomAgent, Rng};
use wire_coop::knowledge::{Knowledge, SlotKnowledge};
use wire_coop::{
    Action, Config, DeductionAgent, EquipmentSet, Event, LossCause, Outcome, Peek, SlotRef,
    SlotState, WireCoop, WireId,
};

const SMALL: &str = r#"{"number:1": 2, "number:2": 2, "number:3": 2, "number:4": 2}"#;
const THREE: &str = r#"{"number:1": 3, "number:2": 3, "number:3": 3}"#;

const PARITY: &str = r#"{"type": "reveal_parity"}"#;
const COMPARE: &str = r#"{"type": "compare"}"#;
const COMPARE_EQ: &str = r#"{"type": "compare", "or_equal": true}"#;
const DOUBLE: &str = r#"{"type": "double_guess"}"#;
const FUSE: &str = r#"{"type": "absorb_failure"}"#;
const SWAP: &str = r#"{"type": "swap_wires"}"#;
const PEEK: &str = r#"{"type": "peek"}"#;

/// Equipment JSON for the given `(effect, uses)` list; the cards are called
/// `c0`, `c1`, ... and their ids are their indexes.
fn cards(list: &[(&str, u32)]) -> String {
    let items: Vec<String> = list
        .iter()
        .enumerate()
        .map(|(i, (effect, uses))| {
            format!(r#"{{"id": "c{i}", "uses": {uses}, "effect": {effect}}}"#)
        })
        .collect();
    format!(r#"{{"equipment": [{}]}}"#, items.join(","))
}

/// A mission without setup marks and helpers, with these cards.
fn config(wires: &str, extra: &str, list: &[(&str, u32)]) -> Config {
    with_cards(bare(wires, extra), &cards(list))
}

fn wire(g: &WireCoop, key: &str) -> WireId {
    common::wire(g, key)
}

fn bit(w: WireId) -> u128 {
    1u128 << w
}

/// Two players, each holding 1, 2, 3, 4: seat 0 on stands 0 (`1 2`) and 2
/// (`3 4`), seat 1 on stands 1 (`1 2`) and 3 (`3 4`).
fn two_rows(cfg: &Config) -> WireCoop {
    WireCoop::new_with_deal(
        cfg,
        2,
        &[
            vec!["number:1", "number:2"],
            vec!["number:1", "number:2"],
            vec!["number:3", "number:4"],
            vec!["number:3", "number:4"],
        ],
    )
    .unwrap()
}

/// Three players, each holding 1, 2, 3: stands 0 (`1 2`) and 3 (`3`) are the
/// captain's, stand 1 and stand 2 hold `1 2 3`.
fn three_rows(cfg: &Config) -> WireCoop {
    WireCoop::new_with_deal(
        cfg,
        3,
        &[
            vec!["number:1", "number:2"],
            vec!["number:1", "number:2", "number:3"],
            vec!["number:1", "number:2", "number:3"],
            vec!["number:3"],
        ],
    )
    .unwrap()
}

fn count(actions: &[Action], f: impl Fn(&Action) -> bool) -> usize {
    actions.iter().filter(|a| f(a)).count()
}

// --- data ------------------------------------------------------------------

#[test]
fn built_in_equipment_loads_and_is_marked_as_example() {
    let set = EquipmentSet::builtin();
    assert_eq!(set.equipment.len(), 4);
    for c in &set.equipment {
        assert!(c.id.starts_with("example-"), "{}", c.id);
        assert!(
            c.description
                .as_deref()
                .unwrap_or("")
                .starts_with("Example"),
            "{}: built-in cards are marked as examples",
            c.id
        );
        assert!(c.uses >= 1);
    }
    assert!(set.get("example-spyglass").is_some());
    let picked = set
        .pick(&["example-spyglass", "example-safety-fuse"])
        .unwrap();
    assert_eq!(picked[0].id, "example-spyglass");
    assert_eq!(picked[1].id, "example-safety-fuse");
    assert!(set
        .pick(&["nope"])
        .unwrap_err()
        .to_string()
        .contains("nope"));
}

#[test]
fn equipment_loader_errors_are_clear() {
    let bad = [
        (
            r#"{"equipment": [{"id": "a", "uses": 1, "effect": {"type": "teleport"}}]}"#,
            "teleport",
        ),
        (
            r#"{"equipment": [{"id": "a", "uses": 0, "effect": {"type": "peek"}}]}"#,
            "at least 1 use",
        ),
        (
            r#"{"equipment": [{"id": "", "uses": 1, "effect": {"type": "peek"}}]}"#,
            "empty id",
        ),
        (
            r#"[{"id": "a", "uses": 1, "effect": {"type": "peek"}},
                {"id": "a", "uses": 1, "effect": {"type": "peek"}}]"#,
            "duplicate",
        ),
        (
            r#"[{"id": "a", "uses": 1, "effect": {"type": "reveal_parity", "modulus": 1}}]"#,
            "modulus",
        ),
        (
            r#"[{"id": "a", "uses": 1, "effect": {"type": "peek", "range": 2}}]"#,
            "range",
        ),
        (
            r#"[{"id": "a", "uses": 1, "effect": {"type": "peek"}, "cost": 2}]"#,
            "cost",
        ),
        (r#"[{"id": "a", "effect": {"type": "peek"}}]"#, "uses"),
        ("nonsense", "equipment"),
    ];
    for (json, needle) in bad {
        let e = EquipmentSet::from_json(json).unwrap_err();
        assert!(e.to_string().contains(needle), "{json}: {e}");
    }
}

#[test]
fn user_cards_work_without_code_changes() {
    // A user file: effects with their parameters, a bare array.
    let set = EquipmentSet::from_json(
        r#"[
            {"id": "my-lens", "description": "mine", "uses": 3, "effect": {"type": "peek"}},
            {"id": "my-mod3", "uses": 1, "effect": {"type": "reveal_parity", "modulus": 3}},
            {"id": "my-order", "uses": 2, "effect": {"type": "compare", "or_equal": true}}
        ]"#,
    )
    .unwrap();
    let c = Config::default().with_equipment(set.equipment.clone());
    let g = WireCoop::new_game(&c, 3, 1).unwrap();
    assert_eq!(g.uses_left, vec![3, 1, 2]);
    let v = g.view(0);
    assert_eq!(v.equipment[0].id, "my-lens");
    assert_eq!(v.uses_left, vec![3, 1, 2]);
    // Round trip.
    let json = serde_json::to_string(&set).unwrap();
    assert_eq!(EquipmentSet::from_json(&json).unwrap(), set);
    // Defaults.
    let defaults = EquipmentSet::from_json(
        r#"[{"id": "a", "uses": 1, "effect": {"type": "reveal_parity"}},
            {"id": "b", "uses": 1, "effect": {"type": "compare"}}]"#,
    )
    .unwrap();
    assert_eq!(
        defaults.equipment[0].effect,
        wire_coop::Effect::RevealParity { modulus: 2 }
    );
    assert_eq!(
        defaults.equipment[1].effect,
        wire_coop::Effect::Compare { or_equal: false }
    );
}

// --- reveal_parity -----------------------------------------------------------

#[test]
fn reveal_parity_tells_everybody_odd_or_even() {
    let mut g = two_rows(&config(SMALL, "", &[(PARITY, 2)]));
    let (two, three, four) = (
        wire(&g, "number:2"),
        wire(&g, "number:3"),
        wire(&g, "number:4"),
    );
    let legal = g.legal_actions(0);
    let on_other =
        |a: &Action| matches!(a, Action::RevealParity { target, .. } if g.owner(target.stand) == 1);
    assert_eq!(count(&legal, on_other), 4, "every wire of the other seat");
    assert_eq!(
        count(&legal, |a| matches!(a, Action::RevealParity { .. })),
        4,
        "nothing on the own stands"
    );

    let view_before = g.view(0);
    let before = Knowledge::new(&view_before);
    // Stand 3 is `3 4`: slot 0 is a 3.
    act(
        &mut g,
        0,
        Action::RevealParity {
            card: 0,
            target: at(3, 0),
        },
    )
    .unwrap();
    assert_eq!(
        g.log,
        vec![Event::Parity {
            actor: 0,
            card: 0,
            target: at(3, 0),
            modulus: 2,
            residue: Some(1)
        }]
    );
    assert_eq!(g.uses_left, vec![1]);
    // A free action: same seat, no turn, no failure.
    assert_eq!((g.active, g.turn, g.failures), (0, 0, 0));
    for p in 0..2 {
        assert_eq!(g.view(p).log, g.log, "the result is public");
        assert_eq!(g.view(p).uses_left, vec![1]);
    }
    // The deduction of the other seat uses it: the wire is odd.
    let view = g.view(0);
    let k = Knowledge::new(&view);
    let SlotKnowledge::Unknown(i) = k.slot(3, 0) else {
        panic!("still unknown")
    };
    assert_eq!(k.domains[i] & (bit(two) | bit(four)), 0);
    assert_ne!(k.domains[i] & bit(three), 0);
    assert!(before.consistent && k.consistent);

    // Uses run out.
    act(
        &mut g,
        0,
        Action::RevealParity {
            card: 0,
            target: at(1, 0),
        },
    )
    .unwrap();
    let e = act(
        &mut g,
        0,
        Action::RevealParity {
            card: 0,
            target: at(1, 1),
        },
    )
    .unwrap_err();
    assert!(e.to_string().contains("no uses left"), "{e}");
    assert_eq!(
        count(&g.legal_actions(0), |a| matches!(
            a,
            Action::RevealParity { .. }
        )),
        0
    );
}

#[test]
fn reveal_parity_modulus_and_unnumbered_wires() {
    // Modulus 3 on the 4: residue 1, so the wire is a 1 or a 4.
    let mut g = two_rows(&config(
        SMALL,
        "",
        &[(r#"{"type": "reveal_parity", "modulus": 3}"#, 1)],
    ));
    let (two, three) = (wire(&g, "number:2"), wire(&g, "number:3"));
    act(
        &mut g,
        0,
        Action::RevealParity {
            card: 0,
            target: at(3, 1),
        },
    )
    .unwrap();
    assert!(matches!(
        g.log[0],
        Event::Parity {
            modulus: 3,
            residue: Some(1),
            ..
        }
    ));
    let view = g.view(0);
    let k = Knowledge::new(&view);
    let SlotKnowledge::Unknown(i) = k.slot(3, 1) else {
        panic!()
    };
    assert_eq!(k.domains[i] & (bit(two) | bit(three)), 0);

    // A wire without a number has no residue, which is public as well.
    let neutral = config(
        r#"{"number:1": 2, "number:2": 2, "neutral:1.25": 2}"#,
        "",
        &[(PARITY, 1)],
    );
    let mut g = WireCoop::new_with_deal(
        &neutral,
        2,
        &[
            vec!["number:1", "number:2"],
            vec!["number:1", "neutral:1.25", "number:2"],
            vec![],
            vec!["neutral:1.25"],
        ],
    )
    .unwrap();
    let n = wire(&g, "neutral:1.25");
    act(
        &mut g,
        0,
        Action::RevealParity {
            card: 0,
            target: at(1, 1),
        },
    )
    .unwrap();
    assert!(matches!(g.log[0], Event::Parity { residue: None, .. }));
    let view = g.view(0);
    let k = Knowledge::new(&view);
    // Only a neutral wire has no residue, so the fact pins the wire.
    assert_eq!(k.slot(1, 1), SlotKnowledge::Known(n));
}

#[test]
fn information_cards_refuse_bad_targets() {
    let cfg = config(SMALL, "\"failure_limit\": 5", &[(PARITY, 3), (PEEK, 3)]);
    let mut g = two_rows(&cfg);
    // Both seats fail a guess: slot 0 of stand 1 and of stand 0 get a token.
    guess_at(&mut g, 0, at(1, 0), "number:2").unwrap();
    guess_at(&mut g, 1, at(0, 0), "number:2").unwrap();
    assert_eq!(g.active, 0);
    let bad = [
        Action::RevealParity {
            card: 0,
            target: at(0, 1),
        }, // own stand
        Action::RevealParity {
            card: 0,
            target: at(1, 0),
        }, // marked
        Action::RevealParity {
            card: 0,
            target: at(1, 9),
        }, // no such slot
        Action::RevealParity {
            card: 0,
            target: at(7, 0),
        }, // no such stand
        Action::RevealParity {
            card: 5,
            target: at(1, 1),
        }, // no such card
        Action::RevealParity {
            card: 1,
            target: at(1, 1),
        }, // a peek card
        Action::Peek {
            card: 0,
            target: at(1, 1),
        }, // a parity card
    ];
    for a in bad {
        assert!(g.apply(&[(0, a)]).is_err(), "{a:?}");
    }
    assert_eq!(g.uses_left, vec![3, 3], "refused actions cost nothing");
    // And the same on a game without equipment.
    let mut plain = two_rows(&bare(SMALL, ""));
    assert!(act(
        &mut plain,
        0,
        Action::Peek {
            card: 0,
            target: at(1, 1)
        }
    )
    .is_err());
}

// --- compare ---------------------------------------------------------------

#[test]
fn compare_tells_whether_one_wire_sorts_below_another() {
    let mut g = three_rows(&config(THREE, "", &[(COMPARE, 3), (COMPARE_EQ, 1)]));
    let legal = g.legal_actions(0);
    // 9 face-down wires, 36 pairs, minus the 3 pairs of own wires, per card.
    assert_eq!(
        count(&legal, |a| matches!(a, Action::Compare { card: 0, .. })),
        33
    );
    assert_eq!(
        count(&legal, |a| matches!(a, Action::Compare { card: 1, .. })),
        33
    );

    let cmp = |card, a, b| Action::Compare { card, a, b };
    act(&mut g, 0, cmp(0, at(1, 0), at(2, 2))).unwrap(); // 1 < 3
    act(&mut g, 0, cmp(0, at(2, 2), at(1, 0))).unwrap(); // 3 < 1
    act(&mut g, 0, cmp(0, at(1, 1), at(2, 1))).unwrap(); // 2 < 2
    act(&mut g, 0, cmp(1, at(1, 1), at(2, 1))).unwrap(); // 2 <= 2
    let holds: Vec<(bool, bool)> = g
        .log
        .iter()
        .map(|e| match e {
            Event::Compare {
                or_equal, holds, ..
            } => (*or_equal, *holds),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(
        holds,
        vec![(false, true), (false, false), (false, false), (true, true)]
    );
    assert_eq!(g.uses_left, vec![0, 0]);
    assert_eq!((g.active, g.turn), (0, 0), "free actions");

    // Own wires can be compared with another seat's wire.
    let mut g = three_rows(&config(THREE, "", &[(COMPARE, 2)]));
    act(&mut g, 0, cmp(0, at(0, 0), at(1, 2))).unwrap();
    assert!(matches!(g.log[0], Event::Compare { holds: true, .. }));
    // Not two own wires (even on two stands), not one wire twice, not
    // wires that do not exist.
    assert!(act(&mut g, 0, cmp(0, at(0, 0), at(0, 1))).is_err());
    assert!(act(&mut g, 0, cmp(0, at(0, 0), at(3, 0))).is_err());
    assert!(act(&mut g, 0, cmp(0, at(1, 0), at(1, 0))).is_err());
    assert!(act(&mut g, 0, cmp(0, at(1, 0), at(1, 9))).is_err());
    assert!(act(&mut g, 0, cmp(0, at(1, 0), at(9, 0))).is_err());
    assert!(act(&mut g, 0, cmp(3, at(1, 0), at(2, 0))).is_err());
}

#[test]
fn compare_narrows_the_deduction() {
    let mut g = three_rows(&config(THREE, "", &[(COMPARE, 1)]));
    let one = wire(&g, "number:1");
    let before = g.view(0);
    let k0 = Knowledge::new(&before);
    let SlotKnowledge::Unknown(i) = k0.slot(1, 1) else {
        panic!()
    };
    assert_ne!(k0.domains[i] & bit(one), 0, "a 1 is possible so far");

    // My 1 is below the wire at stand 1, slot 1: it is not a 1.
    act(
        &mut g,
        0,
        Action::Compare {
            card: 0,
            a: at(0, 0),
            b: at(1, 1),
        },
    )
    .unwrap();
    let view = g.view(0);
    let k = Knowledge::new(&view);
    assert!(k.consistent);
    assert_eq!(k.domains[i] & bit(one), 0);
    assert!(k.has_facts());
}

#[test]
fn an_order_fact_between_two_unknown_wires_filters_fills() {
    let mut g = three_rows(&config(THREE, "", &[(COMPARE, 1)]));
    // 1 < 1 is false: stand 1's first wire is not below stand 2's first wire.
    act(
        &mut g,
        0,
        Action::Compare {
            card: 0,
            a: at(1, 0),
            b: at(2, 0),
        },
    )
    .unwrap();
    let view = g.view(0);
    let k = Knowledge::new(&view);
    let real: Vec<WireId> = k
        .vars
        .iter()
        .map(|v| g.stands[v.stand][v.slot].wire)
        .collect();
    assert!(k.fill_ok(&real));
    // Stand 1: 1 2 3, stand 2: 2 1 3 puts a 1 below a 2 at the compared slots.
    assert!(!k.fill_ok(&[0, 1, 2, 1, 0, 2]));
    // Without facts every fill passes.
    let plain = three_rows(&bare(THREE, ""));
    let v = plain.view(0);
    let k = Knowledge::new(&v);
    assert!(!k.has_facts() && k.fill_ok(&[2, 2, 2, 0, 0, 0]));
}

// --- double_guess ----------------------------------------------------------

fn dg(card: usize, target: SlotRef, own: SlotRef, other: SlotRef) -> Action {
    Action::DoubleGuess {
        card,
        target,
        own,
        other,
    }
}

#[test]
fn a_double_guess_cuts_the_own_wire_whose_type_matched() {
    let cfg = config(SMALL, "", &[(DOUBLE, 2)]);
    let mut g = two_rows(&cfg);
    let (one, two) = (wire(&g, "number:1"), wire(&g, "number:2"));
    let legal = g.legal_actions(0);
    // 4 target wires x 6 pairs of the 4 own wires of different types.
    assert_eq!(
        count(&legal, |a| matches!(a, Action::DoubleGuess { .. })),
        24
    );
    // The target (stand 1, slot 1) is a 2: naming the own 1 and the own 2
    // hits through the 2, so the own 2 is cut and the own 1 stays.
    act(&mut g, 0, dg(0, at(1, 1), at(0, 0), at(0, 1))).unwrap();
    assert_eq!(g.failures, 0);
    assert_eq!(g.stands[1][1].state, SlotState::Cut);
    assert_eq!(g.stands[0][1].state, SlotState::Cut, "the own 2 is cut");
    assert_eq!(g.stands[0][0].state, SlotState::Hidden, "the own 1 is not");
    assert_eq!(
        g.log,
        vec![Event::DoubleGuess {
            actor: 0,
            target: at(1, 1),
            own: [Some(at(0, 0)), Some(at(0, 1))],
            wires: Some([one, two]),
            hit: true,
            cut: Some(two),
            no_token: false
        }]
    );
    assert_eq!((g.active, g.turn, g.uses_left.clone()), (1, 1, vec![1]));
    // Other seats only learn the cut own wire (the 2), not where the other
    // named wire (the 1) is; the actor sees both.
    assert!(matches!(
        g.view(1).log[0],
        Event::DoubleGuess { own: [None, Some(o)], .. } if o == at(0, 1)
    ));
    assert!(matches!(
        g.view(0).log[0],
        Event::DoubleGuess {
            own: [Some(_), Some(_)],
            ..
        }
    ));

    // Seat 1 hits through the first named wire: its 3 on stand 3 against the
    // 3 on stand 2; the other named wire (its 1) stays.
    act(&mut g, 1, dg(0, at(2, 0), at(3, 0), at(1, 0))).unwrap();
    assert_eq!(g.stands[2][0].state, SlotState::Cut);
    assert_eq!(g.stands[3][0].state, SlotState::Cut);
    assert_eq!(g.stands[1][0].state, SlotState::Hidden);
    assert_eq!(g.uses_left, vec![0]);
    // Used up.
    assert!(g
        .legal_actions(0)
        .iter()
        .all(|a| !matches!(a, Action::DoubleGuess { .. })));
}

#[test]
fn a_missed_double_guess_costs_one_failure_and_names_both() {
    let cfg = config(SMALL, "\"failure_limit\": 3", &[(DOUBLE, 1)]);
    let mut g = two_rows(&cfg);
    let (one, two, four) = (
        wire(&g, "number:1"),
        wire(&g, "number:2"),
        wire(&g, "number:4"),
    );
    // Stand 3 slot 1 is a 4.
    act(&mut g, 0, dg(0, at(3, 1), at(0, 0), at(0, 1))).unwrap();
    assert_eq!(g.failures, 1);
    assert_eq!(g.stands[3][1].state, SlotState::Marked);
    assert_eq!(g.stands[3][1].wire, four);
    assert_eq!(g.uses_left, vec![0], "a miss uses the card too");
    assert!(matches!(
        g.log[0],
        Event::DoubleGuess {
            wires: Some(w),
            hit: false,
            cut: None,
            ..
        } if w == [one, two]
    ));
    // The named types are public, but where the actor holds the wires is
    // not: other seats see no own spots of a miss.
    let view = g.view(1);
    assert!(matches!(
        view.log[0],
        Event::DoubleGuess {
            own: [None, None],
            wires: Some(_),
            ..
        }
    ));
    let k = Knowledge::new(&view);
    assert!(matches!(k.slot(0, 0), SlotKnowledge::Unknown(_)));
    assert!(matches!(k.slot(0, 1), SlotKnowledge::Unknown(_)));
    // The actor still sees them.
    assert!(matches!(
        g.view(0).log[0],
        Event::DoubleGuess {
            own: [Some(_), Some(_)],
            ..
        }
    ));
    // The own wires stay uncut.
    assert_eq!(g.stands[0][0].state, SlotState::Hidden);
    assert_eq!(g.stands[0][1].state, SlotState::Hidden);

    // Claims can stay secret.
    let secret = config(
        SMALL,
        r#""toggles": {"public_claims": false}"#,
        &[(DOUBLE, 1)],
    );
    let mut g = two_rows(&secret);
    act(&mut g, 0, dg(0, at(3, 1), at(0, 0), at(0, 1))).unwrap();
    assert!(matches!(
        g.log[0],
        Event::DoubleGuess {
            wires: None,
            hit: false,
            ..
        }
    ));
    let view = g.view(1);
    let k = Knowledge::new(&view);
    assert!(matches!(k.slot(0, 0), SlotKnowledge::Unknown(_)));
}

#[test]
fn a_double_guess_names_two_own_wires_of_different_types() {
    let cfg = config(
        r#"{"number:1": 2, "number:2": 2, "number:3": 2}"#,
        "",
        &[(DOUBLE, 2), (PEEK, 1)],
    );
    // Seat 0: stand 0 `1 1`, stand 2 `2`; seat 1: stand 1 `2 3`, stand 3 `3`.
    let mut g = WireCoop::new_with_deal(
        &cfg,
        2,
        &[
            vec!["number:1", "number:1"],
            vec!["number:2", "number:3"],
            vec!["number:2"],
            vec!["number:3"],
        ],
    )
    .unwrap();
    assert!(
        act(&mut g, 0, dg(0, at(1, 0), at(0, 0), at(0, 1))).is_err(),
        "two different types"
    );
    assert!(
        act(&mut g, 0, dg(0, at(1, 0), at(0, 0), at(0, 0))).is_err(),
        "two different wires"
    );
    assert!(
        act(&mut g, 0, dg(0, at(1, 0), at(0, 0), at(3, 0))).is_err(),
        "an own wire, not the wire of another seat"
    );
    assert!(
        act(&mut g, 0, dg(0, at(0, 1), at(0, 0), at(2, 0))).is_err(),
        "a target on an own stand"
    );
    assert!(
        act(&mut g, 0, dg(1, at(1, 0), at(0, 0), at(2, 0))).is_err(),
        "a peek card"
    );
    assert!(
        act(&mut g, 0, dg(0, at(1, 9), at(0, 0), at(2, 0))).is_err(),
        "no such slot"
    );
    assert!(
        act(&mut g, 0, dg(2, at(1, 0), at(0, 0), at(2, 0))).is_err(),
        "no such card"
    );
    assert_eq!(g.uses_left, vec![2, 1]);
    // The own 1 and the own 2 on different stands: a hit through the 2.
    act(&mut g, 0, dg(0, at(1, 0), at(0, 0), at(2, 0))).unwrap();
    assert_eq!(g.stands[1][0].state, SlotState::Cut);
    assert_eq!(g.stands[2][0].state, SlotState::Cut);
    assert_eq!(g.stands[0][0].state, SlotState::Hidden);
}

// --- absorb_failure --------------------------------------------------------

#[test]
fn absorb_failure_cancels_a_failure_per_use() {
    let cfg = config(SMALL, "\"failure_limit\": 1", &[(FUSE, 1)]);
    let mut g = two_rows(&cfg);
    // The first miss is absorbed: no failure, the token is placed anyway.
    guess_at(&mut g, 0, at(1, 0), "number:2").unwrap();
    assert_eq!(g.failures, 0);
    assert_eq!(g.outcome, None);
    assert_eq!(g.stands[1][0].state, SlotState::Marked);
    assert_eq!(g.uses_left, vec![0]);
    assert!(matches!(g.log[1], Event::Absorb { card: 0 }));
    assert_eq!(g.view(1).uses_left, vec![0]);
    // The next one counts, and the limit is 1.
    guess_at(&mut g, 1, at(0, 0), "number:2").unwrap();
    assert_eq!(g.failures, 1);
    assert_eq!(
        g.outcome,
        Some(Outcome::Lost {
            cause: LossCause::FailureLimit
        })
    );
    // Cards that are used up do nothing, and there are no actions for them.
    assert!(g.legal_actions(0).is_empty());
}

#[test]
fn absorb_failure_does_not_save_the_team_from_a_hazard() {
    let cfg = config(
        r#"{"number:1": 2, "number:2": 2, "hazard:1.5": 1}"#,
        "",
        &[(FUSE, 2)],
    );
    let mut g = WireCoop::new_with_deal(
        &cfg,
        2,
        &[
            vec!["number:1", "number:2"],
            vec!["number:1", "hazard:1.5", "number:2"],
            vec![],
            vec![],
        ],
    )
    .unwrap();
    guess_at(&mut g, 0, at(1, 1), "number:1").unwrap();
    assert_eq!(
        g.outcome,
        Some(Outcome::Lost {
            cause: LossCause::Hazard
        })
    );
    assert_eq!(g.uses_left, vec![2], "the use is not spent");
    assert!(!g.log.iter().any(|e| matches!(e, Event::Absorb { .. })));
}

#[test]
fn several_fuse_cards_are_used_one_after_the_other() {
    let cfg = config(SMALL, "\"failure_limit\": 5", &[(FUSE, 1), (FUSE, 1)]);
    let mut g = two_rows(&cfg);
    guess_at(&mut g, 0, at(1, 0), "number:2").unwrap();
    guess_at(&mut g, 1, at(0, 0), "number:2").unwrap();
    guess_at(&mut g, 0, at(3, 0), "number:2").unwrap();
    assert_eq!(g.uses_left, vec![0, 0]);
    assert_eq!(g.failures, 1);
    let absorbed: Vec<usize> = g
        .log
        .iter()
        .filter_map(|e| match e {
            Event::Absorb { card } => Some(*card),
            _ => None,
        })
        .collect();
    assert_eq!(absorbed, vec![0, 1]);
}

// --- swap_wires ------------------------------------------------------------

/// Three players: seat 0 holds stand 0 (`1 2`) and the empty stand 3, seat 1
/// stand 1 (`2 3`), seat 2 stand 2 (`1 3`).
fn swap_game() -> WireCoop {
    let cfg = config(
        r#"{"number:1": 2, "number:2": 2, "number:3": 2}"#,
        "\"failure_limit\": 5",
        &[(SWAP, 1), (PEEK, 1), (PARITY, 2)],
    );
    WireCoop::new_with_deal(
        &cfg,
        3,
        &[
            vec!["number:1", "number:2"],
            vec!["number:2", "number:3"],
            vec!["number:1", "number:3"],
            vec![],
        ],
    )
    .unwrap()
}

#[test]
fn swap_wires_exchanges_two_wires_and_sorts_the_stands() {
    let mut g = swap_game();
    let (one, two, three) = (
        wire(&g, "number:1"),
        wire(&g, "number:2"),
        wire(&g, "number:3"),
    );
    let swap = Action::SwapWires {
        card: 0,
        a: at(0, 0),
        b: at(1, 1),
    };
    // Seat 0 peeks at (1, 0) first, and learns that (2, 1) is odd.
    act(
        &mut g,
        0,
        Action::Peek {
            card: 1,
            target: at(1, 0),
        },
    )
    .unwrap();
    act(
        &mut g,
        0,
        Action::RevealParity {
            card: 2,
            target: at(2, 1),
        },
    )
    .unwrap();
    assert_eq!(g.view(0).stands[1][0].wire, Some(two));
    assert_eq!(g.peeks.len(), 1);

    act(&mut g, 0, swap).unwrap();
    // Seat 0 gave its 1 and got a 3; seat 1 gave its 3 and got a 1.
    let row = |s: usize| -> Vec<WireId> { g.stands[s].iter().map(|x| x.wire).collect() };
    assert_eq!(row(0), vec![two, three]);
    assert_eq!(row(1), vec![one, two]);
    assert_eq!(row(2), vec![one, three], "an uninvolved stand is untouched");
    assert_eq!(
        g.log.last(),
        Some(&Event::Swap {
            actor: 0,
            card: 0,
            a: at(0, 0),
            b: at(1, 1)
        })
    );
    assert_eq!(g.uses_left, vec![0, 0, 1]);
    assert_eq!((g.active, g.turn), (0, 0), "a free action");
    // The peek is stale: the stand it looked at changed.
    assert!(g.peeks.is_empty());
    assert_eq!(g.view(0).stands[1][0].wire, None);
    // Owners see their new wires, the others do not.
    assert_eq!(g.view(1).stands[1][0].wire, Some(one));
    assert_eq!(g.view(2).stands[1][0].wire, None);

    // The deduction keeps what is still true (the parity of the wire on
    // stand 2) and drops what the swap made stale; the real state stays
    // consistent.
    for p in 0..3 {
        let view = g.view(p);
        let k = Knowledge::new(&view);
        assert!(k.consistent, "seat {p}");
        let real: Vec<WireId> = k
            .vars
            .iter()
            .map(|v| g.stands[v.stand][v.slot].wire)
            .collect();
        assert!(k.fill_ok(&real), "seat {p}");
    }
    let view = g.view(0);
    let k = Knowledge::new(&view);
    let SlotKnowledge::Unknown(i) = k.slot(2, 1) else {
        panic!()
    };
    assert_eq!(k.domains[i] & bit(two), 0, "odd: not a 2");
}

#[test]
fn swap_wires_keeps_tokens_and_cuts_in_place() {
    let cfg = config(SMALL, "\"failure_limit\": 5", &[(SWAP, 1)]);
    let mut g = two_rows(&cfg);
    let (two, four) = (wire(&g, "number:2"), wire(&g, "number:4"));
    // Seat 0 misses at stand 1 slot 0 (a 1): it gets a token.
    guess_at(&mut g, 0, at(1, 0), "number:4").unwrap();
    let marks = |g: &WireCoop| {
        g.stands
            .iter()
            .flatten()
            .filter(|s| s.state == SlotState::Marked)
            .count()
    };
    assert_eq!(marks(&g), 1);
    // Seat 1 swaps its hidden 4 (stand 3) with seat 0's hidden 2 (stand 0).
    act(
        &mut g,
        1,
        Action::SwapWires {
            card: 0,
            a: at(3, 1),
            b: at(0, 1),
        },
    )
    .unwrap();
    assert_eq!(marks(&g), 1, "the token stays on its wire");
    assert_eq!(g.stands[1][0].state, SlotState::Marked);
    for stand in &g.stands {
        assert!(stand.windows(2).all(|w| w[0].wire <= w[1].wire), "sorted");
    }
    assert_eq!(g.held(1, two), 2);
    assert_eq!(g.held(0, four), 2);
}

#[test]
fn swap_wires_refuses_bad_choices() {
    let mut g = swap_game();
    let swap = |a, b| Action::SwapWires { card: 0, a, b };
    assert!(
        act(&mut g, 0, swap(at(0, 0), at(0, 1))).is_err(),
        "one seat"
    );
    assert!(
        act(&mut g, 0, swap(at(0, 0), at(1, 9))).is_err(),
        "no such slot"
    );
    assert!(
        act(&mut g, 0, swap(at(0, 0), at(7, 0))).is_err(),
        "no such stand"
    );
    assert!(
        act(&mut g, 0, swap(at(7, 0), at(0, 0))).is_err(),
        "no such stand first"
    );
    assert!(
        act(
            &mut g,
            0,
            Action::SwapWires {
                card: 1,
                a: at(0, 0),
                b: at(1, 0)
            }
        )
        .is_err(),
        "a peek card"
    );
    assert_eq!(g.uses_left, vec![1, 1, 2]);
    // 6 hidden wires of 3 seats: 12 pairs of different seats.
    let n = count(&g.legal_actions(0), |a| {
        matches!(a, Action::SwapWires { .. })
    });
    assert_eq!(n, 12);
    act(&mut g, 0, swap(at(0, 0), at(2, 0))).unwrap();
    assert!(act(&mut g, 0, swap(at(0, 0), at(2, 0))).is_err(), "used up");
}

// --- peek ------------------------------------------------------------------

#[test]
fn peek_shows_one_wire_to_the_actor_only() {
    let mut g = three_rows(&config(THREE, "", &[(PEEK, 2)]));
    let three = wire(&g, "number:3");
    let legal = g.legal_actions(0);
    assert_eq!(count(&legal, |a| matches!(a, Action::Peek { .. })), 6);

    act(
        &mut g,
        0,
        Action::Peek {
            card: 0,
            target: at(1, 2),
        },
    )
    .unwrap();
    assert_eq!(
        g.peeks,
        vec![Peek {
            viewer: 0,
            target: at(1, 2)
        }]
    );
    assert_eq!(g.uses_left, vec![1]);
    assert_eq!((g.active, g.turn), (0, 0));
    let seen = g.view(0).stands[1][2];
    assert_eq!((seen.state, seen.wire), (SlotState::Hidden, Some(three)));
    assert_eq!(g.view(2).stands[1][2].wire, None);
    assert_eq!(g.view(1).stands[1][2].wire, Some(three), "the owner knew");
    // The log shows that it happened but not what was seen.
    assert_eq!(
        g.view(2).log,
        vec![Event::Peek {
            actor: 0,
            card: 0,
            target: at(1, 2)
        }]
    );
    let json = serde_json::to_string(&g.view(2).log).unwrap();
    assert!(!json.contains("\"wire\""), "{json}");
    // The deduction treats it as known, and a guess at it is a sure thing.
    let view = g.view(0);
    let k = Knowledge::new(&view);
    assert_eq!(k.slot(1, 2), SlotKnowledge::Known(three));
    assert!(k.consistent);
    // The same wire cannot be peeked at twice.
    assert!(act(
        &mut g,
        0,
        Action::Peek {
            card: 0,
            target: at(1, 2)
        }
    )
    .is_err());
    assert_eq!(
        count(&g.legal_actions(0), |a| matches!(a, Action::Peek { .. })),
        5
    );
    // Determinizing the viewer's view keeps the peek.
    let mut rng = Rng::seed_from_u64(3);
    let d = WireCoop::determinize(&view, &mut rng);
    assert_eq!(d.view(0), view);
    assert_eq!(d.peeks, g.peeks);
    // A sure hit, through the own 3 on the captain's second stand.
    guess_at(&mut g, 0, at(1, 2), "number:3").unwrap();
    assert_eq!(g.failures, 0);
    assert_eq!(g.stands[1][2].state, SlotState::Cut);
    assert_eq!(g.stands[3][0].state, SlotState::Cut);
    assert!(
        g.view(2).stands[1][2].wire.is_some(),
        "cut wires are public"
    );
}

#[test]
fn free_actions_leave_the_turn_with_the_actor() {
    let mut g = three_rows(&config(
        THREE,
        "",
        &[(PEEK, 1), (PARITY, 1), (COMPARE, 1), (SWAP, 1)],
    ));
    act(
        &mut g,
        0,
        Action::Peek {
            card: 0,
            target: at(1, 0),
        },
    )
    .unwrap();
    act(
        &mut g,
        0,
        Action::RevealParity {
            card: 1,
            target: at(2, 0),
        },
    )
    .unwrap();
    act(
        &mut g,
        0,
        Action::Compare {
            card: 2,
            a: at(1, 1),
            b: at(2, 1),
        },
    )
    .unwrap();
    act(
        &mut g,
        0,
        Action::SwapWires {
            card: 3,
            a: at(1, 2),
            b: at(2, 2),
        },
    )
    .unwrap();
    assert_eq!((g.active, g.turn, g.failures), (0, 0, 0));
    assert_eq!(g.to_act(), vec![0]);
    assert_eq!(g.log.len(), 4);
    // Only the other seats' views change nothing about who acts.
    assert!(g.legal_actions(1).is_empty());
    // Only a main action passes the turn.
    guess_at(&mut g, 0, at(1, 0), "number:1").unwrap();
    assert_eq!((g.active, g.turn), (1, 1));
}

// --- JSON ------------------------------------------------------------------

#[test]
fn new_actions_and_events_have_a_stable_json_shape() {
    let cases: Vec<(Action, &str)> = vec![
        (
            Action::Mark { own: at(0, 1) },
            r#"{"type":"mark","own":{"stand":0,"slot":1}}"#,
        ),
        (
            Action::Guess {
                target: at(1, 0),
                own: at(0, 1),
            },
            r#"{"type":"guess","target":{"stand":1,"slot":0},"own":{"stand":0,"slot":1}}"#,
        ),
        (
            dg(2, at(1, 3), at(0, 1), at(0, 2)),
            r#"{"type":"double_guess","card":2,"target":{"stand":1,"slot":3},"own":{"stand":0,"slot":1},"other":{"stand":0,"slot":2}}"#,
        ),
        (
            Action::DoubleDetector {
                a: at(1, 0),
                b: at(1, 2),
                own: at(0, 1),
            },
            r#"{"type":"double_detector","a":{"stand":1,"slot":0},"b":{"stand":1,"slot":2},"own":{"stand":0,"slot":1}}"#,
        ),
        (
            Action::Announce { own: at(2, 2) },
            r#"{"type":"announce","own":{"stand":2,"slot":2}}"#,
        ),
        (
            Action::RevealParity {
                card: 0,
                target: at(1, 2),
            },
            r#"{"type":"reveal_parity","card":0,"target":{"stand":1,"slot":2}}"#,
        ),
        (
            Action::Peek {
                card: 1,
                target: at(2, 0),
            },
            r#"{"type":"peek","card":1,"target":{"stand":2,"slot":0}}"#,
        ),
        (
            Action::Compare {
                card: 0,
                a: at(1, 0),
                b: at(2, 1),
            },
            r#"{"type":"compare","card":0,"a":{"stand":1,"slot":0},"b":{"stand":2,"slot":1}}"#,
        ),
        (
            Action::SwapWires {
                card: 0,
                a: at(1, 0),
                b: at(2, 1),
            },
            r#"{"type":"swap_wires","card":0,"a":{"stand":1,"slot":0},"b":{"stand":2,"slot":1}}"#,
        ),
    ];
    for (action, json) in cases {
        assert_eq!(serde_json::to_string(&action).unwrap(), json);
        assert_eq!(serde_json::from_str::<Action>(json).unwrap(), action);
    }
    let events = [
        Event::Mark {
            actor: 0,
            own: at(0, 1),
            wire: 2,
        },
        Event::Parity {
            actor: 0,
            card: 1,
            target: at(2, 3),
            modulus: 2,
            residue: None,
        },
        Event::Absorb { card: 0 },
        Event::Swap {
            actor: 0,
            card: 1,
            a: at(1, 2),
            b: at(0, 1),
        },
        Event::Announce {
            actor: 1,
            own: at(1, 0),
            wire: 3,
        },
        Event::DoubleGuess {
            actor: 1,
            target: at(0, 0),
            own: [Some(at(1, 0)), Some(at(3, 1))],
            wires: Some([1, 2]),
            hit: true,
            cut: Some(2),
            no_token: false,
        },
        Event::DoubleDetector {
            actor: 1,
            a: at(0, 0),
            b: at(0, 1),
            own: Some(at(1, 0)),
            wire: Some(3),
            hit: false,
            cut: None,
            no_token: true,
        },
    ];
    for e in events {
        let json = serde_json::to_string(&e).unwrap();
        assert_eq!(serde_json::from_str::<Event>(&json).unwrap(), e);
    }
    let json = serde_json::to_string(&Event::Absorb { card: 4 }).unwrap();
    assert_eq!(json, r#"{"type":"absorb","card":4}"#);
}

// --- every effect, every state -----------------------------------------------

fn all_cards() -> Vec<(&'static str, u32)> {
    vec![
        (PARITY, 2),
        (COMPARE, 2),
        (COMPARE_EQ, 1),
        (DOUBLE, 1),
        (FUSE, 1),
        (SWAP, 2),
        (PEEK, 2),
    ]
}

/// Plays a game with a mix of random and deduction bots (which use the
/// equipment) and calls `check` on every state.
fn walk(cfg: &Config, players: usize, seed: u64, mut check: impl FnMut(&WireCoop, u32)) {
    let mut g = WireCoop::new_game(cfg, players, seed).unwrap();
    let mut smart: Vec<DeductionAgent> = (0..players)
        .map(|p| DeductionAgent::with_samples(seed * 7 + p as u64, 8).with_threshold(0.9))
        .collect();
    let mut random: Vec<RandomAgent> = (0..players)
        .map(|p| RandomAgent::new(seed * 13 + p as u64))
        .collect();
    let mut coin = Rng::seed_from_u64(seed);
    let mut step = 0;
    while !g.is_over() {
        check(&g, step);
        let p = g.to_act()[0];
        let legal = g.legal_actions(p);
        let view = g.view(p);
        let action = if coin.below(3) == 0 {
            <RandomAgent as Agent<WireCoop>>::choose(&mut random[p], &view, &legal)
        } else {
            smart[p].choose(&view, &legal)
        };
        g.apply(&[(p, action)]).unwrap();
        step += 1;
        assert!(step < 800, "the game does not end");
    }
    check(&g, step);
}

fn check_state(g: &WireCoop, step: u32, rng: &mut Rng) {
    for p in 0..g.players {
        let view = g.view(p);
        let k = Knowledge::new(&view);
        assert!(
            k.consistent,
            "seat {p}, step {step}: the real state is consistent"
        );
        let mut real = Vec::new();
        for (i, v) in k.vars.iter().enumerate() {
            let truth = g.stands[v.stand][v.slot].wire;
            assert_ne!(
                k.domains[i] & bit(truth),
                0,
                "seat {p}, step {step}: domain"
            );
            real.push(truth);
        }
        assert!(
            k.fill_ok(&real),
            "seat {p}, step {step}: the real fill passes the facts"
        );
        if step.is_multiple_of(3) {
            let d = WireCoop::determinize(&view, rng);
            assert_eq!(d.view(p), view, "the view is reproduced");
            for stand in &d.stands {
                assert!(stand.windows(2).all(|w| w[0].wire <= w[1].wire), "sorted");
            }
            for (w, t) in d.wires.iter().enumerate() {
                let n = d.stands.iter().flatten().filter(|s| s.wire == w).count();
                assert_eq!(n, t.copies as usize);
            }
            // Peeks at wires that were cut or marked since are moot.
            let mine = |peeks: &[Peek]| -> Vec<(usize, usize)> {
                let mut v: Vec<(usize, usize)> = peeks
                    .iter()
                    .filter(|k| {
                        k.viewer == p
                            && g.stands[k.target.stand][k.target.slot].state == SlotState::Hidden
                    })
                    .map(|k| (k.target.stand, k.target.slot))
                    .collect();
                v.sort_unstable();
                v
            };
            assert_eq!(mine(&d.peeks), mine(&g.peeks));
        }
    }
    if step.is_multiple_of(5) && !g.is_over() {
        // Every legal action applies.
        let p = g.active;
        for a in g.legal_actions(p) {
            let mut g2 = g.clone();
            assert!(g2.apply(&[(p, a)]).is_ok(), "step {step}: {a:?}");
        }
    }
}

#[test]
fn deduction_stays_sound_with_every_effect_and_rule() {
    let mut rng = Rng::seed_from_u64(21);
    let mut seen = std::collections::BTreeSet::new();
    let setups: [(&str, usize); 7] = [
        ("example-basic", 2),
        ("example-basic", 3),
        ("example-basic", 4),
        ("example-blind-tokens", 4),
        ("example-ordered", 3),
        ("example-silent", 4),
        ("example-hazard", 5),
    ];
    for (id, players) in setups {
        let base = Config::builtin_mission(id).unwrap();
        let cfg = with_cards(base, &cards(&all_cards()));
        for seed in 0..8 {
            walk(&cfg, players, seed, |g, step| {
                check_state(g, step, &mut rng);
                if g.is_over() {
                    for e in &g.log {
                        let name = serde_json::to_value(e).unwrap()["type"]
                            .as_str()
                            .unwrap()
                            .to_string();
                        seen.insert(name);
                    }
                }
            });
        }
    }
    // The walks really exercised every effect and rule.
    for kind in [
        "mark",
        "parity",
        "compare",
        "double_guess",
        "double_detector",
        "absorb",
        "swap",
        "peek",
        "announce",
        "solo_cut",
    ] {
        assert!(
            seen.contains(kind),
            "no `{kind}` event in the walks: {seen:?}"
        );
    }
}

#[test]
fn games_with_equipment_always_end() {
    for id in [
        "example-countdown",
        "example-blind-tokens",
        "example-neutral",
    ] {
        let cfg = with_cards(Config::builtin_mission(id).unwrap(), &cards(&all_cards()));
        for players in [2usize, 3, 4] {
            for seed in 0..5 {
                if cfg.mission.players.min > players {
                    continue;
                }
                let mut g = WireCoop::new_game(&cfg, players, seed).unwrap();
                let mut agents: Vec<Box<dyn Agent<WireCoop>>> = (0..players)
                    .map(|p| {
                        Box::new(RandomAgent::new(seed + p as u64)) as Box<dyn Agent<WireCoop>>
                    })
                    .collect();
                engine::play(&mut g, &mut agents, 2000).unwrap();
                assert!(g.is_over());
            }
        }
    }
}
