//! The optional mission rules: `hidden_tokens`, `sequence`, `turn_limit`,
//! `no_solo_cut`, `face_up_start` and `communication`.

mod common;

use common::mission;
use engine::Game;
use wire_coop::knowledge::{Knowledge, SlotKnowledge};
use wire_coop::{
    Action, Config, Event, LossCause, MissionSet, Outcome, SlotState, WireCoop, WireError, WireId,
};

const SMALL: &str = r#"{"number:1": 2, "number:2": 2, "number:3": 2, "number:4": 2}"#;

fn wire(g: &WireCoop, key: &str) -> WireId {
    g.wires
        .iter()
        .position(|t| t.key == key)
        .expect("wire in play")
}

fn act(g: &mut WireCoop, action: Action) -> Result<(), WireError> {
    let p = g.active;
    g.apply(&[(p, action)])
}

fn guess(target: usize, slot: usize, wire: WireId) -> Action {
    Action::Guess { target, slot, wire }
}

fn rows_1234(cfg: &Config) -> WireCoop {
    let n = vec!["number:1", "number:2", "number:3", "number:4"];
    WireCoop::new_with_deal(cfg, &[n.clone(), n]).unwrap()
}

// --- hidden_tokens -------------------------------------------------------

#[test]
fn hidden_tokens_leave_a_wrong_guess_face_down() {
    let cfg = mission(
        SMALL,
        r#""failure_limit": 5, "rules": {"hidden_tokens": true}"#,
    );
    let mut g = rows_1234(&cfg);
    let (one, two) = (wire(&g, "number:1"), wire(&g, "number:2"));
    act(&mut g, guess(1, 1, one)).unwrap();
    assert_eq!(g.failures, 1);
    assert_eq!(g.rows[1][1].state, SlotState::Hidden, "no info token");
    let v = g.view(0);
    assert_eq!(v.rows[1][1].wire, None, "the wire stays secret");
    assert!(v.rules.hidden_tokens);
    // The claim is public, and so is the fact that the wire is not that type.
    assert!(matches!(
        v.log[0],
        Event::Guess { wire: Some(w), hit: false, .. } if w == one
    ));
    let k = Knowledge::new(&v);
    let SlotKnowledge::Unknown(i) = k.slot(1, 1) else {
        panic!("the wire is still unknown")
    };
    assert_eq!(k.domains[i] & (1u128 << one), 0, "it is not a 1");
    assert_ne!(k.domains[i] & (1u128 << two), 0);
    // The same wire can be tried again, and a right guess still cuts it.
    act(&mut g, guess(0, 0, one)).unwrap();
    act(&mut g, guess(1, 1, two)).unwrap();
    assert_eq!(g.rows[1][1].state, SlotState::Cut);
    assert_eq!(g.failures, 1);
}

#[test]
fn a_hazard_is_still_fatal_with_hidden_tokens() {
    let cfg = mission(
        r#"{"number:1": 2, "number:2": 2, "hazard:1.5": 1}"#,
        r#""rules": {"hidden_tokens": true}"#,
    );
    let mut g = WireCoop::new_with_deal(
        &cfg,
        &[
            vec!["number:1", "number:2"],
            vec!["number:1", "hazard:1.5", "number:2"],
        ],
    )
    .unwrap();
    let one = wire(&g, "number:1");
    act(&mut g, guess(1, 1, one)).unwrap();
    assert_eq!(
        g.outcome,
        Some(Outcome::Lost {
            cause: LossCause::Hazard
        })
    );
}

// --- sequence ------------------------------------------------------------

fn sequence_mission() -> Config {
    // 1s first, then 2s; the 3s are free.
    mission(
        r#"{"number:1": 2, "number:2": 2, "number:3": 2}"#,
        r#""failure_limit": 5, "rules": {"sequence": [[1], [2]]}"#,
    )
}

#[test]
fn a_sequence_opens_one_group_at_a_time() {
    let mut g = WireCoop::new_with_deal(
        &sequence_mission(),
        &[
            vec!["number:1", "number:2", "number:3"],
            vec!["number:1", "number:2", "number:3"],
        ],
    )
    .unwrap();
    let (one, two, three) = (
        wire(&g, "number:1"),
        wire(&g, "number:2"),
        wire(&g, "number:3"),
    );
    let named = |g: &WireCoop| -> Vec<WireId> {
        let mut w: Vec<WireId> = g
            .legal_actions(g.active)
            .iter()
            .filter_map(|a| match a {
                Action::Guess { wire, .. } => Some(*wire),
                _ => None,
            })
            .collect();
        w.sort_unstable();
        w.dedup();
        w
    };
    assert_eq!(named(&g), vec![one, three], "the 2s are locked");
    assert!(act(&mut g, guess(1, 1, two)).is_err());
    assert_eq!(g.turn, 0);
    // A free type can be cut at any time.
    act(&mut g, guess(1, 2, three)).unwrap();
    assert_eq!(g.failures, 0);
    assert_eq!(named(&g), vec![one], "seat 1 holds a 1 and a locked 2");
    // Cut both 1s: the 2s open.
    act(&mut g, guess(0, 0, one)).unwrap();
    assert_eq!(g.remaining(one), 0);
    assert_eq!(named(&g), vec![two], "group 2 is open now");
    act(&mut g, guess(1, 1, two)).unwrap();
    assert_eq!(g.outcome, Some(Outcome::Won));
}

#[test]
fn seats_holding_only_locked_wires_are_skipped() {
    let cfg = mission(
        r#"{"number:1": 2, "number:2": 2}"#,
        r#""rules": {"sequence": [[1], [2]]}"#,
    );
    let mut g = WireCoop::new_with_deal(
        &cfg,
        &[vec!["number:2", "number:2"], vec!["number:1", "number:1"]],
    )
    .unwrap();
    let (one, two) = (wire(&g, "number:1"), wire(&g, "number:2"));
    assert_eq!(g.active, 1, "seat 0 can only name the locked 2s");
    assert!(g.legal_actions(0).is_empty());
    // Solo cuts follow the sequence too.
    g.active = 0;
    assert!(act(&mut g, Action::SoloCut { wire: two }).is_err());
    g.active = 1;
    act(&mut g, Action::SoloCut { wire: one }).unwrap();
    assert_eq!(g.active, 0, "the 2s are open now");
    act(&mut g, Action::SoloCut { wire: two }).unwrap();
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
        let cfg = mission(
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
    let cfg = mission(
        r#"{"number:1": 2, "number:2": 2}"#,
        r#""failure_limit": 9, "rules": {"turn_limit": 2}"#,
    );
    let deal = || {
        WireCoop::new_with_deal(
            &cfg,
            &[vec!["number:1", "number:2"], vec!["number:1", "number:2"]],
        )
        .unwrap()
    };
    let mut g = deal();
    let (one, two) = (wire(&g, "number:1"), wire(&g, "number:2"));
    act(&mut g, guess(1, 0, two)).unwrap();
    assert_eq!(g.outcome, None);
    act(&mut g, guess(0, 0, two)).unwrap();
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
    act(&mut g, guess(1, 0, one)).unwrap();
    act(&mut g, guess(0, 1, two)).unwrap();
    assert_eq!(g.outcome, Some(Outcome::Won));
}

// --- no_solo_cut ---------------------------------------------------------

#[test]
fn no_solo_cut_matches_the_toggle() {
    let wires = r#"{"number:1": 2, "number:2": 2}"#;
    let deal = [vec!["number:1", "number:1"], vec!["number:2", "number:2"]];
    for extra in [
        r#""rules": {"no_solo_cut": true}"#,
        r#""toggles": {"solo_cut": false}"#,
    ] {
        let g = WireCoop::new_with_deal(&mission(wires, extra), &deal).unwrap();
        assert!(!g.toggles.solo_cut, "{extra}");
        assert!(g
            .legal_actions(0)
            .iter()
            .all(|a| !matches!(a, Action::SoloCut { .. })));
        assert!(!g.view(1).toggles.solo_cut);
    }
    let on = WireCoop::new_with_deal(&mission(wires, ""), &deal).unwrap();
    assert!(on.toggles.solo_cut);
}

// --- face_up_start -------------------------------------------------------

#[test]
fn face_up_wires_start_with_a_public_token() {
    let cfg = mission(r#"{"number": 4}"#, r#""setup": {"face_up_start": 2}"#);
    let g = WireCoop::new_game(&cfg, 4, 5).unwrap();
    for (p, row) in g.rows.iter().enumerate() {
        let marked = row.iter().filter(|s| s.state == SlotState::Marked).count();
        assert_eq!(marked, 2, "seat {p}");
        assert!(row.iter().all(|s| s.state != SlotState::Cut));
    }
    // Everybody sees them.
    for viewer in 0..4 {
        let v = g.view(viewer);
        for (p, row) in v.rows.iter().enumerate() {
            for (i, s) in row.iter().enumerate() {
                if g.rows[p][i].state == SlotState::Marked {
                    assert_eq!(s.wire, Some(g.rows[p][i].wire));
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
    let plain = WireCoop::new_game(&mission(r#"{"number": 4}"#, ""), 4, 5).unwrap();
    assert!(plain
        .rows
        .iter()
        .flatten()
        .all(|s| s.state == SlotState::Hidden));
}

#[test]
fn face_up_start_is_capped_by_the_row_length() {
    let cfg = mission(r#"{"number": 1}"#, r#""setup": {"face_up_start": 99}"#);
    let g = WireCoop::new_game(&cfg, 5, 1).unwrap();
    assert!(g
        .rows
        .iter()
        .flatten()
        .all(|s| s.state == SlotState::Marked));
    // Marked wires are still uncut: the game is not won yet.
    assert_eq!(g.outcome, None);
}

// --- communication -------------------------------------------------------

#[test]
fn every_player_may_announce_one_wire() {
    let cfg = mission(SMALL, r#""rules": {"communication": true}"#);
    let mut g = rows_1234(&cfg);
    let three = wire(&g, "number:3");
    let announce = |slot| Action::Announce { slot };
    let legal = g.legal_actions(0);
    for slot in 0..4 {
        assert!(legal.contains(&announce(slot)));
    }
    assert!(legal.iter().any(|a| matches!(a, Action::Guess { .. })));

    act(&mut g, announce(2)).unwrap();
    // A free action: the turn goes on.
    assert_eq!((g.active, g.turn), (0, 0));
    assert_eq!(g.to_act(), vec![0]);
    assert_eq!(g.rows[0][2].state, SlotState::Marked);
    assert_eq!(
        g.log,
        vec![Event::Announce {
            actor: 0,
            slot: 2,
            wire: three
        }]
    );
    assert_eq!(g.view(1).rows[0][2].wire, Some(three), "the others know it");
    assert_eq!(g.view(1).rows[0][1].wire, None);
    assert_eq!(g.view(0).announced, vec![true, false]);
    // Once per player.
    assert!(act(&mut g, announce(0)).is_err());
    assert!(g
        .legal_actions(0)
        .iter()
        .all(|a| !matches!(a, Action::Announce { .. })));
    // The announced wire is known to the deduction of the others.
    let view = g.view(1);
    let k = Knowledge::new(&view);
    assert_eq!(k.slot(0, 2), SlotKnowledge::Known(three));

    // Seat 1 may announce after the main action passes the turn.
    let two = wire(&g, "number:2");
    act(&mut g, guess(1, 0, two)).unwrap();
    assert_eq!(g.active, 1);
    act(&mut g, announce(3)).unwrap();
    assert_eq!(g.view(0).announced, vec![true, true]);
}

#[test]
fn announcements_need_the_mission_rule_and_a_face_down_wire() {
    let mut g = rows_1234(&mission(SMALL, ""));
    assert!(act(&mut g, Action::Announce { slot: 0 }).is_err());
    assert!(g
        .legal_actions(0)
        .iter()
        .all(|a| !matches!(a, Action::Announce { .. })));

    let cfg = mission(
        SMALL,
        r#""failure_limit": 5, "rules": {"communication": true}"#,
    );
    let mut g = rows_1234(&cfg);
    assert!(act(&mut g, Action::Announce { slot: 9 }).is_err());
    // A marked wire cannot be announced again.
    let (one, two) = (wire(&g, "number:1"), wire(&g, "number:2"));
    act(&mut g, guess(1, 3, one)).unwrap(); // wrong: p1's 4 gets a token
    act(&mut g, guess(0, 3, two)).unwrap(); // wrong: p0's 4 gets a token
    assert_eq!(g.active, 0);
    assert!(act(&mut g, Action::Announce { slot: 3 }).is_err());
}
