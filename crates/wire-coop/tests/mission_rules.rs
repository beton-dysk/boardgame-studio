//! The optional mission rules: `hidden_tokens`, `sequence`, `turn_limit`,
//! `no_solo_cut`, `face_up_start` and `communication`, on stands and with
//! own-wire guesses.

mod common;

use common::{act, at, bare, guess_at, wire};
use engine::Game;
use wire_coop::knowledge::{Knowledge, SlotKnowledge};
use wire_coop::{
    Action, Config, Event, LossCause, MissionSet, Outcome, SlotState, WireCoop, WireError, WireId,
};

const SMALL: &str = r#"{"number:1": 2, "number:2": 2, "number:3": 2, "number:4": 2}"#;

/// Two players (seat 0: stands 0 and 2, seat 1: stands 1 and 3); each seat
/// holds 1, 2, 3, 4, split over its two stands as `[1, 2]` and `[3, 4]`.
fn rows_1234(cfg: &Config) -> WireCoop {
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

/// The active seat acts.
fn act_now(g: &mut WireCoop, action: Action) -> Result<(), WireError> {
    let p = g.active;
    act(g, p, action)
}

// --- hidden_tokens -------------------------------------------------------

#[test]
fn hidden_tokens_leave_a_wrong_guess_face_down() {
    let cfg = bare(
        SMALL,
        r#""failure_limit": 5, "rules": {"hidden_tokens": true}"#,
    );
    let mut g = rows_1234(&cfg);
    let (one, two) = (wire(&g, "number:1"), wire(&g, "number:2"));
    let before = g.tokens_left.clone();
    // Seat 0 names its 1 at the 2 on stand 1.
    guess_at(&mut g, 0, at(1, 1), "number:1").unwrap();
    assert_eq!(g.failures, 1);
    assert_eq!(g.stands[1][1].state, SlotState::Hidden, "no info token");
    assert_eq!(g.tokens_left, before, "no token leaves the pool");
    let v = g.view(0);
    assert_eq!(v.stands[1][1].wire, None, "the wire stays secret");
    assert!(v.rules.hidden_tokens);
    // The claim is public, and so is the fact that the wire is not that type.
    assert!(matches!(
        v.log[0],
        Event::Guess { wire: Some(w), hit: false, no_token: false, .. } if w == one
    ));
    let k = Knowledge::new(&v);
    let SlotKnowledge::Unknown(i) = k.slot(1, 1) else {
        panic!("the wire is still unknown")
    };
    assert_eq!(k.domains[i] & (1u128 << one), 0, "it is not a 1");
    assert_ne!(k.domains[i] & (1u128 << two), 0);
    // The same wire can be tried again, and a right guess still cuts it.
    guess_at(&mut g, 1, at(0, 0), "number:1").unwrap();
    guess_at(&mut g, 0, at(1, 1), "number:2").unwrap();
    assert_eq!(g.stands[1][1].state, SlotState::Cut);
    assert_eq!(g.failures, 1);
}

#[test]
fn a_hazard_is_still_fatal_with_hidden_tokens() {
    let cfg = bare(
        r#"{"number:1": 2, "number:2": 2, "hazard:1.5": 1}"#,
        r#""rules": {"hidden_tokens": true}"#,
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
}

// --- sequence ------------------------------------------------------------

fn sequence_game() -> WireCoop {
    // 1s first, then 2s; the 3s are free.
    let cfg = bare(
        r#"{"number:1": 2, "number:2": 2, "number:3": 2}"#,
        r#""failure_limit": 5, "rules": {"sequence": [[1], [2]]}"#,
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

/// The types the active seat may name now (through its own wires).
fn named(g: &WireCoop) -> Vec<WireId> {
    let mut w: Vec<WireId> = g
        .legal_actions(g.active)
        .iter()
        .filter_map(|a| match a {
            Action::Guess { own, .. } => Some(g.stands[own.stand][own.slot].wire),
            _ => None,
        })
        .collect();
    w.sort_unstable();
    w.dedup();
    w
}

#[test]
fn a_sequence_opens_one_group_at_a_time() {
    let mut g = sequence_game();
    let (one, two, three) = (
        wire(&g, "number:1"),
        wire(&g, "number:2"),
        wire(&g, "number:3"),
    );
    assert_eq!(named(&g), vec![one, three], "the 2s are locked");
    // Naming the own 2 is refused.
    let locked = Action::Guess {
        target: at(1, 1),
        own: at(0, 1),
    };
    assert!(act_now(&mut g, locked).is_err());
    assert_eq!(g.turn, 0);
    // A free type can be cut at any time.
    guess_at(&mut g, 0, at(1, 2), "number:3").unwrap();
    assert_eq!(g.failures, 0);
    assert_eq!(named(&g), vec![one], "seat 1 holds a 1 and a locked 2");
    // Cut both 1s: the 2s open.
    guess_at(&mut g, 1, at(0, 0), "number:1").unwrap();
    assert_eq!(g.remaining(one), 0);
    assert_eq!(named(&g), vec![two], "group 2 is open now");
    guess_at(&mut g, 0, at(1, 1), "number:2").unwrap();
    assert_eq!(g.outcome, Some(Outcome::Won));
}

#[test]
fn seats_holding_only_locked_wires_are_skipped() {
    let cfg = bare(
        r#"{"number:1": 2, "number:2": 2}"#,
        r#""rules": {"sequence": [[1], [2]]}"#,
    );
    let mut g = WireCoop::new_with_deal(
        &cfg,
        2,
        &[
            vec!["number:2", "number:2"],
            vec!["number:1", "number:1"],
            vec![],
            vec![],
        ],
    )
    .unwrap();
    let (one, two) = (wire(&g, "number:1"), wire(&g, "number:2"));
    assert_eq!(g.active, 1, "seat 0 can only name the locked 2s");
    assert!(g.legal_actions(0).is_empty());
    // Solo cuts follow the sequence too.
    assert!(act(&mut g, 0, Action::SoloCut { wire: two }).is_err());
    act(&mut g, 1, Action::SoloCut { wire: one }).unwrap();
    assert_eq!(g.active, 0, "the 2s are open now");
    act(&mut g, 0, Action::SoloCut { wire: two }).unwrap();
    assert_eq!(g.outcome, Some(Outcome::Won));
}

#[test]
fn bad_sequences_are_rejected() {
    let cases = [
        (r#"{"sequence": [[99]]}"#, "not in play"),
        (r#"{"sequence": [["number:x"]]}"#, "not in play"),
        (r#"{"sequence": [[1], [1]]}"#, "twice"),
        (r#"{"sequence": [["hazard:1.5"]]}"#, "never cut"),
    ];
    for (rules, needle) in cases {
        let cfg = bare(
            r#"{"number:1": 2, "number:2": 2, "hazard:1.5": 1}"#,
            &format!(r#""rules": {rules}"#),
        );
        let e = WireCoop::new_game(&cfg, 2, 1).unwrap_err();
        assert!(matches!(e, WireError::Data(_)), "{e}");
        assert!(e.to_string().contains(needle), "{rules}: {e}");
    }
    let e = MissionSet::from_json(
        r#"[{"id": "a", "players": {"min": 2, "max": 3}, "wires": {"number": 1},
             "rules": {"sequence": [[1], []]}}]"#,
    )
    .unwrap_err();
    assert!(e.to_string().contains("empty group"), "{e}");
}

// --- turn_limit ----------------------------------------------------------

#[test]
fn the_turn_limit_loses_an_unwon_game() {
    let cfg = bare(
        r#"{"number:1": 2, "number:2": 2}"#,
        r#""failure_limit": 9, "rules": {"turn_limit": 2}"#,
    );
    let deal = || {
        WireCoop::new_with_deal(
            &cfg,
            2,
            &[
                vec!["number:1", "number:2"],
                vec!["number:1", "number:2"],
                vec![],
                vec![],
            ],
        )
        .unwrap()
    };
    let mut g = deal();
    // Two misses: each seat names its 2 at the other seat's 1.
    guess_at(&mut g, 0, at(1, 0), "number:2").unwrap();
    assert_eq!(g.outcome, None);
    guess_at(&mut g, 1, at(0, 0), "number:2").unwrap();
    assert_eq!(
        g.outcome,
        Some(Outcome::Lost {
            cause: LossCause::TurnLimit
        })
    );
    assert_eq!(g.failures, 2);
    assert!(g.legal_actions(g.active).is_empty());

    // Winning with the last allowed action is a win.
    let mut g = deal();
    guess_at(&mut g, 0, at(1, 0), "number:1").unwrap();
    guess_at(&mut g, 1, at(0, 1), "number:2").unwrap();
    assert_eq!(g.outcome, Some(Outcome::Won));
}

// --- no_solo_cut ---------------------------------------------------------

#[test]
fn no_solo_cut_matches_the_toggle() {
    let wires = r#"{"number:1": 2, "number:2": 2}"#;
    let deal = [
        vec!["number:1", "number:1"],
        vec!["number:2", "number:2"],
        vec![],
        vec![],
    ];
    for extra in [
        r#""rules": {"no_solo_cut": true}"#,
        r#""toggles": {"solo_cut": false}"#,
    ] {
        let g = WireCoop::new_with_deal(&bare(wires, extra), 2, &deal).unwrap();
        assert!(!g.toggles.solo_cut, "{extra}");
        assert!(g
            .legal_actions(0)
            .iter()
            .all(|a| !matches!(a, Action::SoloCut { .. })));
        assert!(!g.view(1).toggles.solo_cut);
    }
    let on = WireCoop::new_with_deal(&bare(wires, ""), 2, &deal).unwrap();
    assert!(on.toggles.solo_cut);
    assert!(on
        .legal_actions(0)
        .iter()
        .any(|a| matches!(a, Action::SoloCut { .. })));
}

// --- face_up_start -------------------------------------------------------

#[test]
fn face_up_wires_start_with_a_public_token() {
    let cfg = bare(r#"{"number": 4}"#, r#""setup": {"face_up_start": 2}"#);
    let g = WireCoop::new_game(&cfg, 4, 5).unwrap();
    for (s, stand) in g.stands.iter().enumerate() {
        let marked = stand
            .iter()
            .filter(|x| x.state == SlotState::Marked)
            .count();
        assert_eq!(marked, 2, "stand {s}");
        assert!(stand.iter().all(|x| x.state != SlotState::Cut));
    }
    // Face-up wires took their tokens from the one pool.
    let taken: u32 = (0..g.wires.len())
        .map(|w| wire_coop::TOKENS_PER_VALUE - g.tokens_left[w])
        .sum();
    assert_eq!(taken, 8, "two tokens per stand");
    // Everybody sees them.
    for viewer in 0..4 {
        let v = g.view(viewer);
        for (s, stand) in v.stands.iter().enumerate() {
            for (i, x) in stand.iter().enumerate() {
                if g.stands[s][i].state == SlotState::Marked {
                    assert_eq!(x.wire, Some(g.stands[s][i].wire));
                }
            }
        }
    }
    // The deal is reproducible, and the bot's deduction accepts the start.
    assert_eq!(g, WireCoop::new_game(&cfg, 4, 5).unwrap());
    for p in 0..4 {
        assert!(Knowledge::new(&g.view(p)).consistent);
    }
    // Without the option nothing starts face up.
    let plain = WireCoop::new_game(&bare(r#"{"number": 4}"#, ""), 4, 5).unwrap();
    assert!(plain
        .stands
        .iter()
        .flatten()
        .all(|s| s.state == SlotState::Hidden));
}

#[test]
fn face_up_start_is_capped_by_the_stand_size() {
    let cfg = bare(r#"{"number": 1}"#, r#""setup": {"face_up_start": 99}"#);
    let g = WireCoop::new_game(&cfg, 5, 1).unwrap();
    assert!(g
        .stands
        .iter()
        .flatten()
        .all(|s| s.state == SlotState::Marked));
    // Marked wires are still uncut: the game is not won yet.
    assert_eq!(g.outcome, None);
}

#[test]
fn face_up_wires_stop_when_the_pool_of_a_value_is_empty() {
    // Four copies of 1 on four stands: only two can get a token.
    let cfg = bare(r#"{"number:1": 4}"#, r#""setup": {"face_up_start": 1}"#);
    let g = WireCoop::new_game(&cfg, 4, 3).unwrap();
    let marked = g
        .stands
        .iter()
        .flatten()
        .filter(|s| s.state == SlotState::Marked)
        .count();
    assert_eq!(marked, 2, "two tokens per value for the whole game");
    assert_eq!(g.tokens_left[wire(&g, "number:1")], 0);
}

// --- communication -------------------------------------------------------

#[test]
fn every_player_may_announce_one_wire() {
    let cfg = bare(SMALL, r#""rules": {"communication": true}"#);
    let mut g = rows_1234(&cfg);
    let three = wire(&g, "number:3");
    let announce = |own| Action::Announce { own };
    let legal = g.legal_actions(0);
    for stand in [0, 2] {
        for slot in 0..2 {
            assert!(legal.contains(&announce(at(stand, slot))));
        }
    }
    assert!(legal.iter().any(|a| matches!(a, Action::Guess { .. })));

    // Seat 0 announces its 3 on stand 2.
    act(&mut g, 0, announce(at(2, 0))).unwrap();
    // A free action: the turn goes on.
    assert_eq!((g.active, g.turn), (0, 0));
    assert_eq!(g.to_act(), vec![0]);
    assert_eq!(g.stands[2][0].state, SlotState::Marked);
    assert_eq!(
        g.log,
        vec![Event::Announce {
            actor: 0,
            own: at(2, 0),
            wire: three
        }]
    );
    assert_eq!(
        g.view(1).stands[2][0].wire,
        Some(three),
        "the others know it"
    );
    assert_eq!(g.view(1).stands[2][1].wire, None);
    assert_eq!(g.view(0).announced, vec![true, false]);
    // The announcement took a token from the pool.
    assert_eq!(g.tokens_left[three], 1);
    // Once per player.
    assert!(act(&mut g, 0, announce(at(0, 0))).is_err());
    assert!(g
        .legal_actions(0)
        .iter()
        .all(|a| !matches!(a, Action::Announce { .. })));
    // The announced wire is known to the deduction of the others.
    let view = g.view(1);
    let k = Knowledge::new(&view);
    assert_eq!(k.slot(2, 0), SlotKnowledge::Known(three));

    // Seat 1 may announce after the main action passes the turn.
    guess_at(&mut g, 0, at(1, 0), "number:2").unwrap();
    assert_eq!(g.active, 1);
    act(&mut g, 1, announce(at(3, 1))).unwrap();
    assert_eq!(g.view(0).announced, vec![true, true]);
}

#[test]
fn announcements_need_the_mission_rule_and_a_face_down_wire() {
    let mut g = rows_1234(&bare(SMALL, ""));
    assert!(act(&mut g, 0, Action::Announce { own: at(0, 0) }).is_err());
    assert!(g
        .legal_actions(0)
        .iter()
        .all(|a| !matches!(a, Action::Announce { .. })));

    let cfg = bare(
        SMALL,
        r#""failure_limit": 5, "rules": {"communication": true}"#,
    );
    let mut g = rows_1234(&cfg);
    assert!(act(&mut g, 0, Action::Announce { own: at(9, 9) }).is_err());
    // Only an own wire: not one of the other seat.
    assert!(act(&mut g, 0, Action::Announce { own: at(1, 0) }).is_err());
    // A marked wire cannot be announced again.
    guess_at(&mut g, 0, at(3, 1), "number:1").unwrap(); // wrong: seat 1's 4 gets a token
    guess_at(&mut g, 1, at(2, 1), "number:1").unwrap(); // wrong: seat 0's 4 gets a token
    assert_eq!(g.active, 0);
    assert!(act(&mut g, 0, Action::Announce { own: at(2, 1) }).is_err());
    // The own wire a guess named stays face down and may be announced.
    assert_eq!(g.stands[0][0].state, SlotState::Hidden);
    act(&mut g, 0, Action::Announce { own: at(0, 0) }).unwrap();
}
