# wire-coop

**Wire Co-op**: an original engine for the generic mechanics of a cooperative wire-cutting deduction game for 2-5 players, built on the `engine` crate. It has no I/O, so it also builds for WebAssembly.

The crate ships rules, a deduction bot and a batch simulator. Missions and equipment are **data**: the owner adds their own as JSON files, without Rust changes (see [Data format](#data-format) and the [JSON Schemas](#json-schemas)). It ships **no real content**: the wires, missions and equipment cards in `data/` are invented examples (their ids and descriptions start with "example" / "Example"). Missions, special wires, equipment, names and texts of any published game never belong in this repository.

## Rules

- The team shares a deck of numbered wires (default: values 1-12, 4 copies of each = 48 wires) plus optional special wires defined in data. Every player is dealt a row, face down and sorted ascending, so the position of a wire in the row tells a bit about it. A special wire has a fractional sort position (for example `3.5`, between the 3s and the 4s), so its place in the row leaks information too.
- On a turn the active player does exactly one **main action**:
  - **Guess:** point at one uncut wire of another player and name a wire type the actor holds uncut. Right: both wires are cut (revealed). Wrong: the shared **failure counter** advances by 1 and the pointed-at wire gets a public **info token** showing its true type. The named type is public as well (the actor said it aloud) unless the mission turns `public_claims` off.
  - **Solo cut:** cut every remaining uncut copy of a type when the actor holds all of them (unless the mission turns `solo_cut` off).
  - **Double guess:** a guess that names two types (equipment).
- Before the main action the active player may take any number of **free actions**, which do not end the turn and are not counted as turns: announce one of their own wires (mission rule `communication`) and use equipment (`reveal_parity`, `compare`, `swap_wires`, `peek`). The turn passes to the next seat only after a main action.
- Win: every wire that must be cut is cut. Lose: the failure counter reaches the mission's `failure_limit` (default: the number of players), a wire of a kind with `ends_game_on_cut` is revealed (the usual example is a *hazard*), the mission's `turn_limit` runs out, or nobody can act any more (a stalemate).
- Wires of a kind with `ends_game_on_cut` do not have to be cut and cannot be named. Wires of a kind with `"nameable": false` cannot be named either.
- A marked wire (info token) is still uncut: it must still be cut, it can be pointed at (a sure hit when named correctly) and it counts as held by its owner. When the actor cuts a wire with a hit, it cuts a face-down copy of the named type first and a marked one last.
- A player without a legal main action (no uncut wire that can be named) is skipped; play continues with the next seat.
- Score: `1` for every seat on a win, `0` on a loss or while the game is running.

The engine plays one action per step, so `to_act()` always has one seat. Seats are `0..n`. Actions and views are plain serde types with numeric wire ids (see below).

Without the `solo_cut` rule a player who holds more than half of the copies of a type can never cut them (a hit needs a copy of another player), so many deals cannot be won; `wire-sim --compare` shows it for `example-silent`.

### Mission rules

All are optional and set in the `rules` and `setup` objects of a mission (details in [Missions](#missions-datamissionsjson)):

| Option | Effect |
|---|---|
| `failure_limit` | Failures that lose (default: the number of players). |
| `wires` | Which wires are in play, including the **hazard** and **neutral** counts (`"hazard:3.5": 1`). |
| `rules.hidden_tokens` | A wrong guess gives **no** info token: the wire stays face down. The named type is still public (unless `public_claims` is off), and a hazard is still fatal. |
| `rules.sequence` | Ordered **groups** of wire types. A type can only be named (guessed or solo-cut) once every wire of the groups before its group is cut. Types in no group are free. A seat that holds only locked wires is skipped. |
| `rules.turn_limit` | The team loses when this many main actions are done without a win. |
| `rules.no_solo_cut` / `toggles.solo_cut` | The same switch: no solo cuts. |
| `setup.face_up_start` | Wires per player (random) that start face up, with a public info token. |
| `rules.communication` | Every player may announce the type of one of their own face-down wires once per game (a free action); it gets a public info token. |

### Equipment

Equipment cards are held by the team (the config lists them; the simulator takes `--equipment a,b`). Each card has `uses` and an `effect`. Using a card is an engine action (below), and the result is public in the log, except `peek`, which only the actor sees.

| Effect | Parameters | Action | What it does |
|---|---|---|---|
| `reveal_parity` | `modulus` (default 2) | free | The table learns the number of one face-down wire of another player modulo `modulus` (2 = odd or even). A wire without a number has no residue, which the table learns as well. |
| `compare` | `or_equal` (default false) | free | The table learns whether face-down wire A sorts below B (below or equal). One of the two may be a wire of the actor. |
| `double_guess` | none | main | One guess names two different types the actor holds; a hit if the wire is either of them. A miss costs one failure; both types are named publicly. |
| `absorb_failure` | none | passive | A wrong guess does not advance the failure counter (a hazard is not absorbed). Each absorbed failure spends one use. |
| `swap_wires` | none | free | Two players swap one face-down wire each, blindly; both rows are sorted again, so facts about those rows from before are stale. |
| `peek` | none | free | The actor secretly sees one face-down wire of another player. |

## Ids

The rules work on numbers. The mission data names wire types with keys (`number:3`, `hazard:3.5`); `resolve_wires` (in `src/data.rs`) maps the types used in a mission to a table sorted by sort position, once at setup. The **wire id** is the index into that table, so comparing ids compares sort positions. The table is public: a `View` carries it (`wires`: key, kind, number, position, copies, `ends_game_on_cut`, `nameable`), so a client can join ids to names and art through the key. Equipment cards are in `View.equipment` (id, effect, uses) with `uses_left`; an action names a card by its index.

| Thing | Id |
|---|---|
| Seat | `0..n` |
| Wire type | index into `wires` of the state or view |
| Slot | index into the sorted row of a seat |
| Equipment card | index into `equipment` of the state or view |

## Data format

All data uses string keys, registries and sparse maps, like `civ-draft`. Unknown fields are rejected, so typos are caught at load time. `data/wires.json`, `data/missions.json` and `data/equipment.json` are built in with `include_str!`; user files are loaded with `Registry::from_json`, `MissionSet::from_json` and `EquipmentSet::from_json` (the simulator takes `--wires-file`, `--missions-file` and `--equipment-file`).

### JSON Schemas

`data/schema/` holds a JSON Schema (2020-12) for every file: [`wires.schema.json`](data/schema/wires.schema.json), [`missions.schema.json`](data/schema/missions.schema.json) and [`equipment.schema.json`](data/schema/equipment.schema.json). Point an editor at them (for VS Code, `json.schemas`) for completion and checking while you write data. `tests/schema.rs` checks that the schemas accept exactly what the loaders accept. The schemas cannot express cross-field rules (`players.min <= players.max`, unique ids, wires that exist in the registry); the loaders report those.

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
  "id": "my-mission",
  "description": "...",
  "players": {"min": 3, "max": 5},
  "wires": {"number": 4, "hazard:6.5": 1},
  "failure_limit": 4,
  "toggles": {"solo_cut": true, "public_claims": true},
  "setup": {"face_up_start": 1},
  "rules": {
    "hidden_tokens": true,
    "sequence": [[1, 2, 3, 4], [5, 6, 7, 8], [9, 10, 11, 12]],
    "turn_limit": 40,
    "communication": true
  }
}
```

| Field | Meaning |
|---|---|
| `id` | Unique mission id. |
| `players` | `min`/`max` seats, at least 2. |
| `wires` | **Sparse map** of copies in play. A kind name (`"number": 4`) sets every type of that kind; a type key (`"hazard:3.5": 1`) sets one type and overrides the kind entry. Missing means 0. At most the registry's `copies`. |
| `failure_limit` | Failures that lose. Missing: the number of players. |
| `toggles` | `solo_cut` and `public_claims`, both default `true`. |
| `setup.face_up_start` | Wires per player that start face up with a public info token (default 0, capped by the row length). |
| `rules.hidden_tokens` | Wrong guesses leave no info token (default `false`). |
| `rules.sequence` | List of groups (lists) of wire types, in the order they must be cut. An entry is a number (`3` = `number:3`) or a type key (`"neutral:6.25"`). Every entry must be a wire in play that is not a hazard and appear once. |
| `rules.turn_limit` | Main actions after which an unwon game is lost. |
| `rules.no_solo_cut` | The same as `toggles.solo_cut: false`. |
| `rules.communication` | One announcement per player (default `false`). |

The wires are shuffled and dealt round-robin (hands differ by at most one wire), each row is sorted, a seeded random seat starts, and `face_up_start` wires per row are marked.

### Equipment: `data/equipment.json`

`{"equipment": [...]}` (a bare array works too).

```json
{
  "equipment": [
    {"id": "my-lens", "description": "...", "uses": 2, "effect": {"type": "peek"}},
    {"id": "my-mod3", "uses": 1, "effect": {"type": "reveal_parity", "modulus": 3}},
    {"id": "my-order", "uses": 2, "effect": {"type": "compare", "or_equal": true}}
  ]
}
```

| Field | Meaning |
|---|---|
| `id` | Unique card id. |
| `uses` | Uses per game, at least 1. |
| `effect` | `{"type": ...}` plus the parameters of the [effect](#equipment): `reveal_parity`, `compare`, `double_guess`, `absorb_failure`, `swap_wires` or `peek`. |

The built-in examples are `example-parity-probe` (`reveal_parity`), `example-twin-guess` (`double_guess`), `example-safety-fuse` (`absorb_failure`) and `example-spyglass` (`peek`). The built-in example missions are `example-basic`, `-hazard`, `-neutral`, `-short`, `-silent` and (for the options above) `-ordered`, `-blind-tokens` and `-countdown`.

**To add content:** write a missions and/or equipment file, then run `wire-sim --missions-file my-missions.json --equipment-file my-cards.json --equipment my-lens --mission my-mission` (or `--compare`). In code, `Config { registry, mission, equipment }` takes them too (`Config::new(mission).with_equipment(cards)`).

## Library

```rust
use engine::{play, Game};
use wire_coop::{Config, DeductionAgent, EquipmentSet, RandomAgent, WireCoop};

let cards = EquipmentSet::builtin().pick(&["example-spyglass"]).unwrap();
let config = Config::builtin_mission("example-basic").unwrap().with_equipment(cards);
let mut game = WireCoop::new_game(&config, 4, 1).unwrap();
// `play` takes one `engine::Agent` per seat.
```

- `WireCoop` implements `engine::Game`: seeded `new_game`, `to_act`, `legal_actions` (main actions first: `SoloCut`, `Guess`, `DoubleGuess`; then the free actions), `apply`, per-seat `view`, `scores` and `determinize`.
- `WireCoop::new_with_deal(config, deal)` starts a game with a chosen deal (`deal[p]` lists the wire keys of seat `p`; nothing starts face up); used by the tests and handy for puzzles.
- `View` holds the own row (all wires), the others' rows (only cut and marked wires, and the wires the viewer peeked at), the table of wire types, the failure counter and limit, the rules, the equipment with `uses_left`, who announced, the active seat, the outcome and the public log.
- `Action` JSON (`card` is the index of the equipment card):
  - `{"type": "guess", "target": 1, "slot": 3, "wire": 5}`, `{"type": "solo_cut", "wire": 5}`,
  - `{"type": "double_guess", "card": 0, "target": 1, "slot": 3, "wire": 5, "other": 6}`,
  - `{"type": "announce", "slot": 2}`,
  - `{"type": "reveal_parity", "card": 0, "target": 1, "slot": 3}`, `{"type": "peek", "card": 0, "target": 1, "slot": 3}`,
  - `{"type": "compare", "card": 0, "a": {"player": 1, "slot": 0}, "b": {"player": 2, "slot": 1}}`, `{"type": "swap_wires", ...}` (same shape).
- `Event` (the public log) has one variant per action (`guess`, `solo_cut`, `double_guess`, `announce`, `parity`, `compare`, `peek`, `swap`) and `absorb` for a cancelled failure. `peek` does not show the wire.
- `determinize(view, rng)` draws a full state that reproduces the view exactly and is consistent with sorted rows, cut wires, tokens, copy counts, public claims and the facts of equipment (a seat that failed a guess holds the named type; a parity or order fact holds).

### Deduction

`Knowledge` (in `src/knowledge.rs`) is built from a view:

1. **Constraint propagation** gives each face-down wire the set of types it can still be: bounds from the known neighbours in its sorted row, copy counts of the types, the public claims and the facts of the log, repeated until nothing changes. A guess whose slot has a single possible type is certain. The facts are the residue of `reveal_parity`, the order of `compare` (also between two unknown wires), the types a failed guess was not when `hidden_tokens` leaves no token, and wires that were peeked at or announced (known). A `swap_wires` re-sorts two rows, so the facts and claims about those two seats from before it are dropped.
2. **Sampling** draws fills of the unseen wires that follow the dealing odds. Face-down wires between two known wires are an unordered bag that is sorted afterwards; a random walk of swaps over the valid matchings samples them uniformly. `Knowledge::chain` starts the walk. Facts bound to single slots cannot be built into that walk, so a fill is rejected and drawn again when `Knowledge::fill_ok` says it breaks one.

`DeductionAgent` (an `engine::Agent`) solo-cuts when it can, announces a wire when the mission allows it (a hazard first, else the type the others most likely hold), takes certain guesses, and otherwise estimates the chance of every (wire, type it holds) pair from 64 sampled fills and picks the best, keeping away from wires that might end the game. **Equipment** is used by a simple value heuristic: when the best guess has a chance below the threshold (`DEFAULT_USE_THRESHOLD` = 0.5, `DeductionAgent::with_threshold`), it takes at most one free action per turn (`peek`, else `reveal_parity`, else `compare`, aimed at the wires it is most likely to hit) or a `double_guess` that raises the chance. `absorb_failure` works by itself; the bot never uses `swap_wires` (a blind swap has no value estimate). `RandomAgent` (the engine's uniform random agent) is the baseline and picks any legal action, equipment included.

## Simulator

```text
cargo run --release -p wire-coop --bin wire-sim -- \
    --mission example-basic --players 4 --games 10000 --seed 1 [--equipment a,b] [--json]
cargo run --release -p wire-coop --bin wire-sim -- --compare [--equipment a,b] [--csv out.csv]
```

| Option | Meaning |
|---|---|
| `--mission <id>` | Mission to play (default `example-basic`). With `--compare`: only this mission. |
| `--players <n>` | Seats (default 4). With `--compare`: only this count. |
| `--games <n>` | Games (default 1000; with `--compare` per mission and player count). |
| `--seed <n>` | Base seed (default 1); game `i` uses a seed derived from it, so results do not depend on threads. |
| `--agent <deduction\|random>` | Bot on every seat (default `deduction`). |
| `--equipment <a,b>` | Equipment cards of the team, by id (the built-in or `--equipment-file` ones). |
| `--compare` | Play **every mission at every player count** from 2 to 5 that it supports and print a table. |
| `--csv <path>` | Also write the results as CSV (one row per mission and player count; a single run writes one row). |
| `--missions-file <path>` | Missions from a file instead of the built-in ones. |
| `--wires-file <path>` | Wire registry from a file instead of the built-in one. |
| `--equipment-file <path>` | Equipment from a file instead of the built-in ones. |
| `--threads <n>` | Worker threads (default: all cores). |
| `--list` | List the missions and equipment and exit. |
| `--json` | Print the summary as JSON (a list with `--compare`). |

A single run prints the win rate with a 95% Wilson confidence interval, the average failures used, the average turns (main actions) and the loss causes (`failure_limit`, `hazard`, `turn_limit`, `stalemate`):

```text
mission example-basic  players 4  agent deduction  games 10000  seed 1
win rate      21.97%  (95% CI 21.17% - 22.79%)  [2197 wins]
avg failures  3.70
avg turns     19.2
loss by failure_limit  7803  (100.0% of losses)
```

`--compare` prints one row per mission and player count, to balance missions and equipment against each other:

```text
mission        players  win rate             95% CI  avg failures  avg turns
example-basic        2   100.00%   99.96% - 100.00%          0.00       22.7
example-basic        3    59.80%   58.84% -  60.76%          2.05       21.9
example-basic        4    21.97%   21.17% -  22.79%          3.70       19.2
example-basic        5    13.34%   12.69% -  14.02%          4.82       19.5
...
```

The CSV has the columns `mission, players, agent, equipment` (ids joined by `;`), `games, seed, wins, win_rate, ci95_low, ci95_high, avg_failures, avg_turns` and one `loss_<cause>` column per loss cause (rates are fractions).

10000 games of the default mission take a few seconds in release mode. The same functions are available as a library (`wire_coop::sim`: `simulate`, `format_table`, `to_csv`, ...) for tests and balancing tools.

## Tests

`cargo test -p wire-coop`:

- `tests/rules.rs`: correct and wrong guesses, token placement, solo cuts, hazard loss, failure limit, win, skipped seats, stalemate, illegal actions, setup.
- `tests/mission_rules.rs`: `hidden_tokens`, `sequence`, `turn_limit`, `no_solo_cut`, `face_up_start` and `communication`.
- `tests/equipment.rs`: the equipment format and every effect (`reveal_parity`, `compare`, `double_guess`, `absorb_failure`, `swap_wires`, `peek`), free actions, the JSON shape of actions and events, and property tests that the deduction stays sound (the real state is always consistent, the facts hold, determinizations reproduce the view) over random games with all effects and rules.
- `tests/data.rs`: the built-in files and the loader errors.
- `tests/schema.rs`: the JSON Schemas accept and reject what the loaders do.
- `tests/determinize.rs`: property tests that every determinization reproduces the view and is consistent with rows, counts and claims, that the deduced sets always contain the real wire, and that sampling follows the dealing odds.
- `tests/simulation.rs`, `tests/bot_and_sim.rs`: the deduction bot beats the random bot by a wide margin, uses equipment below its threshold and gains from it, user JSON missions and cards are simulated, the comparison table and the CSV.
- `tests/cli.rs`: the `wire-sim` binary (`--compare`, `--csv`, `--equipment`, user files).
