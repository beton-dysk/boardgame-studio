//! Bots. All of them pick among [`Game::legal_actions`] and try moves on copies
//! of the game, so new rules of the engine apply to them without changes.
//!
//! - [`Crew`]: the honest player of one seat. It sees what a human sees (its
//!   [`View`]), judges every placement with [`eval::evaluate`] and compares the
//!   best ones by playing the rest of the round in sampled worlds (the
//!   partner's dice drawn at random).
//! - [`TeamOracle`]: sees both hands, as if the players could talk freely, and
//!   beam-searches the placements of the whole round. It does not see future
//!   rolls. Its win rate approximates how hard a scenario is at best.
//! - [`RandomAgent`]: the baseline.
//!
//! [`Team`] seats any of them at a table.

pub mod eval;

use crate::game::{Action, Board, CrewLanding, Phase, PlacedDie, Slot, View, DICE_PER_SEAT, SEATS};
use engine::{Agent, Game, PlayerId, RandomAgent, Rng};
pub use eval::{Hand, Weights};
use std::rc::Rc;

/// How hard the bots think: a trade of speed against playing strength.
///
/// Measured on the NAS (4 cores, the POZ scenario, 1000 games): two crew bots
/// need 31 s on `fast` and 84 s on `normal`, the oracle 17 s and 40 s; `deep`
/// is several times slower than `normal`. Rolling the dice is free, so a batch
/// is bounded by the thinking.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Effort {
    Fast,
    #[default]
    Normal,
    Deep,
}

impl Effort {
    pub const ALL: [Effort; 3] = [Effort::Fast, Effort::Normal, Effort::Deep];

    pub fn as_str(self) -> &'static str {
        match self {
            Effort::Fast => "fast",
            Effort::Normal => "normal",
            Effort::Deep => "deep",
        }
    }

    /// Search of the crew bot.
    fn search(self) -> Search {
        let (candidates, samples, depth, margin) = match self {
            Effort::Fast => (3, 2, 2, 0.03),
            Effort::Normal => (4, 4, 4, 0.03),
            Effort::Deep => (5, 6, 8, 0.02),
        };
        Search {
            candidates,
            samples,
            depth,
            margin,
        }
    }

    /// Positions the oracle keeps after every placement.
    fn oracle_width(self) -> usize {
        match self {
            Effort::Fast => 4,
            Effort::Normal => 12,
            Effort::Deep => 24,
        }
    }
}

impl std::str::FromStr for Effort {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, String> {
        Effort::ALL
            .into_iter()
            .find(|e| e.as_str() == s)
            .ok_or_else(|| format!("unknown effort `{s}` (fast, normal or deep)"))
    }
}

/// The search of the crew bot.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Search {
    /// Placements compared by rollout.
    candidates: usize,
    /// Sampled worlds per candidate (0: take the best looking placement).
    samples: usize,
    /// Placements a rollout plays before it judges the table.
    depth: usize,
    /// A placement is only searched when its own value is within this distance
    /// of the best one: clear decisions are made at once.
    margin: f64,
}

/// Rerolls the oracle samples before spending a token.
const ORACLE_REROLL_SAMPLES: usize = 3;
/// How much better a reroll must look to be worth the token.
const REROLL_MARGIN: f64 = 0.02;
/// No reroll for a round that already looks this good.
const GOOD_ENOUGH: f64 = 0.95;

fn value(game: &CrewLanding, knows: [bool; SEATS], w: &Weights) -> f64 {
    let hands = std::array::from_fn(|seat| {
        if knows[seat] {
            Hand::Known(game.dice(seat))
        } else {
            Hand::Unknown(game.dice(seat).len())
        }
    });
    eval::evaluate(game.scenario(), game.board(), hands, w)
}

fn only(seat: PlayerId) -> [bool; SEATS] {
    std::array::from_fn(|s| s == seat)
}

fn placements(game: &CrewLanding, seat: PlayerId) -> impl Iterator<Item = Action> {
    game.legal_actions(seat)
        .into_iter()
        .filter(|a| *a != Action::SpendReroll)
}

/// The game after `action` of the only acting seat.
fn after(game: &CrewLanding, seat: PlayerId, action: &Action) -> CrewLanding {
    let mut next = game.clone();
    next.apply(&[(seat, action.clone())])
        .expect("a legal action of the acting seat");
    next
}

/// True once the game is over or the round `round` has ended.
fn round_done(game: &CrewLanding, round: usize) -> bool {
    game.board().phase == Phase::Over || game.board().round != round
}

/// The die a placement used up for nothing (or only for coffee), if it did.
fn wasted(before: &Board, after: &Board, action: &Action) -> Option<u8> {
    let Action::Place { die, slot, .. } = *action else {
        return None;
    };
    if matches!(slot, Slot::Axis | Slot::Engines) || after.round != before.round {
        return None;
    }
    let effect = before.planes != after.planes
        || before.gear != after.gear
        || before.flaps != after.flaps
        || before.brakes != after.brakes;
    (!effect).then_some(die)
}

/// Rerolls for every acting seat: `dice[seat]`, as far as it still holds them.
fn reroll(game: &mut CrewLanding, dice: &[Vec<u8>; SEATS]) {
    let joint: Vec<(PlayerId, Action)> = game
        .to_act()
        .into_iter()
        .map(|seat| {
            let mut hand = game.dice(seat).to_vec();
            let mut chosen = dice[seat].clone();
            chosen.retain(|d| {
                let held = hand.iter().position(|h| h == d);
                if let Some(i) = held {
                    hand.remove(i);
                }
                held.is_some()
            });
            chosen.sort_unstable();
            (seat, Action::Reroll { dice: chosen })
        })
        .collect();
    game.apply(&joint).expect("rerolls of held dice");
}

/// The placement that looks best to the acting seat, which sees only its own
/// dice.
fn greedy(game: &CrewLanding, seat: PlayerId, w: &Weights) -> Option<(Action, CrewLanding)> {
    let mut best: Option<(f64, Action, CrewLanding)> = None;
    for action in placements(game, seat) {
        let next = after(game, seat, &action);
        let v = value(&next, only(seat), w);
        if best.as_ref().is_none_or(|b| v > b.0) {
            best = Some((v, action, next));
        }
    }
    best.map(|(_, action, next)| (action, next))
}

/// Plays the rest of the round with [`greedy`] seats. Returns the value of the
/// table and the dice each seat spent for nothing.
fn rollout(game: CrewLanding, round: usize, w: &Weights) -> (f64, [Vec<u8>; SEATS]) {
    rollout_to(game, round, w, usize::MAX, [false; SEATS])
}

/// [`rollout`] cut off after `depth` placements; the seats in `knows` then
/// still count their own unplaced dice as known.
fn rollout_to(
    mut game: CrewLanding,
    round: usize,
    w: &Weights,
    depth: usize,
    knows: [bool; SEATS],
) -> (f64, [Vec<u8>; SEATS]) {
    let mut unused: [Vec<u8>; SEATS] = Default::default();
    let mut steps = 0;
    while !round_done(&game, round) && steps < depth {
        steps += 1;
        if game.board().phase == Phase::Reroll {
            reroll(&mut game, &Default::default());
            continue;
        }
        let seat = game.to_act()[0];
        let Some((action, next)) = greedy(&game, seat, w) else {
            break;
        };
        unused[seat].extend(wasted(game.board(), next.board(), &action));
        game = next;
    }
    (value(&game, knows, w), unused)
}

/// The honest player of one seat.
#[derive(Clone, Debug)]
pub struct Crew {
    rng: Rng,
    weights: Weights,
    search: Search,
}

impl Crew {
    pub fn new(seed: u64) -> Self {
        Crew::with_effort(seed, Effort::default())
    }

    pub fn with_effort(seed: u64, effort: Effort) -> Self {
        Crew {
            rng: Rng::seed_from_u64(seed),
            weights: Weights::default(),
            search: effort.search(),
        }
    }

    /// Sets how many placements are compared and in how many worlds. With no
    /// samples the bot plays the placement that looks best at once.
    pub fn with_search(mut self, candidates: usize, samples: usize) -> Self {
        self.search.candidates = candidates.max(1);
        self.search.samples = samples;
        self
    }

    /// Placements a rollout plays before it judges the table; with 0 the table
    /// is judged at once, as if both hands were known.
    pub fn with_depth(mut self, depth: usize) -> Self {
        self.search.depth = depth;
        self
    }

    /// How close to the best placement a candidate must look to be searched.
    pub fn with_margin(mut self, margin: f64) -> Self {
        self.search.margin = margin;
        self
    }

    pub fn with_weights(mut self, weights: Weights) -> Self {
        self.weights = weights;
        self
    }

    fn worlds(&mut self, view: &View) -> Vec<CrewLanding> {
        (0..self.search.samples.max(1))
            .map(|_| CrewLanding::determinize(view, &mut self.rng))
            .collect()
    }

    fn choose_reroll(&mut self, view: &View, legal: &[Action]) -> Action {
        let w = self.weights;
        let me = view.player;
        let round = view.board.round;
        // What each sampled partner would give back.
        let worlds: Vec<(CrewLanding, [Vec<u8>; SEATS])> = self
            .worlds(view)
            .into_iter()
            .map(|world| {
                let mut kept = world.clone();
                reroll(&mut kept, &Default::default());
                let unused = rollout(kept, round, &w).1;
                (world, unused)
            })
            .collect();
        let score = |action: &Action| -> f64 {
            let Action::Reroll { dice } = action else {
                return f64::NEG_INFINITY;
            };
            worlds
                .iter()
                .map(|(world, unused)| {
                    let mut choice = unused.clone();
                    choice[me] = dice.clone();
                    let mut next = world.clone();
                    reroll(&mut next, &choice);
                    rollout_to(next, round, &w, self.search.depth, only(me)).0
                })
                .sum()
        };
        let mut best = (f64::NEG_INFINITY, &legal[0]);
        for action in legal {
            let v = score(action);
            if v > best.0 {
                best = (v, action);
            }
        }
        best.1.clone()
    }

    fn choose_placement(&mut self, view: &View, legal: &[Action]) -> Action {
        if legal.len() == 1 {
            return legal[0].clone();
        }
        let w = self.weights;
        let me = view.player;
        let round = view.board.round;
        let worlds = self.worlds(view);

        // One candidate per distinct resulting table, best looking first.
        let mut candidates: Vec<(f64, &Action, CrewLanding)> = Vec::new();
        for action in legal.iter().filter(|a| **a != Action::SpendReroll) {
            let next = after(&worlds[0], me, action);
            let same = candidates
                .iter()
                .any(|(_, _, c)| c.board() == next.board() && c.dice(me) == next.dice(me));
            if !same {
                candidates.push((value(&next, only(me), &w), action, next));
            }
        }
        candidates.sort_by(|a, b| b.0.total_cmp(&a.0));
        candidates.truncate(self.search.candidates);
        let Some(first) = candidates.first() else {
            return legal[0].clone();
        };
        let top = first.0;
        candidates.retain(|c| c.0 >= top - self.search.margin);
        let first = &candidates[0];
        let mut best = (first.0, first.1);
        // A token is only weighed before the first die of the round is placed.
        let can_reroll = legal.contains(&Action::SpendReroll) && view.dice.len() == DICE_PER_SEAT;
        if candidates.len() == 1 && (!can_reroll || best.0 >= GOOD_ENOUGH) {
            return best.1.clone();
        }

        let samples = worlds.len() as f64;
        if self.search.samples > 0 {
            best.0 = f64::NEG_INFINITY;
            for (_, action, _) in &candidates {
                let total: f64 = worlds
                    .iter()
                    .map(|world| {
                        rollout_to(
                            after(world, me, action),
                            round,
                            &w,
                            self.search.depth,
                            if self.search.depth == 0 {
                                [true; SEATS]
                            } else {
                                only(me)
                            },
                        )
                        .0
                    })
                    .sum();
                if total / samples > best.0 {
                    best = (total / samples, action);
                }
            }
        }

        if can_reroll && self.search.samples > 0 && best.0 < GOOD_ENOUGH {
            let total: f64 = worlds
                .iter()
                .map(|world| {
                    let unused = rollout(world.clone(), round, &w).1;
                    let mut next = after(world, me, &Action::SpendReroll);
                    reroll(&mut next, &unused);
                    rollout(next, round, &w).0
                })
                .sum();
            if total / samples > best.0 + REROLL_MARGIN {
                return Action::SpendReroll;
            }
        }
        best.1.clone()
    }
}

impl Agent<CrewLanding> for Crew {
    fn choose(&mut self, view: &View, legal: &[Action]) -> Action {
        if view.board.phase == Phase::Reroll {
            self.choose_reroll(view, legal)
        } else {
            self.choose_placement(view, legal)
        }
    }
}

/// One planned placement and the table it expects.
#[derive(Clone, Debug)]
struct Step {
    seat: PlayerId,
    round: usize,
    placed: Vec<PlacedDie>,
    hand: Vec<u8>,
    action: Action,
}

/// The placements that led to a table, newest first.
struct Path {
    seat: PlayerId,
    action: Action,
    parent: Option<Rc<Path>>,
}

struct Node {
    game: CrewLanding,
    value: f64,
    path: Option<Rc<Path>>,
}

/// The best plan of the round: its table, value and steps in order.
struct Plan {
    value: f64,
    steps: Vec<Step>,
}

/// Identifies tables that differ only in the order of the placements.
fn key(game: &CrewLanding) -> u64 {
    use std::hash::{Hash, Hasher};
    let board = game.board();
    let mut h = std::collections::hash_map::DefaultHasher::new();
    let mut placed: Vec<(PlayerId, usize, u8)> = board
        .placed
        .iter()
        .map(|d| {
            let slot = Slot::ALL.iter().position(|&s| s == d.slot);
            (d.seat, slot.unwrap_or(Slot::ALL.len()), d.value)
        })
        .collect();
    placed.sort_unstable();
    placed.hash(&mut h);
    (board.round, board.position, &board.planes, board.axis).hash(&mut h);
    (board.gear, board.flaps, board.brakes, board.coffee).hash(&mut h);
    (board.reroll_tokens, board.turn, board.outcome.is_some()).hash(&mut h);
    for seat in 0..SEATS {
        game.dice(seat).hash(&mut h);
    }
    h.finish()
}

/// Beam search over the placements of the current round.
fn plan(start: CrewLanding, width: usize, w: &Weights) -> Plan {
    let round = start.board().round;
    let mut beam = vec![Node {
        value: value(&start, [true; SEATS], w),
        game: start.clone(),
        path: None,
    }];
    while beam.iter().any(|n| !round_done(&n.game, round)) {
        let mut next = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for node in beam {
            if round_done(&node.game, round) {
                next.push(node);
                continue;
            }
            let seat = node.game.to_act()[0];
            for action in placements(&node.game, seat) {
                let game = after(&node.game, seat, &action);
                if !seen.insert(key(&game)) {
                    continue;
                }
                next.push(Node {
                    value: value(&game, [true; SEATS], w),
                    game,
                    path: Some(Rc::new(Path {
                        seat,
                        action,
                        parent: node.path.clone(),
                    })),
                });
            }
        }
        next.sort_by(|a, b| b.value.total_cmp(&a.value));
        next.truncate(width);
        beam = next;
        if beam.is_empty() {
            break;
        }
    }
    let best = beam.into_iter().next().unwrap_or_else(|| {
        unreachable!("the acting seat always has a placement");
    });
    let mut moves = Vec::new();
    let mut at = best.path.as_ref();
    while let Some(node) = at {
        moves.push((node.seat, node.action.clone()));
        at = node.parent.as_ref();
    }
    moves.reverse();
    let mut game = start;
    let mut steps = Vec::with_capacity(moves.len());
    for (seat, action) in moves {
        let next = after(&game, seat, &action);
        steps.push(Step {
            seat,
            round,
            placed: game.board().placed.clone(),
            hand: game.dice(seat).to_vec(),
            action,
        });
        game = next;
    }
    Plan {
        value: best.value,
        steps,
    }
}

/// The dice each seat spends for nothing in the planned round.
fn unused(start: &CrewLanding, steps: &[Step]) -> [Vec<u8>; SEATS] {
    let mut game = start.clone();
    let mut out: [Vec<u8>; SEATS] = Default::default();
    for step in steps {
        let next = after(&game, step.seat, &step.action);
        out[step.seat].extend(wasted(game.board(), next.board(), &step.action));
        game = next;
    }
    out
}

/// Plays both seats with both hands in sight.
#[derive(Clone, Debug)]
pub struct TeamOracle {
    rng: Rng,
    weights: Weights,
    width: usize,
    /// The rest of the planned round, next step last.
    plan: Vec<Step>,
    /// The dice to give back in the announced reroll.
    rerolls: Option<[Vec<u8>; SEATS]>,
}

impl TeamOracle {
    pub fn new(seed: u64) -> Self {
        TeamOracle::with_effort(seed, Effort::default())
    }

    pub fn with_effort(seed: u64, effort: Effort) -> Self {
        TeamOracle {
            rng: Rng::seed_from_u64(seed),
            weights: Weights::default(),
            width: effort.oracle_width(),
            plan: Vec::new(),
            rerolls: None,
        }
    }

    pub fn with_width(mut self, width: usize) -> Self {
        self.width = width.max(1);
        self
    }

    pub fn with_weights(mut self, weights: Weights) -> Self {
        self.weights = weights;
        self
    }

    /// A copy of the game with the same hands but other future rolls.
    fn private(&mut self, game: &CrewLanding) -> CrewLanding {
        let mut copy = CrewLanding::determinize(&game.view(0), &mut self.rng);
        for seat in 0..SEATS {
            copy.set_dice(seat, game.dice(seat));
        }
        copy
    }

    /// The action of `seat`, which must be to act.
    pub fn choose(&mut self, game: &CrewLanding, seat: PlayerId) -> Action {
        let w = self.weights;
        if game.board().phase == Phase::Reroll {
            let choice = match &self.rerolls {
                Some(choice) => choice.clone(),
                None => {
                    // The partner announced it: give back what the plan wastes.
                    let mut kept = self.private(game);
                    reroll(&mut kept, &Default::default());
                    let best = plan(kept.clone(), self.width, &w);
                    unused(&kept, &best.steps)
                }
            };
            let mut hand = game.dice(seat).to_vec();
            let mut dice = choice[seat].clone();
            dice.retain(|d| {
                let held = hand.iter().position(|h| h == d);
                if let Some(i) = held {
                    hand.remove(i);
                }
                held.is_some()
            });
            dice.sort_unstable();
            self.plan.clear();
            return Action::Reroll { dice };
        }
        self.rerolls = None;

        let board = game.board();
        if let Some(step) = self.plan.pop() {
            let as_planned = step.seat == seat
                && step.round == board.round
                && step.placed == board.placed
                && step.hand == game.dice(seat);
            if as_planned && game.legal_actions(seat).contains(&step.action) {
                return step.action;
            }
        }

        let start = self.private(game);
        let best = plan(start.clone(), self.width, &w);
        let can_reroll = game.legal_actions(seat).contains(&Action::SpendReroll);
        if can_reroll && best.value < GOOD_ENOUGH {
            let choice = unused(&start, &best.steps);
            let mut total = 0.0;
            for _ in 0..ORACLE_REROLL_SAMPLES {
                let mut next = self.private(game);
                next = after(&next, seat, &Action::SpendReroll);
                reroll(&mut next, &choice);
                total += plan(next, self.width.div_ceil(3), &w).value;
            }
            if total / ORACLE_REROLL_SAMPLES as f64 > best.value + REROLL_MARGIN {
                self.plan.clear();
                self.rerolls = Some(choice);
                return Action::SpendReroll;
            }
        }
        self.plan = best.steps;
        self.plan.reverse();
        match self.plan.pop() {
            Some(step) => step.action,
            None => game.legal_actions(seat).remove(0),
        }
    }
}

/// Which bot sits on a seat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BotKind {
    Crew,
    Oracle,
    Random,
}

impl BotKind {
    pub const ALL: [BotKind; 3] = [BotKind::Crew, BotKind::Oracle, BotKind::Random];

    pub fn as_str(self) -> &'static str {
        match self {
            BotKind::Crew => "crew",
            BotKind::Oracle => "oracle",
            BotKind::Random => "random",
        }
    }
}

impl std::str::FromStr for BotKind {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, String> {
        BotKind::ALL
            .into_iter()
            .find(|k| k.as_str() == s)
            .ok_or_else(|| format!("unknown bot `{s}` (crew, oracle or random)"))
    }
}

enum Seat {
    Crew(Box<Crew>),
    /// Shares the team's oracle.
    Oracle,
    Random(RandomAgent),
}

/// Two seated bots.
pub struct Team {
    seats: [Seat; SEATS],
    oracle: TeamOracle,
}

impl Team {
    pub fn new(kinds: [BotKind; SEATS], seed: u64) -> Self {
        Team::with_effort(kinds, seed, Effort::default())
    }

    pub fn with_effort(kinds: [BotKind; SEATS], seed: u64, effort: Effort) -> Self {
        let seed_of = |seat: usize| seed.wrapping_mul(1_000_003).wrapping_add(seat as u64 + 1);
        Team {
            seats: std::array::from_fn(|seat| match kinds[seat] {
                BotKind::Crew => Seat::Crew(Box::new(Crew::with_effort(seed_of(seat), effort))),
                BotKind::Oracle => Seat::Oracle,
                BotKind::Random => Seat::Random(RandomAgent::new(seed_of(seat))),
            }),
            oracle: TeamOracle::with_effort(seed_of(SEATS), effort),
        }
    }

    /// The joint action of the seats to act; empty when the game is over.
    pub fn joint(&mut self, game: &CrewLanding) -> Vec<(PlayerId, Action)> {
        game.to_act()
            .into_iter()
            .map(|seat| {
                let action = match &mut self.seats[seat] {
                    Seat::Crew(bot) => bot.choose(&game.view(seat), &game.legal_actions(seat)),
                    Seat::Oracle => self.oracle.choose(game, seat),
                    Seat::Random(bot) => Agent::<CrewLanding>::choose(
                        bot,
                        &game.view(seat),
                        &game.legal_actions(seat),
                    ),
                };
                (seat, action)
            })
            .collect()
    }
}
