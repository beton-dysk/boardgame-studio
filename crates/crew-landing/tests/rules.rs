//! Every rule and loss cause of the base game.

use crew_landing::{
    Action, ApproachSpace, CrewError, CrewLanding, LossCause, Outcome, Phase, RandomAgent,
    Scenario, Slot, COPILOT, PILOT, PLANE_SUPPLY,
};
use engine::{play, Agent, Game, PlayerId, Rng};

/// A clear approach of `spaces` spaces and `rounds` rounds without tokens.
fn scenario(spaces: usize, rounds: usize) -> Scenario {
    let mut s = Scenario::default();
    s.approach.spaces = vec![ApproachSpace::default(); spaces];
    s.altitude.spaces = vec![Default::default(); rounds];
    s
}

/// The space `position` steps from the start.
fn space(s: &mut Scenario, position: usize) -> &mut ApproachSpace {
    let i = s.approach.spaces.len() - 1 - position;
    &mut s.approach.spaces[i]
}

fn start(s: &Scenario) -> CrewLanding {
    CrewLanding::new_game(s, 2, 1).unwrap()
}

/// A game on a clear approach of 7 spaces and 7 rounds.
fn clear() -> CrewLanding {
    start(&scenario(7, 7))
}

fn action(die: u8, value: u8, slot: Slot) -> Action {
    Action::Place { die, value, slot }
}

/// Places a die of `value` for `seat`, whatever was rolled. Both seats keep
/// spare dice, so the round does not end.
fn put(game: &mut CrewLanding, seat: PlayerId, value: u8, slot: Slot) {
    game.board_mut().turn = seat;
    game.set_dice(seat, &[value, 1, 1, 1]);
    game.set_dice(1 - seat, &[1, 1, 1, 1]);
    game.apply(&[(seat, action(value, value, slot))])
        .unwrap_or_else(|e| panic!("{e}: {value} on {slot:?}"));
}

/// Places the very last die of the round, which ends it.
fn put_last(game: &mut CrewLanding, seat: PlayerId, value: u8, slot: Slot) {
    game.board_mut().turn = seat;
    game.set_dice(seat, &[value]);
    game.set_dice(1 - seat, &[]);
    game.apply(&[(seat, action(value, value, slot))])
        .unwrap_or_else(|e| panic!("{e}: {value} on {slot:?}"));
}

fn engines(game: &mut CrewLanding, pilot: u8, copilot: u8) {
    put(game, PILOT, pilot, Slot::Engines);
    put(game, COPILOT, copilot, Slot::Engines);
}

fn axis(game: &mut CrewLanding, pilot: u8, copilot: u8) {
    put(game, PILOT, pilot, Slot::Axis);
    put(game, COPILOT, copilot, Slot::Axis);
}

/// Fills the mandatory slots without tilting or moving, then ends the round.
fn quiet_round(game: &mut CrewLanding) {
    axis(game, 3, 3);
    engines(game, 1, 1);
    put_last(game, PILOT, 1, Slot::Radio);
}

fn cause(game: &CrewLanding) -> Option<LossCause> {
    match game.outcome() {
        Some(Outcome::Loss { cause, .. }) => Some(*cause),
        _ => None,
    }
}

// Scenario and setup.

#[test]
fn scenario_json_uses_the_card_forge_field_names() {
    let json = r#"{
        "approach": {"name": "A", "code": "AAA", "color": "red", "modules": ["wind"],
            "spaces": [{"planes": 1, "trafficDice": 2, "turns": [false, false, false, false, false]},
                       {"alarm": true, "turns": [false, true, true, false, false]}]},
        "altitude": {"code": "B", "copilotLands": true,
            "spaces": [{"reroll": true, "badVisibility": true}, {"turbulence": true}]}
    }"#;
    let s = Scenario::from_json(json).unwrap();
    // Index 0 is the airport, the last entry the start.
    assert_eq!(s.airport(), 1);
    assert_eq!(s.space(1).traffic_dice, 2);
    assert!(s.space(0).alarm);
    // No arrow at all means no restriction.
    assert!((-2..=2).all(|a| s.space(1).allows_axis(a)));
    assert!(s.space(0).allows_axis(-1) && !s.space(0).allows_axis(1));
    assert!(s.altitude.copilot_lands && s.altitude.spaces[0].reroll);
    let again = Scenario::from_json(&serde_json::to_string(&s).unwrap()).unwrap();
    assert_eq!(s, again);
}

#[test]
fn invalid_scenarios_are_rejected() {
    assert!(Scenario::default().validate().is_ok());
    assert!(scenario(1, 7).validate().is_err());
    assert!(scenario(7, 13).validate().is_err());
    let mut s = scenario(7, 7);
    space(&mut s, 0).planes = 4;
    assert!(s.validate().is_err());
    let mut s = scenario(7, 7);
    s.approach.spaces.iter_mut().for_each(|a| a.planes = 2);
    assert!(matches!(
        CrewLanding::new_game(&s, 2, 0),
        Err(CrewError::Scenario(_))
    ));
    assert!(Scenario::from_json(r#"{"approach": {}, "altitude": {}, "extra": 1}"#).is_err());
}

#[test]
fn take_off_and_wrong_player_counts_are_refused() {
    let mut s = Scenario::default();
    s.approach.take_off = true;
    assert!(matches!(
        CrewLanding::new_game(&s, 2, 0),
        Err(CrewError::Unsupported(_))
    ));
    assert!(matches!(
        CrewLanding::new_game(&Scenario::default(), 3, 0),
        Err(CrewError::PlayerCount(3))
    ));
}

#[test]
fn altitude_names_the_first_player() {
    let mut s = scenario(7, 7);
    assert_eq!(
        (0..7).map(|r| s.first_player(r)).collect::<Vec<_>>(),
        [0, 1, 0, 1, 0, 1, 0]
    );
    s.altitude.copilot_lands = true;
    assert_eq!(s.first_player(0), COPILOT);
    assert_eq!(s.first_player(6), COPILOT);

    let mut game = start(&scenario(7, 7));
    assert_eq!(game.to_act(), [PILOT]);
    quiet_round(&mut game);
    assert_eq!(game.board().round, 1);
    assert_eq!(game.to_act(), [COPILOT]);
}

#[test]
fn reroll_tokens_arrive_with_their_round() {
    let mut s = scenario(7, 7);
    s.altitude.spaces[0].reroll = true;
    s.altitude.spaces[2].reroll = true;
    let mut game = start(&s);
    assert_eq!(game.board().reroll_tokens, 1);
    quiet_round(&mut game);
    assert_eq!(game.board().reroll_tokens, 1);
    quiet_round(&mut game);
    assert_eq!(game.board().reroll_tokens, 2);
}

// Turn order, hidden dice and coffee.

#[test]
fn seats_alternate_with_one_die_each() {
    let mut game = clear();
    for placed in 0..8 {
        let seat = placed % 2;
        assert_eq!(game.to_act(), [seat]);
        assert!(game.legal_actions(1 - seat).is_empty());
        let action = game.legal_actions(seat)[0].clone();
        assert_eq!(game.dice(seat).len(), 4 - placed / 2);
        game.apply(&[(seat, action)]).unwrap();
        if game.is_over() {
            return;
        }
    }
}

#[test]
fn illegal_joint_actions_are_rejected() {
    let mut game = clear();
    game.set_dice(PILOT, &[3, 3, 3, 3]);
    let ok = action(3, 3, Slot::Radio);
    assert_eq!(
        game.apply(&[(COPILOT, ok.clone())]),
        Err(CrewError::IllegalAction)
    );
    // Not in hand, and changed without coffee.
    for bad in [action(4, 4, Slot::Radio), action(3, 4, Slot::Radio)] {
        assert_eq!(game.apply(&[(PILOT, bad)]), Err(CrewError::IllegalAction));
    }
    assert!(game.apply(&[(PILOT, ok)]).is_ok());
}

#[test]
fn partner_dice_are_hidden_and_placed_dice_public() {
    let mut game = clear();
    game.set_dice(PILOT, &[6, 2, 4, 1]);
    game.apply(&[(PILOT, action(4, 4, Slot::Radio))]).unwrap();
    let view = game.view(COPILOT);
    assert_eq!(view.partner_dice, 3);
    assert_eq!(view.dice, game.dice(COPILOT));
    assert_eq!(view.board.die_on(PILOT, Slot::Radio), Some(4));
    let json = serde_json::to_value(&view).unwrap();
    assert!(json.get("hands").is_none() && json.get("rng").is_none());

    // Changing the hidden dice does not change the view.
    game.set_dice(PILOT, &[5, 5, 5]);
    assert_eq!(game.view(COPILOT), view);

    let mut rng = Rng::seed_from_u64(3);
    let guess = CrewLanding::determinize(&view, &mut rng);
    assert_eq!(guess.view(COPILOT), view);
    assert_eq!(guess.dice(PILOT).len(), 3);
    assert_eq!(guess.to_act(), game.to_act());
    let other = CrewLanding::determinize(&view, &mut rng);
    assert_ne!(guess.dice(PILOT), other.dice(PILOT));
}

#[test]
fn coffee_changes_a_die_without_wrapping() {
    let mut game = clear();
    game.board_mut().coffee = 2;
    game.set_dice(PILOT, &[3, 3, 3, 6]);
    let legal = game.legal_actions(PILOT);
    let values = |die| {
        let mut v: Vec<u8> = legal
            .iter()
            .filter_map(|a| match *a {
                Action::Place {
                    die: d,
                    value,
                    slot: Slot::Radio,
                } if d == die => Some(value),
                _ => None,
            })
            .collect();
        v.sort_unstable();
        v
    };
    assert_eq!(values(3), [1, 2, 3, 4, 5]);
    assert_eq!(values(6), [4, 5, 6]);
    game.apply(&[(PILOT, action(3, 1, Slot::Radio))]).unwrap();
    assert_eq!(game.board().coffee, 0);
    assert_eq!(game.board().die_on(PILOT, Slot::Radio), Some(1));
}

#[test]
fn concentration_makes_coffee_up_to_three() {
    let mut game = clear();
    for (seat, total) in [(PILOT, 1), (COPILOT, 2), (PILOT, 3)] {
        put(&mut game, seat, 5, Slot::Concentration);
        assert_eq!(game.board().coffee, total);
    }
    // All three slots are taken now.
    assert!(!game.board().accepts(COPILOT, Slot::Concentration, 5));
    game.board_mut().placed.clear();
    put(&mut game, COPILOT, 2, Slot::Concentration);
    assert_eq!(game.board().coffee, 3);
}

#[test]
fn a_reroll_token_lets_both_seats_reroll_any_dice() {
    let mut s = scenario(7, 7);
    s.altitude.spaces[0].reroll = true;
    let mut game = start(&s);
    game.set_dice(PILOT, &[2, 2, 5, 5]);
    game.set_dice(COPILOT, &[1, 3, 4, 6]);
    game.apply(&[(PILOT, Action::SpendReroll)]).unwrap();
    assert_eq!(game.board().reroll_tokens, 0);
    assert_eq!(game.board().phase, Phase::Reroll);
    assert_eq!(game.to_act(), [PILOT, COPILOT]);
    // Distinct sub-multisets of {2, 2, 5, 5} and of four distinct faces.
    assert_eq!(game.legal_actions(PILOT).len(), 9);
    assert_eq!(game.legal_actions(COPILOT).len(), 16);
    game.apply(&[
        (PILOT, Action::Reroll { dice: vec![5] }),
        (COPILOT, Action::Reroll { dice: vec![] }),
    ])
    .unwrap();
    assert_eq!(game.dice(PILOT).len(), 4);
    assert!(game.dice(PILOT).iter().filter(|&&d| d == 2).count() >= 2);
    assert_eq!(game.dice(COPILOT), [1, 3, 4, 6]);
    // Back to the same turn, with no token left.
    assert_eq!(game.to_act(), [PILOT]);
    assert!(!game.legal_actions(PILOT).contains(&Action::SpendReroll));
}

#[test]
fn a_reroll_skips_a_seat_without_dice() {
    let mut game = clear();
    game.board_mut().reroll_tokens = 1;
    game.board_mut().turn = COPILOT;
    game.set_dice(PILOT, &[]);
    game.set_dice(COPILOT, &[4]);
    game.apply(&[(COPILOT, Action::SpendReroll)]).unwrap();
    assert_eq!(game.to_act(), [COPILOT]);
}

// Slots.

#[test]
fn slots_have_colour_and_value_limits() {
    let game = clear();
    let board = game.board();
    let allowed = |seat, slot| {
        (1..=6)
            .filter(|&v| board.accepts(seat, slot, v))
            .collect::<Vec<u8>>()
    };
    let any = [1, 2, 3, 4, 5, 6];
    for seat in [PILOT, COPILOT] {
        for slot in [Slot::Axis, Slot::Engines, Slot::Radio, Slot::Concentration] {
            assert_eq!(allowed(seat, slot), any);
        }
    }
    assert_eq!(allowed(PILOT, Slot::Gear(0)), [1, 2]);
    assert_eq!(allowed(PILOT, Slot::Gear(1)), [3, 4]);
    assert_eq!(allowed(PILOT, Slot::Gear(2)), [5, 6]);
    assert_eq!(allowed(COPILOT, Slot::Flaps(0)), [1, 2]);
    assert_eq!(allowed(PILOT, Slot::Brakes(0)), [2]);
    assert!(allowed(COPILOT, Slot::Gear(0)).is_empty());
    assert!(allowed(COPILOT, Slot::Brakes(0)).is_empty());
    assert!(allowed(PILOT, Slot::Flaps(0)).is_empty());
}

#[test]
fn radio_has_one_pilot_and_two_copilot_slots() {
    let mut game = clear();
    put(&mut game, PILOT, 1, Slot::Radio);
    assert!(!game.board().accepts(PILOT, Slot::Radio, 1));
    put(&mut game, COPILOT, 1, Slot::Radio);
    assert!(game.board().accepts(COPILOT, Slot::Radio, 1));
    put(&mut game, COPILOT, 1, Slot::Radio);
    assert!(!game.board().accepts(COPILOT, Slot::Radio, 1));
}

#[test]
fn gear_deploys_in_any_order_and_moves_the_blue_marker() {
    let mut game = clear();
    assert_eq!(game.board().blue_marker(), 4);
    put(&mut game, PILOT, 6, Slot::Gear(2));
    put(&mut game, PILOT, 3, Slot::Gear(1));
    assert_eq!(game.board().gear, [false, true, true]);
    assert_eq!(game.board().blue_marker(), 6);
    // Replaying a deployed gear does nothing.
    game.board_mut().placed.clear();
    put(&mut game, PILOT, 4, Slot::Gear(1));
    assert_eq!(game.board().blue_marker(), 6);
    put(&mut game, PILOT, 1, Slot::Gear(0));
    assert_eq!(game.board().blue_marker(), 7);
}

#[test]
fn flaps_deploy_top_down_and_move_the_orange_marker() {
    let mut game = clear();
    assert_eq!(game.board().orange_marker(), 8);
    assert!(!game.board().accepts(COPILOT, Slot::Flaps(1), 2));
    for (i, value) in [2, 2, 5, 6].into_iter().enumerate() {
        put(&mut game, COPILOT, value, Slot::Flaps(i as u8));
    }
    assert_eq!(game.board().flaps, 4);
    assert_eq!(game.board().orange_marker(), 12);
    game.board_mut().placed.clear();
    put(&mut game, COPILOT, 1, Slot::Flaps(0));
    assert_eq!(game.board().flaps, 4);
}

#[test]
fn brakes_deploy_two_four_six() {
    let mut game = clear();
    assert_eq!(game.board().brake_marker(), 0);
    assert!(!game.board().accepts(PILOT, Slot::Brakes(1), 4));
    for (i, value) in [2, 4, 6].into_iter().enumerate() {
        put(&mut game, PILOT, value, Slot::Brakes(i as u8));
        assert_eq!(game.board().brake_marker(), value);
    }
}

#[test]
fn radio_counts_the_current_space_as_one() {
    let mut s = scenario(5, 7);
    space(&mut s, 0).planes = 1;
    space(&mut s, 1).planes = 2;
    let mut game = start(&s);
    put(&mut game, PILOT, 2, Slot::Radio);
    assert_eq!(game.board().planes, [1, 1, 0, 0, 0]);
    put(&mut game, COPILOT, 1, Slot::Radio);
    assert_eq!(game.board().planes, [0, 1, 0, 0, 0]);
    // An empty space, then a distance beyond the airport: no effect.
    put(&mut game, COPILOT, 3, Slot::Radio);
    game.board_mut().placed.clear();
    put(&mut game, PILOT, 6, Slot::Radio);
    assert_eq!(game.board().planes, [0, 1, 0, 0, 0]);
    assert_eq!(game.outcome(), None);
}

// Traffic.

#[test]
fn traffic_dice_add_planes_at_the_rolled_distance() {
    let mut s = scenario(12, 7);
    space(&mut s, 0).traffic_dice = 1;
    let mut seen = [false; 6];
    for seed in 0..200 {
        let game = CrewLanding::new_game(&s, 2, seed).unwrap();
        let planes = &game.board().planes;
        assert_eq!(planes.iter().sum::<u8>(), 1);
        seen[planes.iter().position(|&p| p == 1).unwrap()] = true;
    }
    assert_eq!(seen, [true; 6]);
}

#[test]
fn traffic_stops_at_the_airport_and_at_the_supply() {
    let mut s = scenario(2, 7);
    space(&mut s, 0).traffic_dice = 3;
    for seed in 0..50 {
        let game = CrewLanding::new_game(&s, 2, seed).unwrap();
        assert_eq!(game.board().planes.iter().sum::<u8>(), 3);
    }
    let mut s = scenario(12, 7);
    s.approach.spaces.iter_mut().for_each(|a| a.planes = 1);
    space(&mut s, 0).traffic_dice = 3;
    let game = start(&s);
    assert_eq!(game.board().planes.iter().sum::<u8>(), PLANE_SUPPLY);
}

#[test]
fn traffic_is_rolled_each_round_for_the_current_space_only() {
    let mut s = scenario(7, 7);
    space(&mut s, 0).traffic_dice = 2;
    space(&mut s, 1).traffic_dice = 3;
    let mut game = start(&s);
    let total = |g: &CrewLanding| g.board().planes.iter().sum::<u8>();
    assert_eq!(total(&game), 2);
    // Staying rolls again.
    quiet_round(&mut game);
    assert_eq!(total(&game), 4);
    // Crossing position 1 with two spaces does not roll for it.
    game.board_mut().planes = vec![0; 7];
    axis(&mut game, 3, 3);
    engines(&mut game, 6, 4);
    put_last(&mut game, PILOT, 1, Slot::Concentration);
    assert_eq!(game.board().position, 2);
    assert_eq!(total(&game), 0);
}

// Axis.

#[test]
fn axis_tilts_toward_the_higher_die() {
    let mut game = clear();
    axis(&mut game, 5, 3);
    assert_eq!(game.board().axis, -2);
    game.board_mut().placed.clear();
    // Order of placement does not matter; equal dice keep the tilt.
    put(&mut game, COPILOT, 4, Slot::Axis);
    put(&mut game, PILOT, 4, Slot::Axis);
    assert_eq!(game.board().axis, -2);
    game.board_mut().placed.clear();
    axis(&mut game, 1, 5);
    assert_eq!(game.board().axis, 2);
    assert_eq!(game.outcome(), None);
}

#[test]
fn axis_at_three_spins() {
    for (pilot, copilot) in [(4, 1), (1, 4), (6, 1)] {
        let mut game = clear();
        axis(&mut game, pilot, copilot);
        assert_eq!(cause(&game), Some(LossCause::Spin));
        assert!(game.is_over() && game.to_act().is_empty());
        assert_eq!(game.scores(), [0, 0]);
    }
}

// Engines.

#[test]
fn speed_against_the_markers_moves_the_plane() {
    for (pilot, copilot, spaces) in [(1, 3, 0), (2, 3, 1), (3, 4, 1), (4, 4, 1), (6, 4, 2)] {
        let mut game = clear();
        engines(&mut game, pilot, copilot);
        assert_eq!(game.board().position, spaces, "{pilot}+{copilot}");
    }
}

#[test]
fn deployed_gear_and_flaps_slow_the_plane() {
    let mut game = clear();
    game.board_mut().gear = [true, false, false];
    engines(&mut game, 2, 3);
    assert_eq!(game.board().position, 0);

    let mut game = clear();
    game.board_mut().flaps = 2;
    engines(&mut game, 6, 4);
    assert_eq!(game.board().position, 1);
}

#[test]
fn advancing_from_a_space_with_a_plane_collides() {
    let mut s = scenario(7, 7);
    space(&mut s, 0).planes = 1;
    let mut game = start(&s);
    engines(&mut game, 1, 1);
    assert_eq!(game.outcome(), None, "standing still is safe");
    game.board_mut().placed.clear();
    engines(&mut game, 3, 3);
    assert_eq!(cause(&game), Some(LossCause::Collision));

    // The space crossed by a double move counts too, the destination not.
    for (at, lost) in [(1, true), (2, false)] {
        let mut s = scenario(7, 7);
        space(&mut s, at).planes = 1;
        let mut game = start(&s);
        engines(&mut game, 6, 6);
        assert_eq!(cause(&game) == Some(LossCause::Collision), lost);
    }
}

#[test]
fn advancing_past_the_airport_overshoots() {
    let mut game = clear();
    game.board_mut().position = 6;
    engines(&mut game, 3, 3);
    assert_eq!(cause(&game), Some(LossCause::Overshoot));

    let mut game = clear();
    game.board_mut().position = 5;
    engines(&mut game, 6, 6);
    assert_eq!(cause(&game), Some(LossCause::Overshoot));
}

#[test]
fn turns_bind_every_space_left_or_crossed() {
    let only_left = [true, true, false, false, false];
    // (restricted position, speed die, lost)
    for (at, die, lost) in [
        (0, 3, true),  // leaving the current space
        (0, 1, false), // not moving
        (1, 3, false), // entering is free
        (1, 6, true),  // crossing with a double move
        (2, 6, false), // destination of a double move
    ] {
        let mut s = scenario(7, 7);
        space(&mut s, at).turns = only_left;
        let mut game = start(&s);
        engines(&mut game, die, die);
        assert_eq!(cause(&game) == Some(LossCause::Turn), lost, "{at} {die}");
    }
    // The same space with an allowed tilt.
    let mut s = scenario(7, 7);
    space(&mut s, 0).turns = only_left;
    let mut game = start(&s);
    axis(&mut game, 4, 3);
    engines(&mut game, 3, 3);
    assert_eq!(game.outcome(), None);
    assert_eq!(game.board().position, 1);
}

// End of round.

#[test]
fn an_empty_mandatory_slot_loses_at_the_end_of_the_round() {
    for missing in [Slot::Axis, Slot::Engines] {
        for seat in [PILOT, COPILOT] {
            let mut game = clear();
            for slot in [Slot::Axis, Slot::Engines] {
                for s in [PILOT, COPILOT] {
                    if (s, slot) != (seat, missing) {
                        put(&mut game, s, 1, slot);
                    }
                }
            }
            assert_eq!(game.outcome(), None);
            put_last(&mut game, PILOT, 1, Slot::Radio);
            assert_eq!(cause(&game), Some(LossCause::MissingMandatory));
        }
    }
}

#[test]
fn reaching_the_ground_short_of_the_airport_loses() {
    let mut game = start(&scenario(7, 3));
    quiet_round(&mut game);
    assert_eq!(game.outcome(), None);
    quiet_round(&mut game);
    assert_eq!(
        game.outcome(),
        Some(&Outcome::Loss {
            cause: LossCause::Ground,
            round: 2,
            detail: "touched down 6 spaces short of the airport".into(),
        })
    );
}

#[test]
fn an_early_arrival_waits_at_the_airport() {
    let mut game = start(&scenario(2, 5));
    axis(&mut game, 3, 3);
    engines(&mut game, 3, 3);
    put_last(&mut game, PILOT, 1, Slot::Radio);
    assert_eq!(game.board().position, 1);
    for round in 2..5 {
        quiet_round(&mut game);
        assert_eq!(game.outcome(), None);
        assert_eq!(game.board().round, round);
    }
    // After three rounds of waiting, the last one is judged as a landing.
    quiet_round(&mut game);
    assert_eq!(cause(&game), Some(LossCause::LandingGear));
}

// Landing.

/// Breaks one landing condition.
type Spoil = fn(&mut CrewLanding);

/// The last round at the airport with everything ready except brakes.
fn final_approach() -> CrewLanding {
    let mut game = start(&scenario(2, 2));
    let board = game.board_mut();
    board.round = 1;
    board.position = 1;
    board.gear = [true; 3];
    board.flaps = 4;
    game
}

fn land(game: &mut CrewLanding, pilot: u8, copilot: u8) {
    axis(game, 3, 3);
    engines(game, pilot, copilot);
    put_last(game, COPILOT, 1, Slot::Concentration);
}

#[test]
fn landing_with_two_brakes_at_speed_three_wins() {
    let mut game = final_approach();
    put(&mut game, PILOT, 2, Slot::Brakes(0));
    put(&mut game, PILOT, 4, Slot::Brakes(1));
    land(&mut game, 1, 2);
    assert_eq!(game.outcome(), Some(&Outcome::Win));
    assert_eq!(game.scores(), [1, 1]);
    // The engines did not move the plane.
    assert_eq!(game.board().position, 1);
}

#[test]
fn landing_speed_must_stay_below_the_brake_marker() {
    // (brakes, pilot die, copilot die, wins)
    for (brakes, pilot, copilot, wins) in [
        (0, 1, 1, false),
        (1, 1, 1, true),
        (1, 1, 2, false),
        (2, 2, 2, true),
        (2, 2, 3, false),
        (3, 3, 3, true),
        (3, 3, 4, false),
    ] {
        let mut game = final_approach();
        game.board_mut().brakes = brakes;
        land(&mut game, pilot, copilot);
        if wins {
            assert_eq!(game.outcome(), Some(&Outcome::Win));
        } else {
            assert_eq!(cause(&game), Some(LossCause::LandingSpeed));
        }
    }
}

#[test]
fn brakes_deployed_after_the_engines_come_too_late() {
    let mut game = final_approach();
    axis(&mut game, 3, 3);
    engines(&mut game, 1, 1);
    put_last(&mut game, PILOT, 2, Slot::Brakes(0));
    assert_eq!(cause(&game), Some(LossCause::LandingSpeed));
}

#[test]
fn every_landing_condition_is_checked() {
    let cases: [(LossCause, Spoil); 4] = [
        (LossCause::LandingPlanes, |g| g.board_mut().planes[1] = 1),
        (LossCause::LandingGear, |g| g.board_mut().gear[1] = false),
        (LossCause::LandingFlaps, |g| g.board_mut().flaps = 3),
        (LossCause::LandingAxis, |g| g.board_mut().axis = 1),
    ];
    for (expected, spoil) in cases {
        let mut game = final_approach();
        game.board_mut().brakes = 3;
        spoil(&mut game);
        land(&mut game, 1, 1);
        assert_eq!(cause(&game), Some(expected));
    }
}

#[test]
fn several_failures_report_the_first_and_name_all() {
    let mut game = final_approach();
    game.board_mut().axis = -1;
    game.board_mut().planes[1] = 1;
    land(&mut game, 6, 6);
    assert_eq!(
        game.outcome(),
        Some(&Outcome::Loss {
            cause: LossCause::LandingPlanes,
            round: 2,
            detail: "planes left on the approach, axis not level, too fast for the brakes".into(),
        })
    );
}

#[test]
fn the_last_round_can_still_fix_things() {
    let mut game = final_approach();
    let board = game.board_mut();
    board.brakes = 1;
    board.gear[0] = false;
    board.flaps = 3;
    board.axis = 1;
    board.planes[1] = 1;
    put(&mut game, PILOT, 1, Slot::Gear(0));
    put(&mut game, COPILOT, 5, Slot::Flaps(3));
    put(&mut game, COPILOT, 1, Slot::Radio);
    axis(&mut game, 4, 3);
    engines(&mut game, 1, 1);
    put_last(&mut game, PILOT, 1, Slot::Radio);
    assert_eq!(game.outcome(), Some(&Outcome::Win));
}

// Whole games.

fn random_game(s: &Scenario, seed: u64) -> CrewLanding {
    let mut game = CrewLanding::new_game(s, 2, seed).unwrap();
    let mut agents: Vec<Box<dyn Agent<CrewLanding>>> = vec![
        Box::new(RandomAgent::new(seed ^ 1)),
        Box::new(RandomAgent::new(seed ^ 2)),
    ];
    play(&mut game, &mut agents, 500).unwrap();
    game
}

#[test]
fn random_games_end_with_an_outcome() {
    let s = Scenario::default();
    for seed in 0..10_000 {
        let game = random_game(&s, seed);
        assert!(game.is_over());
        assert!(game.outcome().is_some());
    }
}

#[test]
fn same_seed_same_game_also_after_serialization() {
    let s = Scenario::default();
    assert_eq!(random_game(&s, 11).board(), random_game(&s, 11).board());
    let game = CrewLanding::new_game(&s, 2, 5).unwrap();
    let copy: CrewLanding = serde_json::from_str(&serde_json::to_string(&game).unwrap()).unwrap();
    assert_eq!(copy.view(PILOT), game.view(PILOT));
    assert_eq!(copy.view(COPILOT), game.view(COPILOT));
}

#[test]
fn determinized_games_can_be_played_out() {
    let s = Scenario::default();
    let mut rng = Rng::seed_from_u64(9);
    for seed in 0..200 {
        let mut game = CrewLanding::new_game(&s, 2, seed).unwrap();
        let first = game.legal_actions(PILOT)[0].clone();
        game.apply(&[(PILOT, first)]).unwrap();
        let mut sample = CrewLanding::determinize(&game.view(COPILOT), &mut rng);
        assert_eq!(sample.view(COPILOT), game.view(COPILOT));
        let mut agents: Vec<Box<dyn Agent<CrewLanding>>> = vec![
            Box::new(RandomAgent::new(seed)),
            Box::new(RandomAgent::new(seed + 1)),
        ];
        play(&mut sample, &mut agents, 500).unwrap();
        assert!(sample.outcome().is_some());
    }
}
