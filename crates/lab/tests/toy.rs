//! Tests of the generic lab against a toy game (no real game involved).

use engine::{play, play_traced, Agent, Game, PlayError, RandomAgent, Rng};
use lab::schema::*;
use lab::stats::{compare, rate_stat, wilson_interval, InterestKind, Significance};
use lab::*;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

// ---- toy game: each round every seat adds 1..=3 to its score -------------

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Toy {
    n: usize,
    rounds: usize,
    turn: usize,
    scores: Vec<i32>,
    bonus: i32,
}

#[derive(Clone, Debug, Default)]
struct ToyConfig {
    rounds: usize,
    bonus: i32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct ToyView {
    n: usize,
    rounds: usize,
    turn: usize,
    scores: Vec<i32>,
    bonus: i32,
}

impl Game for Toy {
    type Config = ToyConfig;
    type Action = u8;
    type View = ToyView;
    type Error = String;

    fn new_game(c: &ToyConfig, n: usize, _seed: u64) -> Result<Self, String> {
        Ok(Toy { n, rounds: c.rounds, turn: 0, scores: vec![0; n], bonus: c.bonus })
    }
    fn num_players(&self) -> usize {
        self.n
    }
    fn to_act(&self) -> Vec<usize> {
        if self.turn >= self.rounds * self.n {
            vec![]
        } else {
            vec![self.turn % self.n]
        }
    }
    fn legal_actions(&self, player: usize) -> Vec<u8> {
        if self.to_act() == [player] {
            vec![1, 2, 3]
        } else {
            vec![]
        }
    }
    fn apply(&mut self, joint: &[(usize, u8)]) -> Result<(), String> {
        let (p, a) = joint[0];
        self.scores[p] += i32::from(a);
        self.turn += 1;
        Ok(())
    }
    fn view(&self, _player: usize) -> ToyView {
        ToyView {
            n: self.n,
            rounds: self.rounds,
            turn: self.turn,
            scores: self.scores.clone(),
            bonus: self.bonus,
        }
    }
    /// The last seat gets `bonus` extra points at the end.
    fn scores(&self) -> Vec<i32> {
        let mut s = self.scores.clone();
        if self.turn >= self.rounds * self.n {
            *s.last_mut().unwrap() += self.bonus;
        }
        s
    }
    fn determinize(v: &ToyView, _rng: &mut Rng) -> Self {
        Toy { n: v.n, rounds: v.rounds, turn: v.turn, scores: v.scores.clone(), bonus: v.bonus }
    }
}

struct Greedy;
struct Lazy;
impl Agent<Toy> for Greedy {
    fn choose(&mut self, _: &ToyView, legal: &[u8]) -> u8 {
        *legal.iter().max().unwrap()
    }
}
impl Agent<Toy> for Lazy {
    fn choose(&mut self, _: &ToyView, legal: &[u8]) -> u8 {
        *legal.iter().min().unwrap()
    }
}

fn agent(profile: &str, seed: u64) -> Box<dyn Agent<Toy>> {
    match profile {
        "greedy" => Box::new(Greedy),
        "lazy" => Box::new(Lazy),
        _ => Box::new(RandomAgent::new(seed)),
    }
}

struct ToyLab {
    coop: bool,
}

impl GameLab for ToyLab {
    fn id(&self) -> &'static str {
        "toy"
    }

    fn describe(&self) -> Schema {
        let profile = |id: &str, label: &str| Profile {
            id: id.into(),
            label: label.into(),
            description: format!("opis {label}"),
        };
        Schema {
            game: "toy".into(),
            outcome: if self.coop { OutcomeKind::Coop } else { OutcomeKind::Competitive },
            players: PlayersRange { min: 2, max: 4 },
            options: vec![OptionField {
                id: "bonus".into(),
                label: "Premia".into(),
                description: "Punkty dla ostatniego miejsca".into(),
                kind: OptionKind::Int { min: 0, max: 100, default: 0 },
            }],
            profiles: vec![
                profile("greedy", "Zachłanny"),
                profile("lazy", "Leniwy"),
                profile("random", "Losowy"),
            ],
            metrics: vec![MetricDef {
                id: "share".into(),
                label: "Udział w punktach".into(),
                unit: "".into(),
                higher_is_better: true,
            }],
        }
    }

    fn run_game(&self, sc: &Scenario, seed: u64, trace: bool) -> GameRecord {
        let cfg = ToyConfig {
            rounds: 4,
            bonus: sc.options["bonus"].as_i64().unwrap_or(0) as i32,
        };
        let max_steps = sc.options["max_steps"].as_u64().unwrap_or(1000) as usize;
        let mut game = Toy::new_game(&cfg, sc.players, seed).unwrap();
        let mut agents: Vec<_> = sc
            .profiles
            .iter()
            .enumerate()
            .map(|(s, p)| agent(p, seed.wrapping_add(s as u64)))
            .collect();
        let (result, tr) = if trace {
            let (r, t) = play_traced(&mut game, &mut agents, max_steps, None);
            (r, Some(t))
        } else {
            (play(&mut game, &mut agents, max_steps), None)
        };
        let steps = tr.as_ref().map_or(game.turn, |t| t.steps.len());
        match result {
            Err(PlayError::TooLong) => GameRecord::failed(seed, steps, "step limit".into(), true),
            Err(e) => GameRecord::failed(seed, steps, e.to_string(), false),
            Ok(scores) => {
                let top = *scores.iter().max().unwrap();
                let winners: Vec<usize> =
                    (0..scores.len()).filter(|&s| scores[s] == top).collect();
                let total: i32 = scores.iter().sum();
                GameRecord {
                    seed,
                    index: 0,
                    profiles: vec![],
                    metrics: scores
                        .iter()
                        .map(|&s| BTreeMap::from([("share".to_string(), f64::from(s) / f64::from(total))]))
                        .collect(),
                    scores,
                    winners,
                    outcome: "finished".into(),
                    steps,
                    error: None,
                    step_limit: false,
                    trace: tr,
                    frames: None,
                }
            }
        }
    }
}

fn scenario(profiles: &[&str], rotation: bool, games: u64, bonus: i64) -> Scenario {
    Scenario {
        game: "toy".into(),
        players: profiles.len(),
        options: serde_json::json!({ "bonus": bonus }),
        profiles: profiles.iter().map(|s| s.to_string()).collect(),
        seat_rotation: rotation,
        games,
        seed: 7,
    }
}

// ---- engine ---------------------------------------------------------------

#[test]
fn play_traced_matches_play() {
    let cfg = ToyConfig { rounds: 3, bonus: 0 };
    let mut g1 = Toy::new_game(&cfg, 3, 1).unwrap();
    let mut g2 = g1.clone();
    let mut a1: Vec<Box<dyn Agent<Toy>>> = (0..3).map(|s| agent("random", 10 + s)).collect();
    let mut a2: Vec<Box<dyn Agent<Toy>>> = (0..3).map(|s| agent("random", 10 + s)).collect();
    let plain = play(&mut g1, &mut a1, 100).unwrap();
    let describe = |_: &Toy, j: &[(usize, u8)]| format!("seat {} picks {}", j[0].0, j[0].1);
    let (traced, trace) = play_traced(&mut g2, &mut a2, 100, Some(&describe));
    assert_eq!(plain, traced.unwrap());
    assert_eq!(trace.steps.len(), 9);
    assert_eq!(trace.steps[1].seats, vec![1]);
    assert_eq!(trace.steps[0].text.as_deref().map(|t| &t[..6]), Some("seat 0"));
    assert!(trace.steps[0].actions[0].is_u64());
}

#[test]
fn play_traced_keeps_trace_on_step_limit() {
    let mut g = Toy::new_game(&ToyConfig { rounds: 3, bonus: 0 }, 2, 1).unwrap();
    let mut a: Vec<Box<dyn Agent<Toy>>> = vec![agent("greedy", 0), agent("lazy", 0)];
    let (r, trace) = play_traced(&mut g, &mut a, 2, None);
    assert!(matches!(r, Err(PlayError::TooLong)));
    assert_eq!(trace.steps.len(), 2);
}

// ---- scenario -------------------------------------------------------------

#[test]
fn game_seed_matches_wire_coop_formula_and_differs_per_index() {
    assert_eq!(game_seed(0, 0), 0);
    assert_eq!(game_seed(1, 0), 0x9E37_79B9_7F4A_7C15);
    assert_eq!(game_seed(0, 1), 0xD1B5_4A32_D192_ED03u64.wrapping_add(1));
    let seeds: std::collections::HashSet<u64> = (0..1000).map(|i| game_seed(5, i)).collect();
    assert_eq!(seeds.len(), 1000);
}

#[test]
fn seat_rotation_puts_every_profile_in_every_seat_equally_often() {
    let sc = scenario(&["greedy", "lazy", "random"], true, 9, 0);
    assert_eq!(sc.seat_profiles(0), ["greedy", "lazy", "random"]);
    assert_eq!(sc.seat_profiles(1), ["lazy", "random", "greedy"]);
    assert_eq!(sc.seat_profiles(3), sc.seat_profiles(0));
    let mut count = [[0u32; 3]; 3];
    for i in 0..9 {
        for (seat, p) in sc.seat_profiles(i).iter().enumerate() {
            let pi = ["greedy", "lazy", "random"].iter().position(|x| x == p).unwrap();
            count[pi][seat] += 1;
        }
    }
    assert_eq!(count, [[3; 3]; 3]);

    let fixed = scenario(&["greedy", "lazy", "random"], false, 9, 0);
    assert_eq!(fixed.seat_profiles(1), ["greedy", "lazy", "random"]);
}

#[test]
fn scenario_validation() {
    let schema = ToyLab { coop: false }.describe();
    assert!(scenario(&["greedy", "lazy"], true, 10, 0).validate(&schema).is_ok());
    assert!(scenario(&["greedy"], true, 10, 0).validate(&schema).is_err());
    assert!(scenario(&["greedy", "nope"], true, 10, 0).validate(&schema).is_err());
    assert!(scenario(&["greedy", "lazy"], true, 0, 0).validate(&schema).is_err());
    let mut wrong = scenario(&["greedy", "lazy"], true, 10, 0);
    wrong.players = 3;
    assert!(wrong.validate(&schema).is_err());
}

#[test]
fn schema_and_records_round_trip_through_json() {
    let lab = ToyLab { coop: false };
    let schema = lab.describe();
    let json = serde_json::to_string(&schema).unwrap();
    assert!(json.contains(r#""type":"int""#));
    assert_eq!(serde_json::from_str::<Schema>(&json).unwrap(), schema);
    let recs = run_batch(&lab, &scenario(&["greedy", "lazy"], true, 5, 0));
    let summary = summarize(&recs, &schema);
    let json = serde_json::to_string(&summary).unwrap();
    assert_eq!(serde_json::from_str::<Summary>(&json).unwrap(), summary);
}

#[test]
fn batch_is_deterministic_and_stamps_profiles() {
    let lab = ToyLab { coop: false };
    let sc = scenario(&["greedy", "random", "lazy"], true, 12, 0);
    let a = run_batch(&lab, &sc);
    assert_eq!(a, run_batch(&lab, &sc));
    assert_eq!(a[1].profiles, ["random", "lazy", "greedy"]);
    assert_eq!(a[1].index, 1);
    assert_eq!(a[1].seed, sc.game_seed(1));
    // The profile that sits in seat 2 of game 1 is greedy: it scores most.
    let top_seat = a[1].winners[0];
    assert_eq!(a[1].profiles[top_seat], "greedy");
}

#[test]
fn run_one_traces_on_request() {
    let lab = ToyLab { coop: false };
    let sc = scenario(&["greedy", "lazy"], false, 3, 0);
    let r = run_one(&lab, &sc, 2, true);
    assert_eq!(r.trace.as_ref().unwrap().steps.len(), r.steps);
    assert_eq!(r.steps, 8);
    assert!(run_one(&lab, &sc, 2, false).trace.is_none());
}

// ---- statistics -----------------------------------------------------------

#[test]
fn wilson_known_values() {
    let (lo, hi) = wilson_interval(50.0, 100);
    assert!((lo - 0.4038).abs() < 1e-3 && (hi - 0.5962).abs() < 1e-3, "{lo} {hi}");
    let (lo, hi) = wilson_interval(0.0, 10);
    assert!(lo == 0.0 && (hi - 0.2775).abs() < 1e-3, "{lo} {hi}");
    let (lo, hi) = wilson_interval(10.0, 10);
    assert!(hi == 1.0 && (lo - 0.7225).abs() < 1e-3, "{lo} {hi}");
    assert_eq!(wilson_interval(0.0, 0), (0.0, 1.0));
    // Fractional (split-tie) successes are allowed and monotone.
    assert!(wilson_interval(10.5, 20).0 > wilson_interval(10.0, 20).0);
}

#[test]
fn significance_flag_excludes_baseline() {
    // 1/4 baseline, 60/200 = 30%: interval ~ [0.24, 0.37] includes 0.25.
    let r = rate_stat(60.0, 200, Some(0.25));
    assert!(!r.significant && r.significance == Significance::None);
    // 40%: clearly above.
    let r = rate_stat(80.0, 200, Some(0.25));
    assert!(r.significant && r.significance == Significance::Above);
    // 15%: clearly below.
    let r = rate_stat(30.0, 200, Some(0.25));
    assert!(r.significant && r.significance == Significance::Below);
    // Same rate, tiny sample: not significant.
    assert!(!rate_stat(2.0, 5, Some(0.25)).significant);
    // No baseline, never significant.
    assert!(!rate_stat(80.0, 200, None).significant);
}

#[test]
fn rotation_cancels_seat_advantage_and_profile_effect_is_significant() {
    let lab = ToyLab { coop: false };
    let schema = lab.describe();
    // Greedy always beats lazy; the bonus helps the last seat only.
    let fixed = summarize(&run_batch(&lab, &scenario(&["greedy", "lazy"], false, 100, 0)), &schema);
    assert_eq!(fixed.seats[0].win.as_ref().unwrap().rate, 1.0);
    assert!(fixed.seats[0].win.as_ref().unwrap().significant);
    assert_eq!(fixed.seats[1].win.as_ref().unwrap().significance, Significance::Below);

    let rot = summarize(&run_batch(&lab, &scenario(&["greedy", "lazy"], true, 100, 0)), &schema);
    for seat in &rot.seats {
        let w = seat.win.as_ref().unwrap();
        assert!((w.rate - 0.5).abs() < 1e-9 && !w.significant, "seat {}", seat.seat);
    }
    let greedy = &rot.profiles[0];
    assert_eq!(greedy.profile, "greedy");
    assert_eq!(greedy.label, "Zachłanny");
    let w = greedy.win.as_ref().unwrap();
    assert_eq!(w.n, 100);
    assert!((w.rate - 1.0).abs() < 1e-9 && w.significance == Significance::Above);
    assert_eq!(rot.profiles[1].win.as_ref().unwrap().significance, Significance::Below);
    assert!((greedy.score.mean - 12.0).abs() < 1e-9 && greedy.score.ci_half == 0.0);
    assert!((greedy.metrics["share"] - 0.75).abs() < 1e-9);
}

#[test]
fn identical_profiles_are_indistinguishable_and_ties_split() {
    let lab = ToyLab { coop: false };
    let schema = lab.describe();
    let s = summarize(&run_batch(&lab, &scenario(&["greedy", "greedy", "greedy"], false, 60, 0)), &schema);
    assert_eq!(s.tie_rate, Some(1.0));
    let p = &s.profiles[0];
    assert_eq!(p.win.as_ref().unwrap().n, 180);
    let rate = p.win.as_ref().unwrap().rate;
    assert!((rate - 1.0 / 3.0).abs() < 1e-9);
    assert!(!p.win.as_ref().unwrap().significant);
    assert!(s.verdicts.iter().any(|v| v.contains("nie da się odróżnić od przypadku")));
    assert!(s.verdicts.iter().any(|v| v.contains("Remisy: 100%")));
}

#[test]
fn summary_aggregates_and_polish_verdicts() {
    let lab = ToyLab { coop: false };
    let schema = lab.describe();
    let sc = scenario(&["greedy", "random", "lazy"], true, 300, 0);
    let s = summarize(&run_batch(&lab, &sc), &schema);
    assert_eq!((s.games, s.completed, s.errors, s.step_limits), (300, 300, 0, 0));
    assert_eq!(s.players, 3);
    let hist = s.score_histogram.as_ref().unwrap();
    assert_eq!(hist.counts.iter().sum::<u64>(), 900);
    assert!(hist.counts.len() <= 10);
    let len = s.length.as_ref().unwrap();
    assert_eq!((len.min, len.max, len.median), (12, 12, 12.0));
    assert!((len.mean - 12.0).abs() < 1e-9);
    let mean = |id: &str| s.profiles.iter().find(|p| p.profile == id).unwrap().score.mean;
    assert!(mean("greedy") > mean("random") && mean("random") > mean("lazy"));
    // Closest / blowout games are listed by seed.
    let closest = s.interesting.iter().filter(|i| i.kind == InterestKind::Closest).count();
    assert_eq!(closest, 3);
    let blowout = s.interesting.iter().find(|i| i.kind == InterestKind::Blowout).unwrap();
    assert!(blowout.note.parse::<i32>().unwrap() >= 6);
    // Verdict text.
    let v = s.verdicts.join("\n");
    assert!(v.contains("Profil „Zachłanny” wygrywa"), "{v}");
    assert!(v.contains("przy równych szansach (±"), "{v}");
    assert!(v.contains("istotnie częściej niż przypadek"), "{v}");
    assert!(v.contains("istotnie rzadziej niż przypadek"), "{v}");
    assert!(v.contains("Żadne miejsce przy stole nie ma istotnej przewagi."), "{v}");
}

#[test]
fn errors_and_step_limits_are_counted_and_listed() {
    let lab = ToyLab { coop: false };
    let schema = lab.describe();
    let mut sc = scenario(&["greedy", "lazy"], true, 10, 0);
    sc.options = serde_json::json!({ "max_steps": 3 });
    let recs = run_batch(&lab, &sc);
    let s = summarize(&recs, &schema);
    assert_eq!((s.games, s.completed, s.errors, s.step_limits), (10, 0, 10, 10));
    assert!(s.profiles.is_empty() && s.length.is_none() && s.tie_rate.is_none());
    let errs: Vec<_> = s.interesting.iter().filter(|i| i.kind == InterestKind::Error).collect();
    assert_eq!(errs.len(), 3);
    assert_eq!(errs[0].seed, sc.game_seed(0));
    let v = s.verdicts.join("\n");
    assert!(v.contains("10 z 10 gier zakończyło się błędem (w tym 10 przekroczyło limit kroków)"), "{v}");
    assert!(v.contains("Próba jest mała"), "{v}");
}

#[test]
fn coop_summary_reports_team_win_rate_and_loss_causes() {
    let lab = ToyLab { coop: true };
    let schema = lab.describe();
    let rec = |i: u64, win: bool, cause: &str| GameRecord {
        seed: i,
        index: i,
        profiles: vec!["greedy".into(), "lazy".into()],
        scores: vec![1, 1],
        metrics: vec![BTreeMap::new(), BTreeMap::new()],
        winners: if win { vec![0, 1] } else { vec![] },
        outcome: if win { "win".into() } else { cause.into() },
        steps: 10,
        error: None,
        step_limit: false,
        trace: None,
        frames: None,
    };
    let mut recs = Vec::new();
    for i in 0..100 {
        recs.push(match i {
            0..=59 => rec(i, true, ""),
            60..=89 => rec(i, false, "timeout"),
            _ => rec(i, false, "boom"),
        });
    }
    let s = summarize(&recs, &schema);
    let coop = s.coop.as_ref().unwrap();
    assert_eq!(coop.win.successes, 60.0);
    assert_eq!(coop.loss_causes["timeout"], 30);
    assert_eq!(coop.loss_causes["boom"], 10);
    assert!(s.tie_rate.is_none() && s.profiles[0].win.is_none() && s.seats[0].win.is_none());
    assert!(s.interesting.is_empty());
    let v = s.verdicts.join("\n");
    assert!(v.contains("Drużyna wygrywa 60% gier (±"), "{v}");
    assert!(v.contains("Najczęstsza przyczyna porażki: timeout (75% porażek)."), "{v}");
}

#[test]
fn paired_compare_detects_a_changed_option() {
    let lab = ToyLab { coop: false };
    let schema = lab.describe();
    let base = run_batch(&lab, &scenario(&["greedy", "lazy"], false, 40, 0));
    let same = compare(&base, &base, &schema);
    assert_eq!(same.paired_games, 40);
    assert!(same.profiles.iter().all(|p| !p.score.significant && p.score.delta == 0.0));
    assert!(same.profiles.iter().all(|p| !p.win.as_ref().unwrap().significant));

    // A huge bonus for the last seat (lazy) flips every game.
    let flipped = run_batch(&lab, &scenario(&["greedy", "lazy"], false, 40, 100));
    let c = compare(&base, &flipped, &schema);
    assert_eq!((c.paired_games, c.skipped), (40, 0));
    let greedy = &c.profiles[0];
    let w = greedy.win.as_ref().unwrap();
    assert_eq!((w.a, w.b, w.delta), (1.0, 0.0, -1.0));
    assert!(w.significant);
    assert_eq!(greedy.score.delta, 0.0);
    let lazy = &c.profiles[1];
    assert!((lazy.score.delta - 100.0).abs() < 1e-9 && lazy.score.significant);
    let v = c.verdicts.join("\n");
    assert!(v.contains("Profil „Zachłanny” – wygrane: -100.0 pp"), "{v}");
    assert!(v.contains("istotnie mniej"), "{v}");
    assert!(v.contains("istotnie więcej"), "{v}");

    // Games on other seeds are skipped, not paired.
    let mut other = scenario(&["greedy", "lazy"], false, 5, 0);
    other.seed = 99;
    let c = compare(&base, &run_batch(&lab, &other), &schema);
    assert_eq!(c.paired_games, 0);
    assert_eq!(c.skipped, 45);
    assert_eq!(c.verdicts, ["Brak wspólnych gier do porównania."]);
}
