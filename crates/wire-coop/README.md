# wire-coop

**Wire Co-op**: an original engine for the generic mechanics of a cooperative wire-cutting deduction game for 2-5 players, built on the `engine` crate. It has no I/O, so it also builds for WebAssembly.

The crate ships rules, a deduction bot and a batch simulator. It ships **no real content**: the missions and wires in `data/` are invented examples (their descriptions start with "Example"). Missions, special wires and texts of any published game never belong in this repository; the owner adds their own content as data files (see [Data format](#data-format)).

## Rules

- The team shares a deck of numbered wires (default: values 1-12, 4 copies of each = 48 wires) plus optional special wires defined in data. Every player is dealt a row, face down and sorted ascending, so the position of a wire in the row tells a bit about it. A special wire has a fractional sort position (for example `3.5`, between the 3s and the 4s), so its place in the row leaks information too.
- On a turn the active player does exactly one of:
  - **Guess:** point at one uncut wire of another player and name a wire type the actor holds uncut. Right: both wires are cut (revealed). Wrong: the shared **failure counter** advances by 1 and the pointed-at wire gets a public **info token** showing its true type. The named type is public as well (the actor said it aloud) unless the mission turns `public_claims` off.
  - **Solo cut:** cut every remaining uncut copy of a type when the actor holds all of them (unless the mission turns `solo_cut` off).
- Win: every wire that must be cut is cut. Lose: the failure counter reaches the mission's `failure_limit` (default: the number of players), a wire of a kind with `ends_game_on_cut` is revealed (the usual example is a *hazard*), or nobody can act any more (a stalemate; only possible with unusual data).
- Wires of a kind with `ends_game_on_cut` do not have to be cut and cannot be named. Wires of a kind with `"nameable": false` cannot be named either.
- A marked wire (info token) is still uncut: it must still be cut, it can be pointed at (a sure hit when named correctly) and it counts as held by its owner. When the actor cuts a wire with a hit, it cuts a face-down copy of the named type first and a marked one last.
- A player without a legal action (no uncut wire that can be named) is skipped; play continues with the next seat. After each action the turn passes to the next seat.
- Score: `1` for every seat on a win, `0` on a loss or while the game is running.

The engine plays one action per turn, so `to_act()` always has one seat. Seats are `0..n`. Actions and views are plain serde types with numeric wire ids (see below).

## Ids

The rules work on numbers. The mission data names wire types with keys (`number:3`, `hazard:3.5`); `resolve_wires` (in `src/data.rs`) maps the types used in a mission to a table sorted by sort position, once at setup. The **wire id** is the index into that table, so comparing ids compares sort positions. The table is public: a `View` carries it (`wires`: key, kind, number, position, copies, `ends_game_on_cut`, `nameable`), so a client can join ids to names and art through the key.

| Thing | Id |
|---|---|
| Seat | `0..n` |
| Wire type | index into `wires` of the state or view |
| Slot | index into the sorted row of a seat |

## Data format

All data uses string keys, registries and sparse maps, like `civ-draft`. Unknown fields are rejected, so typos are caught at load time. `data/wires.json` and `data/missions.json` are built in with `include_str!`; user files are loaded with `Registry::from_json` and `MissionSet::from_json` (the simulator takes `--wires-file` and `--missions-file`).

### Wire registry: `data/wires.json`

```json
{
  "kinds": {
    "number": {"values": [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12], "copies": 4},
    "hazard": {"sort_pos": [3.5, 8.5], "copies": 1, "ends_game_on_cut": true},
    "neutral": {"sort_pos": [6.25], "copies": 2}
  }
}
```

| Field | Meaning |
|---|---|
| `values` | Numbered wires: one type per value, sort position = the value. Key `kind:value`. |
| `sort_pos` | Wires without a number: one type per fractional position. Key `kind:position`. |
| `copies` | Copies of each type that exist (the most a mission can use). |
| `ends_game_on_cut` | Revealing such a wire loses at once; it does not have to be cut and cannot be named. Default `false`. |
| `nameable` | Whether players can name this kind. Default: `true` unless `ends_game_on_cut`. |

Every type needs its own sort position over the whole registry (a clash is a load error), and a mission can use at most 128 types.

### Missions: `data/missions.json`

`{"missions": [...]}` (a bare array works too).

```json
{
  "id": "example-hazard",
  "description": "Example mission: ...",
  "players": {"min": 3, "max": 5},
  "wires": {"number": 4, "hazard:3.5": 1, "hazard:8.5": 1},
  "failure_limit": 3,
  "toggles": {"solo_cut": true, "public_claims": true},
  "setup": {},
  "rules": {}
}
```

| Field | Meaning |
|---|---|
| `id` | Unique mission id. |
| `players` | `min`/`max` seats, at least 2. |
| `wires` | **Sparse map** of copies in play. A kind name (`"number": 4`) sets every type of that kind; a type key (`"hazard:3.5": 1`) sets one type and overrides the kind entry. Missing means 0. At most the registry's `copies`. |
| `failure_limit` | Failures that lose. Missing: the number of players. |
| `toggles` | `solo_cut` and `public_claims`, both default `true`. |
| `setup`, `rules` | Optional free-form objects reserved for later setup and rule effects. The engine stores and ignores them. |

The wires are shuffled and dealt round-robin (hands differ by at most one wire), each row is sorted, and a seeded random seat starts.

## Library

```rust
use engine::{play, Game};
use wire_coop::{Config, DeductionAgent, RandomAgent, WireCoop};

let config = Config::builtin_mission("example-basic").unwrap();
let mut game = WireCoop::new_game(&config, 4, 1).unwrap();
// `play` takes one `engine::Agent` per seat.
```

- `WireCoop` implements `engine::Game`: seeded `new_game`, `to_act`, `legal_actions` (`SoloCut` first, then every `Guess`), `apply`, per-seat `view`, `scores` and `determinize`.
- `WireCoop::new_with_deal(config, deal)` starts a game with a chosen deal (`deal[p]` lists the wire keys of seat `p`); used by the tests and handy for puzzles.
- `View` holds the own row (all wires), the others' rows (only cut and marked wires), the table of wire types, the failure counter and limit, the active seat, the outcome and the public log of guesses and solo cuts.
- `Action` JSON: `{"type": "guess", "target": 1, "slot": 3, "wire": 5}` and `{"type": "solo_cut", "wire": 5}`.
- `determinize(view, rng)` draws a full state that reproduces the view exactly and is consistent with sorted rows, cut wires, tokens, copy counts and public claims (a seat that failed a guess holds the named type).

### Deduction

`Knowledge` (in `src/knowledge.rs`) is built from a view:

1. **Constraint propagation** gives each face-down wire the set of types it can still be: bounds from the known neighbours in its sorted row, copy counts of the types, and the public claims, repeated until nothing changes. A guess whose slot has a single possible type is certain.
2. **Sampling** draws fills of the unseen wires that follow the dealing odds. Face-down wires between two known wires are an unordered bag that is sorted afterwards; a random walk of swaps over the valid matchings samples them uniformly. `Knowledge::chain` starts the walk.

`DeductionAgent` (an `engine::Agent`) solo-cuts when it can, takes certain guesses, and otherwise estimates the chance of every (wire, type it holds) pair from 64 sampled fills and picks the best, keeping away from wires that might end the game. `RandomAgent` (the engine's uniform random agent) is the baseline.

## Simulator

```text
cargo run --release -p wire-coop --bin wire-sim -- \
    --mission example-basic --players 4 --games 10000 --seed 1 [--missions-file path] [--json]
```

| Option | Meaning |
|---|---|
| `--mission <id>` | Mission to play (default `example-basic`). |
| `--players <n>` | Seats (default 4). |
| `--games <n>` | Games (default 1000). |
| `--seed <n>` | Base seed (default 1); game `i` uses a seed derived from it, so results do not depend on threads. |
| `--agent <deduction\|random>` | Bot on every seat (default `deduction`). |
| `--missions-file <path>` | Missions from a file instead of the built-in ones. |
| `--wires-file <path>` | Wire registry from a file instead of the built-in one. |
| `--threads <n>` | Worker threads (default: all cores). |
| `--list` | List the missions and exit. |
| `--json` | Print the summary as JSON. |

It prints the win rate with a 95% Wilson confidence interval, the average failures used, the average turns (actions) and the loss causes (`failure_limit`, `hazard`, `stalemate`):

```text
mission example-basic  players 4  agent deduction  games 10000  seed 1
win rate      21.97%  (95% CI 21.17% - 22.79%)  [2197 wins]
avg failures  3.70
avg turns     19.2
loss by failure_limit  7803  (100.0% of losses)
```

10000 games of the default mission take a few seconds in release mode. The same functions are available as a library (`wire_coop::sim`) for tests and balancing tools.

## Tests

`cargo test -p wire-coop`:

- `tests/rules.rs`: correct and wrong guesses, token placement, solo cuts, hazard loss, failure limit, win, skipped seats, stalemate, illegal actions, setup.
- `tests/data.rs`: the built-in files and the loader errors.
- `tests/determinize.rs`: property tests that every determinization reproduces the view and is consistent with rows, counts and claims, that the deduced sets always contain the real wire, and that sampling follows the dealing odds.
- `tests/simulation.rs`: the deduction bot beats the random bot by a wide margin on the default mission.
