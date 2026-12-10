//! The Christmas campaign (`data/christmas-missions.json`, missions 101+).

use engine::Game;
use wire_coop::sim::{run_game, AgentKind};
use wire_coop::{Config, MissionSet, WireCoop};

#[test]
fn the_campaign_is_numbered_from_101_with_polish_cards() {
    let set = MissionSet::christmas();
    assert!(set.missions.len() >= 10, "about ten missions");
    for (i, m) in set.missions.iter().enumerate() {
        assert_eq!(m.number, Some(101 + i as u32), "{}: numbered 101..", m.id);
        assert!(m.id.starts_with("xmas-"), "{}", m.id);
        assert!(!m.title.as_deref().unwrap_or("").trim().is_empty(), "{}", m.id);
        let card = m.card.as_ref().unwrap_or_else(|| panic!("{}: a card", m.id));
        assert!(card.front.contains("Kable:"), "{}: components line", m.id);
        assert!(card.back.starts_with("ZMIANY"), "{}", m.id);
        let bullets = card.back.lines().filter(|l| l.starts_with("• ")).count();
        assert!((2..=5).contains(&bullets), "{}: 2-5 bullets, got {bullets}", m.id);
    }
}

#[test]
fn campaign_ids_do_not_clash_with_the_examples_and_all_are_available() {
    let available = MissionSet::available();
    let builtin = MissionSet::builtin();
    let christmas = MissionSet::christmas();
    assert_eq!(
        available.missions.len(),
        builtin.missions.len() + christmas.missions.len()
    );
    for m in &christmas.missions {
        assert!(builtin.get(&m.id).is_none(), "{} clashes", m.id);
        assert!(Config::builtin_mission(&m.id).is_some(), "{}", m.id);
    }
}

#[test]
fn every_mission_deals_and_plays_to_the_end_at_every_player_count() {
    for m in &MissionSet::christmas().missions {
        let config = Config::new(m.clone());
        for players in m.players.min..=m.players.max {
            WireCoop::new_game(&config, players, 1)
                .unwrap_or_else(|e| panic!("{} with {players}: {e}", m.id));
            let record = run_game(&config, players, 3, AgentKind::Deduction)
                .unwrap_or_else(|e| panic!("{} with {players}: {e}", m.id));
            assert!(record.turns > 0, "{} with {players} players played", m.id);
        }
    }
}
