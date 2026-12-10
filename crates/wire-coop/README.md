# wire-coop

**Wire Co-op**: an original engine for the generic mechanics of a cooperative wire-cutting deduction game for 2-5 players, built on the `engine` crate. It has no I/O, so it also builds for WebAssembly.

The crate ships rules, a deduction bot and a batch simulator. Missions, equipment and helper cards are **data**: the owner adds their own as JSON files, without Rust changes (see [Data format](#data-format) and the [JSON Schemas](#json-schemas)). The wires, missions and equipment cards in `data/` are invented examples (their ids and developer descriptions start with "example" / "Example"); the Polish mission titles, mission cards and helper texts are written from scratch. Missions, special wires, equipment, characters, names, texts and art of any published game never belong in this repository. "Kable" is the Polish UI name.

## Rules

- The team shares a deck of numbered wires (default: values 1-12, 4 copies of each = 48 wires) plus optional special wires defined in data. A special wire has a fractional sort position (for example `3.5`, between the 3s and the 4s), so its place in a stand leaks information too.
- **Stands.** The wires sit on **stands**: face-down rows, each sorted ascending on its own, so the position of a wire in its stand tells a bit about it. There are always **four stands** (five with five players), dealt round the table in seat order starting with the captain (seat 0). The deck is dealt round-robin over the stands, so their sizes differ by at most one wire.

  | Players | Stands per seat |
  |---|---|
  | 2 | seat 0: stands 0 and 2, seat 1: stands 1 and 3 |
  | 3 | seat 0 (the captain): stands 0 and 3, seats 1 and 2: one each |
  | 4 | one stand each |
  | 5 | one stand each (five stands) |

  A player may use any wire on any of their stands, but takes only one action per turn. Every pointing targets one **stand** (and a slot in it), never a seat, and a player may never point at their own stands.
- **Setup marks.** Before the first turn each player in seat order, starting with the captain, marks one of their own numbered wires with a public **info token** showing its value (one mark per player, even with two stands). Special wires (no value) cannot be marked. A mission may switch the marks off (`rules.setup_marks: false`).
- **Token pool.** There are **two tokens per value for the whole game**. Setup marks, the token a failed guess puts on a wire, announcements and wires that start face up all draw from that one pool, and a token on a cut wire stays on the table. When the pool of a value is empty no token is placed: a setup mark of that value is not allowed, and a failed guess at a wire of that value leaves it face down. That absence is public (the log says `no_token`, and `View.tokens_left` shows the pool), so the table learns that the wire is of a value whose pool is empty; the deduction and the bot use it. Wires without a value (special wires) take no token from the pool and always get one after a failed guess.
- **Mark slots.** Every wire position of a stand has a mark slot in front of it. A token sits in its slot for the rest of the game: it stays after the wire is cut, and the owner sees it too (`Slot::mark`, `SlotView::mark`, public to every seat). The shown value is stored apart from the wire (`Mark { value, exact }`). By default it is the wire's own type. The mission rule `rules.mark_value: "adjacent"` lets a **setup** mark show the wire's value **or the value one below or above** (only values that are in play and still have a token in the pool; the token comes from the pool of the *shown* value). Under it `Action::Mark { own }` shows the true value and `Action::MarkAs { own, shown }` another one; `legal_actions` lists both, and the log event `Mark { wire }` carries the shown value. Every setup mark is then `exact: false` (even a truthful one), so the others only learn that the wire is the shown value or its neighbour: the view hides the wire of such a token, `Knowledge` narrows its domain to the shown value ±1 instead of assuming `mark == wire`, and `determinize` samples both. Tokens of failed guesses, announcements and face-up wires always show the true type. A mark moves with its wire when `swap_wires` sorts a stand again, and a wire with a token is not a target of the information cards.
- **Helpers.** Every player gets one **helper card** (`data/helpers.json`). For now every helper has the same one-use ability, the **double detector** (below). A mission may switch helpers off (`rules.helpers: false`).
- On a turn the active player does exactly one **main action**:
  - **Guess:** point at one uncut wire on a stand of another player and name one of your **own** uncut wires (stand and slot); its type is the guess. You choose the own wire up front, so nobody can read anything into how long you think (for example about holding several copies). Right: exactly those two wires are cut (revealed). Wrong: the shared **failure counter** advances by 1, the pointed-at wire gets a public info token showing its true type (if the pool of that value allows), and the named own wire is public: its type is known to everybody, unless the mission turns `public_claims` off.
  - **Solo cut:** cut every remaining uncut copy of a type when the actor holds all of them, on any of their stands (unless the mission turns `solo_cut` off).
  - **Double guess** (equipment): a guess that names two own wires of different types; on a hit the own wire whose type matched is cut.
  - **Double detector** (helper, once per player): point at **two** uncut wires on the **same stand** of another player and name one own wire. It is a hit if either pointed-at wire has the type of the own wire: that wire is cut (the one with the lower slot if both match) together with the own wire. A miss has the consequences of a failed guess, applied to the first pointed-at wire (failure counter, token, hazard); the second wire is untouched.
- Before the main action the active player may take any number of **free actions**, which do not end the turn and are not counted as turns: announce one of their own wires (mission rule `communication`) and use equipment (`reveal_parity`, `compare`, `swap_wires`, `peek`). The turn passes to the next seat only after a main action.
- Win: every wire that must be cut is cut. Lose: the failure counter reaches the mission's `failure_limit` (default: the number of players), a wire of a kind with `ends_game_on_cut` is revealed (the usual example is a *hazard*), the mission's `turn_limit` runs out, or nobody can act any more (a stalemate).
- Wires of a kind with `ends_game_on_cut` do not have to be cut and cannot be named. Wires of a kind with `"nameable": false` cannot be named either.
- A marked wire (info token) is still uncut: it must still be cut, it can be pointed at (a sure hit when named correctly) and it counts as held by its owner.
- A player without a legal main action (no uncut own wire that can be named) is skipped; play continues with the next seat.
- Score: `1` for every seat on a win, `0` on a loss or while the game is running.

The engine plays one action per step, so `to_act()` always has one seat (also during the setup marks, which are `Mark` actions of the captain first). Seats are `0..n`. Actions and views are plain serde types with numeric wire ids (see below).

Without the `solo_cut` rule a player who holds more than half of the copies of a type can never cut them (a hit needs a copy of another player), so almost every deal is lost; `wire-sim --compare` shows it for `example-silent`.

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
| `setup.face_up_start` | Wires per stand (random) that start face up, with a public info token from the pool (a wire whose pool is empty stays face down). |
| `rules.setup_marks` | Every player marks one own wire before the first turn (default `true`). |
| `rules.helpers` | Every player gets a helper card (default `true`). |
| `rules.mark_value` | What a setup mark may show: `exact` (default, the wire's own value) or `adjacent` (its value or one below or above; see [Mark slots](#rules)). |
| `rules.communication` | Every player may announce the type of one of their own face-down wires once per game (a free action); it gets a public info token when the pool of its value allows. |
| `rules.goal` | An optional [goal](#goals) that replaces the win condition (default: none). |

### Goals

A goal is data (`"rules": {"goal": {"type": "streak", "length": 6}}`), at most one per mission, and public: `View.rules.goal` carries it with the random choices made (`target`, `seat`, mined `values`). The built-in missions have none; the lab (option `goal`) and `wire-sim --goal <id>` put one on any mission. All the other ways to lose (failure limit, hazard, turn limit, stalemate) stay.

| `type` (preset ids) | Win | Rules |
|---|---|---|
| `red_hunt` (`red_hunt`, `red_hunt_forgiving`) | Cut `players + 1` game-ending wires. | A mission with fewer of them gets more from the registry (one copy each, spread over the positions). Extra main action `declare`: point at a wire of another seat and call it game-ending. Right: it is cut. Wrong: the game is lost (`wrong_declaration`); with `forgiving` it costs 2 failures and the wire gets a token. A declaration needs no own wire. A normal guess at a game-ending wire still loses. |
| `streak` (`streak`, `streak_forgiving`) | Cut `length` (6) consecutive values in ascending order. | One cutting move (guess, detector, solo cut) is one step. A miss resets the streak; a cut of any other value starts a new one at that value, a wire without a number resets it. With `forgiving` a miss steps back one and other cuts do not break it. A streak that cannot be finished (no uncut wire of a needed value) is dropped; when no run of `length` values is left at all, the game is lost (`goal_impossible`). |
| `vip` | The stands of one seat have no wire left to cut. | The seat is random (`seat` fixes it). Game-ending wires on its stands do not count. |
| `core` | As `vip`. | No cut may empty the stands of the seat while another seat still holds a wire (such moves are not legal; uncut counts are public, so this leaks nothing). A random seat holds two equal wires (any seat if none does). Not playable with game-ending wires. |
| `minefields` | Every wire of the other values is cut. | `count` (2) random values are mined (`values` fixes them) and public. A mined value cannot be named or solo-cut. A mined wire that is pointed at is removed and costs 2 failures (an `absorb_failure` card may absorb each); the move does nothing else. Mined values do not block a `sequence`. |
| `collector` | At least two wires cut of `values` (8) different values. | Needs that many values with two copies in play. |

### Turn rules and events

Optional `rules` switches, all off by default and public; they work with any mission. The built-in missions use none. The lab (options `rules`, `on_value_closed`, `on_miss`) and `wire-sim` (`--rules`, `--on-close`, `--on-miss`) switch them on. "A life" is one step of the failure counter (`failure_limit - failures` lives); lives never go above the limit, and `absorb_failure` cards can cancel a lost life.

| Rule | What it does |
|---|---|
| `value_die` | Each turn is a 2d6 roll. The value is offered from the captain in seat order (seats without wires are skipped). A seat takes it by cutting that value (guess, solo cut or double detector; no double guess) or passes (`pass`). If nobody takes it, a life is lost. A hit restores **all** lives; a miss costs a life and leaves a public `not X` mark (`not_values`) instead of an info token (a hazard still ends the game). A value with nothing left to cut becomes the next lower one, else the highest; when no number is left, turns are normal. A turn is one roll (`turn_limit` counts rolls). Cannot be combined with `fuse` or the goal `red_hunt`. |
| `bet` | A guess may be doubled (`bet_guess`): a hit gives a life back, a miss costs one more (2 in total; 3 on a mine). |
| `fuse` | A round (the turn order passes the first seat again) without any cut costs a life. |
| `bomb_in_hand` | One seat (first the captain) holds the bomb: it may not guess, declare or use a free guess, only solo-cut or `pass`. The bomb moves to the next seat after every cut. If the bomb would stop everybody, it moves on. |

**Events** draw a random ability from a list each time a trigger happens: `"events": {"on_value_closed": [...], "on_miss": [...]}`. An empty list switches the trigger off; an ability listed twice is twice as likely. `on_value_closed` fires once per value whose last wire is cut, `on_miss` after every missed guess (not after a free one). Nothing is drawn once the game is decided.

| Ability | What it does |
|---|---|
| `peek` | The actor secretly sees a random face-down wire of another seat (the table learns which one). |
| `free_guess` | The actor holds one free guess (`free_guess` move): a free action on a later turn whose miss costs no life. A hazard or mine still counts. |
| `extra_life` | A life comes back. |
| `free_token` | The actor holds one free token (`free_token` move): a free action that marks an own face-down wire, from the token pool. |
| `lose_life` | A life is lost. |
| `swap_adjacent` | Two random neighbouring face-down, unmarked wires of a stand change places. Everybody sees which, so the sorted order stays known (`modules.order` lists the places of a stand in sorted order). |
| `swap_stands` | Two random seats swap one stand each. The stands keep their places; `owners` changes, and each former owner still knows the wires of the stand given away. |

The state is in `View.modules` (the roll, the bomb holder, free guesses and tokens, the sorted order). The die and the draws use their own seeded generator in the game state (`WireCoop::chance`), which no view contains.

### Equipment

Equipment cards are held by the team (the config lists them; the simulator takes `--equipment a,b`). Each card has `uses` and an `effect`. Using a card is an engine action (below), and the result is public in the log, except `peek`, which only the actor sees.

| Effect | Parameters | Action | What it does |
|---|---|---|---|
| `reveal_parity` | `modulus` (default 2) | free | The table learns the number of one face-down wire of another player modulo `modulus` (2 = odd or even). A wire without a number has no residue, which the table learns as well. |
| `compare` | `or_equal` (default false) | free | The table learns whether face-down wire A sorts below B (below or equal). One of the two may be a wire of the actor. |
| `double_guess` | none | main | One guess names two own wires of different types; a hit if the pointed-at wire has either type, and the own wire of that type is cut. A miss costs one failure; both named own wires are public. |
| `absorb_failure` | none | passive | A wrong guess does not advance the failure counter (a hazard is not absorbed). Each absorbed failure spends one use. |
| `swap_wires` | none | free | Two players swap one face-down wire each, blindly; both stands are sorted again, so facts about those stands from before are stale. |
| `peek` | none | free | The actor secretly sees one face-down wire of another player. |

**Numbers and unlocks.** A card may have a `number` (unique among the cards that have one) and an `unlock` condition, for example `{"cut": {"value": 1, "count": 2}}`: the card is usable only once at least two wires of the numbered value 1 are cut (by guesses, double guesses, detectors or solo cuts). Until then it is **locked**: its actions are not in `legal_actions`, applying one is refused (`still locked`), and a passive card (`absorb_failure`) does not work. A card without `unlock` is usable from the start. The view lists the state per card in `View.equipment_status` (`unlocked`, and `progress` `{have, need}` for a card with a condition); the condition itself is in `View.equipment[i].unlock`. Cutting more wires than needed keeps the card unlocked; uses are counted apart (`uses_left`). The built-in cards are numbered 1-4: the parity probe unlocks with two cut 1s, the twin guess with two cut 2s, the safety fuse with two cut 3s, the spyglass has no condition. The bot only sees legal actions, so it never uses a locked card.

### Progress track and helper cards in the view

`View.track` is public and lets a client draw a track with the special wires between the numbers: `numbers` has one entry per value `1..=12` (more if a mission uses higher values) with `total` (wires of that value in play, 0 if none) and `cut`; `specials` has one entry per special wire type in play (no number) with `wire` (index into `View.wires`), `key`, `kind`, `pos` (the sort position, for example `3.5` between the numbers 3 and 4), `total`, `cut`, `revealed` (uncut copies that are face up with a token) and `ends_game_on_cut`, sorted by position. `View.helper_cards` lists one entry per seat with its helper `card` (index into `View.helpers`), `used` and `side`: a two-sided card shows its `front` while unused and its `back` once used.

## Ids

The rules work on numbers. The mission data names wire types with keys (`number:3`, `hazard:3.5`); `resolve_wires` (in `src/data.rs`) maps the types used in a mission to a table sorted by sort position, once at setup. The **wire id** is the index into that table, so comparing ids compares sort positions. The table is public: a `View` carries it (`wires`: key, kind, number, position, copies, `ends_game_on_cut`, `nameable`), so a client can join ids to names and art through the key. Equipment cards are in `View.equipment` (id, effect, uses) with `uses_left`; an action names a card by its index. Helper cards are in `View.helpers`; `helper_of[seat]` is the index of the seat's card and `helper_used[seat]` whether it is spent.

| Thing | Id |
|---|---|
| Seat | `0..n` (0 is the captain) |
| Stand | `0..4` (`0..5` with five players); `owners[stand]` is the seat that holds it |
| Wire type | index into `wires` of the state or view |
| Place (`SlotRef`) | `{"stand", "slot"}`: a stand and an index into its sorted row (cut wires stay in place) |
| Equipment card | index into `equipment` of the state or view |

## Data format

All data uses string keys, registries and sparse maps, like `civ-draft`. Unknown fields are rejected, so typos are caught at load time. `data/wires.json`, `data/missions.json`, `data/equipment.json` and `data/helpers.json` are built in with `include_str!`; user files are loaded with `Registry::from_json`, `MissionSet::from_json`, `EquipmentSet::from_json` and `HelperSet::from_json` (the simulator takes `--wires-file`, `--missions-file` and `--equipment-file`).

### JSON Schemas

`data/schema/` holds a JSON Schema (2020-12) for every file: [`wires.schema.json`](data/schema/wires.schema.json), [`missions.schema.json`](data/schema/missions.schema.json), [`equipment.schema.json`](data/schema/equipment.schema.json) and [`helpers.schema.json`](data/schema/helpers.schema.json). Point an editor at them (for VS Code, `json.schemas`) for completion and checking while you write data. `tests/schema.rs` checks that the schemas accept exactly what the loaders accept. The schemas cannot express cross-field rules (`players.min <= players.max`, unique ids, wires that exist in the registry); the loaders report those.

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
  "number": 9,
  "title": "Tytuł misji",
  "card": {"front": "Gracze: 3-5. ...", "back": "CEL ..."},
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
    "communication": true,
    "setup_marks": true,
    "helpers": true,
    "mark_value": "exact"
  }
}
```

| Field | Meaning |
|---|---|
| `id` | Unique mission id (the built-in ids never change). |
| `number` | Position in the campaign: 1..n, unique, and the list is sorted by it. Optional for missions written ad hoc (tests, experiments). |
| `title` | Polish title of the mission (user-facing). |
| `card` | The **mission card**, in plain Polish (user-facing): `front` is the short setup (players, wires, special wires, failure limit, what is new in this mission), `back` the full rules of the mission, so a new player understands it without other docs. Both are required inside a `card`. |
| `description` | English note for developers. |
| `players` | `min`/`max` seats, at least 2. |
| `wires` | **Sparse map** of copies in play. A kind name (`"number": 4`) sets every type of that kind; a type key (`"hazard:3.5": 1`) sets one type and overrides the kind entry. Missing means 0. At most the registry's `copies`. |
| `failure_limit` | Failures that lose. Missing: the number of players. |
| `toggles` | `solo_cut` and `public_claims`, both default `true`. |
| `setup.face_up_start` | Wires per stand that start face up with a public info token (default 0, capped by the stand size and by the token pool). |
| `rules.hidden_tokens` | Wrong guesses leave no info token (default `false`). |
| `rules.sequence` | List of groups (lists) of wire types, in the order they must be cut. An entry is a number (`3` = `number:3`) or a type key (`"neutral:6.25"`). Every entry must be a wire in play that is not a hazard and appear once. |
| `rules.turn_limit` | Main actions after which an unwon game is lost. |
| `rules.no_solo_cut` | The same as `toggles.solo_cut: false`. |
| `rules.communication` | One announcement per player (default `false`). |
| `rules.setup_marks` | Every player marks one own wire before the first turn (default `true`). |
| `rules.helpers` | Every player gets a helper card (default `true`). |
| `rules.value_die`, `bet`, `fuse`, `bomb_in_hand` | [Turn rules](#turn-rules-and-events), all default `false`. |
| `rules.events` | `{"on_value_closed": [...], "on_miss": [...]}`: [abilities](#turn-rules-and-events) to draw from (default none). |
| `rules.mark_value` | `"exact"` (default) or `"adjacent"`: a setup mark may show the wire's value or one below or above (see [Rules](#rules)). The built-in `example-adjacent` mission uses it. |

The wires are shuffled and dealt round-robin over the stands (sizes differ by at most one wire), each stand is sorted, `face_up_start` wires per stand are marked, the captain starts the setup marks, and a seeded random seat takes the first turn after them.

### Equipment: `data/equipment.json`

`{"equipment": [...]}` (a bare array works too).

```json
{
  "equipment": [
    {"id": "my-lens", "number": 1, "description": "...", "uses": 2,
     "unlock": {"cut": {"value": 1, "count": 2}}, "effect": {"type": "peek"}},
    {"id": "my-mod3", "uses": 1, "effect": {"type": "reveal_parity", "modulus": 3}},
    {"id": "my-order", "uses": 2, "effect": {"type": "compare", "or_equal": true}}
  ]
}
```

| Field | Meaning |
|---|---|
| `id` | Unique card id. |
| `number` | Number of the card (1, 2, ...), unique among the cards that have one. Optional. |
| `unlock` | Optional unlock condition. `{"cut": {"value": 1, "count": 2}}`: usable once at least `count` wires of the numbered `value` are cut. Without it the card is usable from the start. A locked card is not a legal action. |
| `uses` | Uses per game, at least 1. |
| `effect` | `{"type": ...}` plus the parameters of the [effect](#equipment): `reveal_parity`, `compare`, `double_guess`, `absorb_failure`, `swap_wires` or `peek`. |

The built-in examples are `example-parity-probe` (number 1, `reveal_parity`, unlocks with two cut 1s), `example-twin-guess` (2, `double_guess`, two cut 2s), `example-safety-fuse` (3, `absorb_failure`, two cut 3s) and `example-spyglass` (4, `peek`, no condition). `wire-sim --list` shows numbers and conditions.

### Helpers: `data/helpers.json`

`{"helpers": [...]}` (a bare array works too). Each player gets one card (a shuffled order; with more players than cards the cards repeat).

```json
{
  "helpers": [
    {"id": "helper-sapper", "name": "Saper Rezerwowy", "description": "Raz w grze ...", "effect": {"type": "double_detector"}}
  ]
}
```

| Field | Meaning |
|---|---|
| `id` | Unique helper id. |
| `name` | Polish name of the helper (user-facing). |
| `description` | Polish description of the ability (user-facing). |
| `effect` | `{"type": "double_detector"}`: the only ability for now, usable once per game (see [Rules](#rules)). |

The five built-in helpers (`helper-sapper`, `-dispatcher`, `-electrician`, `-inspector`, `-apprentice`) all have the double detector; only their names differ.

### Built-in missions

The Christmas campaign (`data/christmas-missions.json`, missions 101-111, ids `xmas-*`) is built in too: `MissionSet::christmas()`, and `MissionSet::available()` (examples plus campaign) is what the server and the lab offer. `wire-sim` still defaults to the nine examples; pass `--missions-file crates/wire-coop/data/christmas-missions.json` for the campaign. Win rates and Polish card texts: `docs/christmas-missions.md`.

The nine built-in example missions are numbered and have a Polish title and mission card (ids and numbers: `example-basic` 1 "Pierwsze cięcie", `-short` 2 "Krótka seria", `-neutral` 3 "Kable bez numeru", `-hazard` 4 "Pole minowe", `-ordered` 5 "Po kolei", `-silent` 6 "Cisza w eterze", `-blind-tokens` 7 "Ślepe żetony", `-countdown` 8 "Wyścig z czasem", `-adjacent` 9 "Niepewne znaki": the `mark_value: adjacent` rule).

**To add content:** write a missions and/or equipment file, then run `wire-sim --missions-file my-missions.json --equipment-file my-cards.json --equipment my-lens --mission my-mission` (or `--compare`). In code, `Config { registry, mission, equipment, helpers }` takes them too (`Config::new(mission).with_equipment(cards)`, with the built-in helpers).

## Library

```rust
use engine::{play, Game};
use wire_coop::{Config, DeductionAgent, EquipmentSet, RandomAgent, WireCoop};

let cards = EquipmentSet::builtin().pick(&["example-spyglass"]).unwrap();
let config = Config::builtin_mission("example-basic").unwrap().with_equipment(cards);
let mut game = WireCoop::new_game(&config, 4, 1).unwrap();
// `play` takes one `engine::Agent` per seat.
```

- `WireCoop` implements `engine::Game`: seeded `new_game`, `to_act`, `legal_actions` (during the setup marks only `Mark`; else main actions first: `SoloCut`, `Guess`, `DoubleGuess`, `DoubleDetector`; then the free actions), `apply`, per-seat `view`, `scores` and `determinize`.
- `WireCoop::new_with_deal(config, players, deal)` starts a game with a chosen deal (`deal[s]` lists the wire keys of stand `s`, one list per stand; seat 0 starts and seat `p` holds helper card `p`; nothing starts face up); used by the tests and handy for puzzles. `stand_owners(players)` and `stand_count(players)` give the layout.
- `View` holds the own stands (all wires), the others' stands (only cut and marked wires, and the wires the viewer peeked at), `owners`, the table of wire types, the failure counter and limit, the rules, the equipment with `uses_left`, the helper cards with `helper_used`, the token pool `tokens_left`, whether the setup marks are going on (`marking`), who announced, the active seat, the outcome and the public log.
- `Action` JSON (`card` is the index of the equipment card, a place is `{"stand": 1, "slot": 3}`):
  - `{"type": "mark", "own": place}` and, under `mark_value: adjacent`, `{"type": "mark_as", "own": place, "shown": wire_id}`,
  - `{"type": "guess", "target": place, "own": place}`, `{"type": "solo_cut", "wire": 5}`,
  - `{"type": "double_guess", "card": 0, "target": place, "own": place, "other": place}`,
  - `{"type": "double_detector", "a": place, "b": place, "own": place}`,
  - `{"type": "announce", "own": place}`,
  - with [turn rules and events](#turn-rules-and-events): `{"type": "bet_guess", "target": place, "own": place}`, `{"type": "pass"}`, `{"type": "free_guess", "target": place, "own": place}`, `{"type": "free_token", "own": place}`,
  - `{"type": "reveal_parity", "card": 0, "target": place}`, `{"type": "peek", "card": 0, "target": place}`,
  - `{"type": "compare", "card": 0, "a": place, "b": place}`, `{"type": "swap_wires", ...}` (same shape).
- `Event` (the public log) has one variant per action (`mark`, `guess`, `solo_cut`, `double_guess`, `double_detector`, `announce`, `parity`, `compare`, `peek`, `swap`) and `absorb` for a cancelled failure. Turn rules and events add `roll`, `pass`, `no_taker`, `bet` and `free_guess` (both before their `guess`), `free_token`, `fuse`, `ability`, `crossed` and `stand_swap`. `peek` does not show the wire. Guess events carry `no_token` (a miss left the wire face down because the pool of its value is empty).
- `determinize(view, rng)` draws a full state that reproduces the view exactly and is consistent with sorted stands, cut wires, tokens and the token pool, copy counts, public claims and the facts of equipment (an own wire named in a failed guess has the named type; a parity or order fact holds).

### Deduction

`Knowledge` (in `src/knowledge.rs`) is built from a view:

1. **Constraint propagation** gives each face-down wire the set of types it can still be: bounds from the known neighbours in its sorted row, copy counts of the types, the public claims and the facts of the log, repeated until nothing changes. A guess whose slot has a single possible type is certain. Everything is per stand: a player with two stands has two independent sorted rows. The facts are the residue of `reveal_parity`, the order of `compare` (also between two unknown wires), the types a failed guess was not when `hidden_tokens` leaves no token, the own wire that a failed guess named (it is pinned to the named type, like a revealed wire) and wires that were peeked at or announced (known). **The token pool** gives one more fact: a failed guess that left no token (`no_token`) at a wire means its value is one whose pool is empty, so the domain shrinks to those values. A `swap_wires` re-sorts two stands, so the facts about those two stands from before it are dropped.
2. **Sampling** draws fills of the unseen wires that follow the dealing odds. Face-down wires between two known wires are an unordered bag that is sorted afterwards; a random walk of swaps over the valid matchings samples them uniformly. `Knowledge::chain` starts the walk. Facts bound to single slots cannot be built into that walk, so a fill is rejected and drawn again when `Knowledge::fill_ok` says it breaks one.

`DeductionAgent` (an `engine::Agent`):

- **Setup mark.** It marks the own wire whose value has the most *unseen* copies (copies in the mission minus the ones it holds itself): those copies are held by its teammates, so the public token lets them guess right at once. Ties go to the middle of the value range, where a known wire narrows the sorted neighbours of a stand the most. Values whose pool is empty cannot be marked, which the legal actions already take care of.
- It solo-cuts when it can, announces a wire when the mission allows it (a hazard first, else the type the others most likely hold), takes certain guesses, and otherwise estimates the chance of every (target wire, own wire) pair from sampled fills and picks the best, keeping away from wires that might end the game. Among own wires of the same type it names a face-down one (cutting it reveals new information).
- **Equipment and helpers** are used by a simple value heuristic: when the best guess has a chance below the threshold (`DEFAULT_USE_THRESHOLD` = 0.5, `DeductionAgent::with_threshold`), it takes at most one free action per turn (`peek`, else `reveal_parity`, else `compare`, aimed at the wires it is most likely to hit) or the better of a `double_guess` and the helper's **double detector**, whichever raises the chance. `absorb_failure` works by itself; the bot never uses `swap_wires` (a blind swap has no value estimate).

**Turn rules and events.** The deductions use the `not X` marks and read a row with swapped wires in its public sorted order, so they stay exact. The bot takes the die when a guess is at least 50% likely (any safe chance as the last seat asked), doubles a guess that is almost sure when a life can come back, solo-cuts or passes with the bomb, and uses free tokens and (safe) free guesses at once. Without these rules it is unchanged.

Win rate on `example-basic`, 4 players, 2000 games (69% without rules): `value_die` 91%, `bet` 99.6%, `fuse` 69% (with the default limit a round of four misses already loses), `bomb_in_hand` 70%; one ability on both triggers: `peek` 90%, `free_guess` 92%, `extra_life` 100%, `free_token` 98%, `lose_life` 0%, `swap_adjacent` 68%, `swap_stands` 100% (the bot remembers a given stand perfectly); all seven 74%.

**Goals.** With a goal the bot takes a separate path over the same deductions (without a goal it is unchanged): proven cuts and solo cuts are ranked by how much they serve the goal; unproven guesses weigh that against the chance to hit and the risk of a game-ending or mined wire. In a red hunt it declares proven wires at once and unproven ones only when very likely; in a streak it extends the run, looks at which seats can go on, and (forgiving) waits by cutting values the run does not need; `vip` cuts the seat's wires first and `core` keeps them for later; in minefields it avoids likely mines and announces its own; the collector cuts unpaired values.

Win rate of the deduction bot on `example-basic`, 4 players, 2000 games (69% without a goal): `vip` 68%, `core` 64%, `collector` 99%, `minefields` 33%, `streak_forgiving` 27%, `red_hunt_forgiving` 9%, `red_hunt` 8%, `streak` 2%. The last four are hard for a team that cannot talk; do not read them as a balance verdict for human players.

`RandomAgent` (the engine's uniform random agent) is the baseline and picks any legal action, equipment, marks and helpers included.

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
| `--goal <id>` | Put a [goal](#goals) preset on the mission(s). With `--compare`, missions that cannot play it are skipped. |
| `--rules <a,b>` | Switch [turn rules](#turn-rules-and-events) on: `value_die`, `bet`, `fuse`, `bomb_in_hand`. |
| `--on-close <a,b>`, `--on-miss <a,b>` | [Abilities](#turn-rules-and-events) drawn when a value is closed and after a miss (`all` for every one). |
| `--compare` | Play **every mission at every player count** from 2 to 5 that it supports and print a table. |
| `--csv <path>` | Also write the results as CSV (one row per mission and player count; a single run writes one row). |
| `--missions-file <path>` | Missions from a file instead of the built-in ones. |
| `--wires-file <path>` | Wire registry from a file instead of the built-in one. |
| `--equipment-file <path>` | Equipment from a file instead of the built-in ones. |
| `--threads <n>` | Worker threads (default: all cores). |
| `--list` | List the missions (with number and title), helpers and equipment and exit. |
| `--json` | Print the summary as JSON (a list with `--compare`). |

A single run prints the win rate with a 95% Wilson confidence interval, the average failures used, the average turns (main actions) and the loss causes (`failure_limit`, `hazard`, `turn_limit`, `stalemate`):

```text
mission example-basic  players 4  agent deduction  games 10000  seed 1
win rate      75.67%  (95% CI 74.82% - 76.50%)  [7567 wins]
avg failures  2.54
avg turns     25.2
loss by failure_limit  2433  (100.0% of losses)
```

`--compare` prints one row per mission and player count, to balance missions and equipment against each other:

```text
mission        players  win rate             95% CI  avg failures  avg turns
example-basic        2    88.85%   87.40% -  90.16%          0.58       22.7
example-basic        3    70.50%   68.46% -  72.46%          1.80       23.3
example-basic        4    75.65%   73.72% -  77.48%          2.55       25.2
example-basic        5    74.80%   72.85% -  76.65%          3.44       26.2
...
```

The CSV has the columns `mission, players, agent, equipment` (ids joined by `;`), `games, seed, wins, win_rate, ci95_low, ci95_high, avg_failures, avg_turns` and one `loss_<cause>` column per loss cause (rates are fractions). When a row has a goal, `loss_wrong_declaration`, `loss_goal_impossible` and `goal` follow.

10000 games of the default mission take a few seconds in release mode. The same functions are available as a library (`wire_coop::sim`: `simulate`, `format_table`, `to_csv`, ...) for tests and balancing tools.

## Tests

`cargo test -p wire-coop`:

- `tests/rules.rs`: stand assignment for 2-5 players, per-stand sorting, a hit cuts exactly the chosen own wire, wrong guesses and tokens, solo cuts across stands, hazard loss, failure limit, win, skipped seats, stalemate, illegal actions, views that hide other hands, setup.
- `tests/setup_and_helpers.rs`: the setup marks (seat order, one per player, the pool limit of two per value, no marks on special wires, the mission switch), the shared token pool (marks, failed guesses and announcements draw from it, no token when it is empty, the deduction from a missing token), the bot's mark, and the helper cards (double detector with own-wire choice, lower index on a double match, a miss counted at the first wire, single use, views never leak hidden wires).
- `tests/mission_rules.rs`: `hidden_tokens`, `sequence`, `turn_limit`, `no_solo_cut`, `face_up_start` and `communication`, on stands.
- `tests/equipment.rs`: the equipment format and every effect (`reveal_parity`, `compare`, `double_guess` with the choice of two own wires, `absorb_failure`, `swap_wires`, `peek`), free actions, the JSON shape of actions and events, and property tests that the deduction stays sound (the real state is always consistent, the facts hold, determinizations reproduce the view) over random games with all effects, helpers and rules.
- `tests/marks_unlocks_progress.rs`: mark slots (a token persists after the cut and the owner sees it, `mark_value` `exact` and `adjacent` with the shown value apart from the wire, the deduction and determinization not assuming `mark == wire`), equipment numbers and unlock conditions (data and loader errors, locked cards missing from the legal actions and refused, a locked `absorb_failure` not working, the bot never using a locked card), the progress track (cut counts per value, special wires with positions and cut/revealed state) and the used/unused helper cards.
- `tests/goals.rs`: the rules of every goal, every goal running in the simulator, and the soundness of the deductions in games with goals.
- `tests/data.rs`: the built-in files and the loader errors.
- `tests/cards_data.rs`: mission numbers (1..n, unique, sorted), Polish titles and mission cards, and the helpers file, with their loader errors.
- `tests/schema.rs`: the JSON Schemas accept and reject what the loaders do.
- `tests/determinize.rs`: property tests that every determinization reproduces the view and is consistent with stands, counts, the token pool and claims, that the deduced sets always contain the real wire, that a seat with two stands keeps two separately sorted rows, and that sampling follows the dealing odds.
- `tests/simulation.rs`, `tests/bot_and_sim.rs`: the deduction bot beats the random bot by a wide margin, uses equipment below its threshold and gains from it, user JSON missions and cards are simulated, the comparison table and the CSV.
- `tests/cli.rs`: the `wire-sim` binary (`--compare`, `--csv`, `--equipment`, user files).
