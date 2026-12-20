//! Rules and loss causes of the advanced modules, and the unsupported features.

use crew_landing::{
    modules::turn_wind, Action, ApproachSpace, CrewLanding, LossCause, Outcome, RandomAgent,
    Scenario, Slot, TrackModule, Unsupported, COPILOT, PILOT, WIND_DIAL,
};
use engine::{play, Agent, Game, PlayerId};

/// A clear approach of 7 spaces and 7 rounds with these modules.
fn scenario(modules: &[TrackModule]) -> Scenario {
    let mut s = Scenario::default();
    s.approach.modules = modules.to_vec();
    s.approach.spaces = vec![ApproachSpace::default(); 7];
    s.altitude.spaces = vec![Default::default(); 7];
    s
}

fn start(modules: &[TrackModule]) -> CrewLanding {
    CrewLanding::new_game(&scenario(modules), 2, 1).unwrap()
}

fn action(die: u8, value: u8, slot: Slot) -> Action {
    Action::Place { die, value, slot }
}

/// Gives `seat` the turn and a die of `value`. Both seats keep spare dice, so
/// the round does not end.
fn deal(game: &mut CrewLanding, seat: PlayerId, value: u8) {
    game.board_mut().turn = seat;
    game.set_dice(seat, &[value, 1, 1, 1]);
    game.set_dice(1 - seat, &[1, 1, 1, 1]);
}

fn put(game: &mut CrewLanding, seat: PlayerId, value: u8, slot: Slot) {
    deal(game, seat, value);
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

fn end_round(game: &mut CrewLanding) {
    put_last(game, PILOT, 1, Slot::Radio);
}

/// Fills the mandatory slots without tilting or moving, then ends the round.
fn quiet_round(game: &mut CrewLanding) {
    axis(game, 3, 3);
    engines(game, 1, 1);
    end_round(game);
}

/// Puts the game in the landing round with everything of the base game done.
fn final_round(game: &mut CrewLanding) {
    let board = game.board_mut();
    board.round = 6;
    board.position = 6;
    board.gear = [true; 3];
    board.flaps = 4;
    board.brakes = 3;
}

/// Plays the landing round with these engine dice.
fn land(game: &mut CrewLanding, pilot: u8, copilot: u8) {
    axis(game, 3, 3);
    engines(game, pilot, copilot);
    end_round(game);
}

fn can(game: &mut CrewLanding, seat: PlayerId, value: u8, slot: Slot) -> bool {
    deal(game, seat, value);
    game.legal_actions(seat)
        .contains(&action(value, value, slot))
}

fn cause(game: &CrewLanding) -> Option<LossCause> {
    match game.outcome() {
        Some(Outcome::Loss { cause, .. }) => Some(*cause),
        _ => None,
    }
}

#[test]
fn the_base_game_has_no_module_slots() {
    let mut game = start(&[]);
    assert_eq!((game.board().wind, game.board().kerosene), (0, None));
    assert!(game.board().intern.is_empty());
    for slot in [
        Slot::Kerosene,
        Slot::Intern,
        Slot::IceTop(0),
        Slot::IceBottom(0),
    ] {
        assert!(!can(&mut game, PILOT, 2, slot), "{slot:?}");
    }
}

// Wind.

#[test]
fn wind_starts_at_three_and_speeds_up_the_engines() {
    let mut game = start(&[TrackModule::Wind]);
    assert_eq!(game.board().wind, 3);
    // 1 + 1 + 3 = 5 is over the blue marker: one space.
    engines(&mut game, 1, 1);
    assert_eq!(game.board().position, 1);
}

#[test]
fn the_wind_dial_turns_by_the_tilt_even_if_the_axis_stays() {
    let mut game = start(&[TrackModule::Wind]);
    axis(&mut game, 3, 5);
    assert_eq!((game.board().wind_notch, game.board().wind), (2, 2));
    // Keep the plane where it is, whatever the wind.
    game.board_mut().wind = 0;
    engines(&mut game, 1, 1);
    end_round(&mut game);
    // The axis stays tilted by 2: two notches further.
    axis(&mut game, 3, 3);
    assert_eq!((game.board().wind_notch, game.board().wind), (4, 1));
}

#[test]
fn the_wind_dial_turns_toward_the_tilted_side() {
    let mut game = start(&[TrackModule::Wind]);
    axis(&mut game, 4, 3);
    assert_eq!((game.board().wind_notch, game.board().wind), (19, 3));
    assert_eq!(turn_wind(19, -1), 18);
    assert_eq!(turn_wind(19, 2), 1);
    // The dial is symmetric around the start.
    for notch in 0..20 {
        assert_eq!(
            WIND_DIAL[usize::from(turn_wind(0, notch))],
            WIND_DIAL[usize::from(turn_wind(0, -notch))]
        );
    }
}

#[test]
fn wind_counts_in_the_landing_round() {
    let mut calm = start(&[]);
    final_round(&mut calm);
    land(&mut calm, 2, 2);
    assert_eq!(calm.outcome(), Some(&Outcome::Win));

    let mut windy = start(&[TrackModule::Wind]);
    final_round(&mut windy);
    land(&mut windy, 2, 2);
    assert_eq!(windy.board().landing.map(|l| l.speed), Some(7));
    assert_eq!(cause(&windy), Some(LossCause::LandingSpeed));
}

// Kerosene.

#[test]
fn a_die_on_the_kerosene_slot_burns_its_value() {
    let mut game = start(&[TrackModule::Fuel]);
    assert_eq!(game.board().kerosene, Some(20));
    put(&mut game, PILOT, 5, Slot::Kerosene);
    assert_eq!(game.board().kerosene, Some(15));
    // One die a round, for either seat.
    assert!(!can(&mut game, COPILOT, 2, Slot::Kerosene));
    axis(&mut game, 3, 3);
    engines(&mut game, 1, 1);
    end_round(&mut game);
    assert_eq!(game.board().kerosene, Some(15));
    assert!(can(&mut game, COPILOT, 2, Slot::Kerosene));
}

#[test]
fn a_round_without_a_kerosene_die_burns_six() {
    let mut game = start(&[TrackModule::Fuel]);
    quiet_round(&mut game);
    assert_eq!(game.board().kerosene, Some(14));
}

#[test]
fn an_empty_gauge_still_flies_but_below_it_is_lost() {
    let mut game = start(&[TrackModule::Fuel]);
    game.board_mut().kerosene = Some(6);
    quiet_round(&mut game);
    assert_eq!(game.board().kerosene, Some(0));
    assert_eq!(game.outcome(), None);
    quiet_round(&mut game);
    assert_eq!(cause(&game), Some(LossCause::FuelEmpty));

    let mut game = start(&[TrackModule::Fuel]);
    game.board_mut().kerosene = Some(3);
    put(&mut game, COPILOT, 4, Slot::Kerosene);
    assert_eq!(cause(&game), Some(LossCause::FuelEmpty));
}

#[test]
fn kerosene_can_run_out_in_the_landing_round() {
    let mut game = start(&[TrackModule::Fuel]);
    final_round(&mut game);
    game.board_mut().kerosene = Some(5);
    land(&mut game, 1, 1);
    assert_eq!(cause(&game), Some(LossCause::FuelEmpty));
}

// Kerosene leak.

#[test]
fn a_leak_burns_the_engine_difference_plus_one() {
    for modules in [
        &[TrackModule::Leak][..],
        &[TrackModule::Fuel, TrackModule::Leak][..],
    ] {
        let mut game = start(modules);
        assert!(!can(&mut game, PILOT, 2, Slot::Kerosene));
        engines(&mut game, 6, 3);
        assert_eq!(game.board().kerosene, Some(16));
        axis(&mut game, 3, 3);
        end_round(&mut game);
        // No idle burn.
        assert_eq!(game.board().kerosene, Some(16));
        engines(&mut game, 2, 2);
        assert_eq!(game.board().kerosene, Some(15));
    }
}

#[test]
fn a_leak_empties_the_gauge_before_the_plane_moves() {
    let mut game = start(&[TrackModule::Leak]);
    game.board_mut().kerosene = Some(0);
    game.board_mut().planes[0] = 1;
    engines(&mut game, 4, 4);
    assert_eq!(cause(&game), Some(LossCause::FuelEmpty));
    assert_eq!(game.board().position, 0);
}

// Intern.

fn intern_action(die: u8, value: u8, slot: Slot) -> Action {
    Action::Intern { die, value, slot }
}

fn intern_game() -> CrewLanding {
    let mut game = start(&[TrackModule::Intern]);
    game.board_mut().intern = vec![2, 6, 4, 3, 5, 1];
    game
}

#[test]
fn the_intern_tokens_are_shuffled_one_to_six() {
    let mut tokens = start(&[TrackModule::Intern]).board().intern.clone();
    tokens.sort_unstable();
    assert_eq!(tokens, [1, 2, 3, 4, 5, 6]);
}

#[test]
fn each_seat_takes_the_token_at_its_end_of_the_row() {
    let mut game = intern_game();
    game.board_mut().planes[1] = 1;
    deal(&mut game, PILOT, 5);
    game.apply(&[(PILOT, intern_action(5, 5, Slot::Radio))])
        .unwrap();
    // The token 2 worked as a die on the radio.
    assert_eq!(game.board().planes[1], 0);
    assert_eq!(game.board().die_on(PILOT, Slot::Intern), Some(5));
    assert_eq!(game.board().die_on(PILOT, Slot::Radio), Some(2));
    assert_eq!(game.board().turn, COPILOT);
    assert_eq!(game.board().intern, [6, 4, 3, 5, 1]);

    deal(&mut game, COPILOT, 5);
    game.apply(&[(COPILOT, intern_action(5, 5, Slot::Engines))])
        .unwrap();
    assert_eq!(game.board().die_on(COPILOT, Slot::Engines), Some(1));
    assert_eq!(game.board().intern, [6, 4, 3, 5]);
    // Once a round each.
    deal(&mut game, PILOT, 3);
    assert!(!game
        .legal_actions(PILOT)
        .iter()
        .any(|a| matches!(a, Action::Intern { .. })));
}

#[test]
fn the_intern_die_must_differ_and_the_token_cannot_change() {
    let mut game = intern_game();
    game.board_mut().coffee = 1;
    deal(&mut game, PILOT, 2);
    let interns: Vec<(u8, Slot)> = game
        .legal_actions(PILOT)
        .into_iter()
        .filter_map(|a| match a {
            Action::Intern { value, slot, .. } => Some((value, slot)),
            _ => None,
        })
        .collect();
    // Coffee may move the die off the token value 2, not onto it.
    assert!(interns.iter().all(|&(value, _)| value != 2));
    assert!(interns.iter().any(|&(value, _)| value == 3));
    assert!(!interns
        .iter()
        .any(|&(_, slot)| matches!(slot, Slot::Concentration | Slot::Intern)));
    // The token stays 2: it fits gear 1/2 only.
    assert!(interns.iter().any(|&(_, slot)| slot == Slot::Gear(0)));
    assert!(!interns.iter().any(|&(_, slot)| slot == Slot::Gear(1)));
    // The intern slot is not played like the others.
    assert!(!game
        .legal_actions(PILOT)
        .contains(&action(2, 3, Slot::Intern)));
}

#[test]
fn a_token_on_the_axis_resolves_it() {
    let mut game = intern_game();
    put(&mut game, COPILOT, 4, Slot::Axis);
    deal(&mut game, PILOT, 6);
    game.apply(&[(PILOT, intern_action(6, 6, Slot::Axis))])
        .unwrap();
    assert_eq!(game.board().axis, 2);
}

#[test]
fn tokens_left_at_the_end_lose_the_game() {
    let mut game = intern_game();
    final_round(&mut game);
    land(&mut game, 2, 2);
    assert_eq!(cause(&game), Some(LossCause::InternUnfinished));

    let mut game = intern_game();
    final_round(&mut game);
    game.board_mut().intern.clear();
    land(&mut game, 2, 2);
    assert_eq!(game.outcome(), Some(&Outcome::Win));
}

// Ice brakes.

#[test]
fn ice_brakes_replace_the_brakes() {
    let mut game = start(&[TrackModule::Ice]);
    assert!(!can(&mut game, PILOT, 2, Slot::Brakes(0)));
    assert!(can(&mut game, PILOT, 2, Slot::IceTop(0)));
    assert!(can(&mut game, PILOT, 2, Slot::IceBottom(0)));
    assert!(can(&mut game, COPILOT, 2, Slot::IceBottom(0)));
    assert!(!can(&mut game, COPILOT, 2, Slot::IceTop(0)));
    // Only the column's value, and only the next column.
    assert!(!can(&mut game, PILOT, 3, Slot::IceTop(0)));
    assert!(!can(&mut game, PILOT, 3, Slot::IceTop(1)));
}

#[test]
fn an_ice_column_needs_both_dice_in_one_round() {
    let mut game = start(&[TrackModule::Ice]);
    put(&mut game, PILOT, 2, Slot::IceTop(0));
    assert_eq!(game.board().brake_marker(), 0);
    quiet_round(&mut game);
    // The lone die is gone.
    put(&mut game, COPILOT, 2, Slot::IceBottom(0));
    assert_eq!(game.board().brake_marker(), 0);
    put(&mut game, PILOT, 2, Slot::IceTop(0));
    assert_eq!(game.board().brake_marker(), 2);
}

#[test]
fn ice_columns_advance_left_to_right_and_close() {
    let mut game = start(&[TrackModule::Ice]);
    put(&mut game, PILOT, 2, Slot::IceTop(0));
    put(&mut game, PILOT, 2, Slot::IceBottom(0));
    put(&mut game, PILOT, 3, Slot::IceTop(1));
    put(&mut game, COPILOT, 3, Slot::IceBottom(1));
    assert_eq!(game.board().brakes, 2);
    assert_eq!(game.board().brake_marker(), 3);
    quiet_round(&mut game);
    assert!(!can(&mut game, PILOT, 2, Slot::IceTop(0)));
    assert!(can(&mut game, PILOT, 4, Slot::IceTop(2)));
}

#[test]
fn unfinished_ice_brakes_lose_the_game() {
    let mut game = start(&[TrackModule::Ice]);
    final_round(&mut game);
    land(&mut game, 1, 1);
    assert_eq!(cause(&game), Some(LossCause::IceBrakesUnfinished));
}

#[test]
fn the_landing_speed_must_stay_below_the_ice_marker() {
    for (copilot, expected) in [(3, None), (4, Some(LossCause::LandingSpeed))] {
        let mut game = start(&[TrackModule::Ice]);
        final_round(&mut game);
        game.board_mut().brakes = 4;
        land(&mut game, 2, copilot);
        assert_eq!(game.board().brake_marker(), 5);
        assert_eq!(cause(&game), expected);
    }
}

// Unsupported features.

#[test]
fn unsupported_features_are_reported() {
    let mut s = scenario(&[
        TrackModule::Skill1,
        TrackModule::Skill2,
        TrackModule::Realtime,
        TrackModule::Wind,
    ]);
    s.approach.spaces[0].alarm = true;
    s.approach.spaces[1].silence = true;
    s.altitude.spaces[0].turbulence = true;
    s.altitude.spaces[1].bad_visibility = true;
    let game = CrewLanding::new_game(&s, 2, 1).unwrap();
    let expected = [
        Unsupported::Skill1,
        Unsupported::Skill2,
        Unsupported::RealTime,
        Unsupported::Alarm,
        Unsupported::Silence,
        Unsupported::Turbulence,
        Unsupported::BadVisibility,
    ];
    assert_eq!(game.board().unsupported, expected);
    assert_eq!(game.view(COPILOT).board.unsupported, expected);
    assert_eq!(expected[0].to_string(), "unsupported module: skill1");
    assert!(start(&[TrackModule::Wind]).board().unsupported.is_empty());
}

#[test]
fn random_games_with_every_module_end_with_an_outcome() {
    use TrackModule::{Fuel, Ice, Intern, Leak, Wind};
    for modules in [&[Wind, Fuel, Intern, Ice][..], &[Wind, Leak, Intern, Ice]] {
        let mut s = Scenario::default();
        s.approach.modules = modules.to_vec();
        for seed in 0..5_000 {
            let mut game = CrewLanding::new_game(&s, 2, seed).unwrap();
            let mut agents: Vec<Box<dyn Agent<CrewLanding>>> = vec![
                Box::new(RandomAgent::new(seed ^ 1)),
                Box::new(RandomAgent::new(seed ^ 2)),
            ];
            play(&mut game, &mut agents, 500).unwrap();
            assert!(game.outcome().is_some());
        }
    }
}
