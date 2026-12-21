//! Altitude orientation of imported generator links.

use crew_landing::link::scenario_from_link;
use crew_landing::scenario::Scenario;

const APP: &str = "app:((n:T,c:T,s:((),(pc:1),(pc:1))))";

fn link(alt: &str) -> String {
    format!("https://skyteam.fly.dev/#({APP},alt:({alt}),v:1)")
}

fn rerolls(s: &Scenario) -> Vec<bool> {
    s.altitude.spaces.iter().map(|sp| sp.reroll).collect()
}

#[test]
fn generator_index_zero_is_the_last_round() {
    // Reroll only on generator index 6 (6000 ft) = the first round.
    let s = scenario_from_link(&link("(c:T,s:((),(),(),(),(),(),(fg:(reroll))))"), None).unwrap();
    assert_eq!(
        rerolls(&s),
        [true, false, false, false, false, false, false]
    );
    // Index 0 (the landing round) is the last round.
    let s = scenario_from_link(&link("(c:T,s:((fg:(reroll)),(),(),(),(),(),()))"), None).unwrap();
    assert_eq!(
        rerolls(&s),
        [false, false, false, false, false, false, true]
    );
}

#[test]
fn first_player_follows_the_generator_formula() {
    for rounds in [7usize, 8] {
        for lands in [false, true] {
            let spaces = vec!["()"; rounds].join(",");
            let extra = if lands { ",x:(copilotLands:())" } else { "" };
            let s = scenario_from_link(&link(&format!("(c:T,s:({spaces}){extra})")), None).unwrap();
            assert_eq!(s.rounds(), rounds);
            for round in 0..rounds {
                let g = rounds - 1 - round;
                let copilot = g % 2 == usize::from(!lands);
                assert_eq!(
                    s.first_player(round),
                    if copilot { 1 } else { 0 },
                    "rounds {rounds} lands {lands} round {round}"
                );
            }
        }
    }
}

#[test]
fn a_sole_altitude_track_of_another_code_is_used() {
    let s =
        scenario_from_link(&link("(c:OTHER,s:((fg:(reroll)),(),(),(),(),(),()))"), None).unwrap();
    assert_eq!(s.altitude.code, "OTHER");
    assert!(s.altitude.spaces[6].reroll);
}
