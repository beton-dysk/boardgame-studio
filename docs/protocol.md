# Game server protocol

The game server (`crates/server`) keeps rooms in memory and is authoritative: clients send moves, the server checks them against the rules, and every seat receives **only its own view** of the game. A room plays one game, chosen when it is created (see [`GET /api/games`](#get-apigames)). The server sends ids and keys, never display names: `civ-draft` uses numeric card, wonder and resource ids (the client joins them to names, icons and art through the theme layer, see `crates/civ-draft/README.md` for the id tables), `wire-coop` uses wire keys and equipment ids.

The lobby, seats, tokens, `join`, `start`, `joined`, `room` and `error` are the same for every game. `state`, the `act` moves and `game_over` depend on the game: see [`civ-draft`](#civ-draft) and [`wire-coop`](#wire-coop). Clients written for `civ-draft` keep working unchanged: it is the default game and its messages did not change. The only additions to the shared messages are the new `game` and `config` fields of the room info.

- REST endpoints under `/api` (JSON).
- One WebSocket at `/api/ws` per client. Every frame is one JSON text message with a `type` field.
- Any other path serves the web client (`STATIC_DIR`, default `web/dist`). Unknown paths fall back to `index.html`, so client routes such as the room link `/r/<code>` work.

## REST

### `GET /api/health`

`200 {"status": "ok"}`

### `GET /api/games`

Lists the games a room can be created for, with their display names (Polish, for the UI), seat ranges and options.

```json
{
  "games": [
    {
      "id": "civ-draft",
      "name": "9 Twarzy Grupy",
      "players": {"min": 3, "max": 7},
      "options": {"sides": ["A", "B", "random"]}
    },
    {
      "id": "wire-coop",
      "name": "Kable",
      "players": {"min": 2, "max": 5},
      "options": {
        "default_mission": "example-basic",
        "missions": [
          {"id": "example-basic", "number": 1, "title": "Pierwsze cięcie",
           "card": {"front": "...", "back": "..."},
           "description": "Example mission written for tests and docs: numbered wires only.",
           "players": {"min": 2, "max": 5}},
          {"id": "example-hazard", "number": 4, "title": "Pole minowe",
           "card": {"front": "...", "back": "..."},
           "description": "Example mission: two hazard wires hide in the stands; revealing one loses at once.",
           "players": {"min": 3, "max": 5}}
        ],
        "helpers": [
          {"id": "helper-sapper", "name": "...", "description": "...", "effect": {"type": "double_detector"}}
        ],
        "equipment": [
          {"id": "example-spyglass", "number": 4,
           "description": "Example card: the active player secretly looks at one face-down wire of another player. Usable from the start.",
           "uses": 2, "unlock": null, "effect": {"type": "peek"}},
          {"id": "example-parity-probe", "number": 1,
           "description": "Example card: the table learns whether one face-down wire of another player is odd or even. Locked until two wires of value 1 are cut.",
           "uses": 2, "unlock": {"cut": {"value": 1, "count": 2}},
           "effect": {"type": "reveal_parity", "modulus": 2}}
        ]
      }
    }
  ]
}
```

(The lists are shortened here: `missions` has every built-in mission, `equipment` every built-in card.) An equipment card has a `number` and an optional `unlock` condition (`null` when it is usable from the start): `{"cut": {"value": 1, "count": 2}}` means the card can be used once at least two wires of the number 1 are cut. For `wire-coop`, `players` is the widest range over all missions; the `players` range of the chosen mission is the one that counts for a room. `description` texts come from the data files and are not translated. A mission's `title` and `card` (`front` and `back`, the mission card) and a helper's `name` and `description` are Polish user-facing texts.

When `WIRE_MISSION_BUNDLE_FILE` is available, `missions` also includes its playable `missions` element rows from the sets in the bundle. An expansion variant can replace a base row; if several included expansions replace the same row, the last included expansion wins. Drafts are ignored. Each new room keeps the mission data as it was at room creation. A missing or invalid bundle leaves the built-in catalog available.

Published missions may include `card_forge_deck` (the deck id in the public Card Forge library). The card id is the mission id. The table uses this deck to show both printed faces; the existing mission texts remain available if the library is unreachable.

Published helper and equipment rows with a matching engine id also supply `card_forge_deck`. This binds the printed face (and the used side for helpers) to the existing in-game card. Legal actions, lock conditions and remaining uses still come from the engine.

`options.card_forge_decks` maps published component element ids such as `wires`, `markers`, `hazard-wires` and `neutral-wires` to their decks. The table renders Card Forge fronts for visible numbered/special cables and value markers, with the existing native SVGs as fallback. Special wire counts in a mission bundle use the `hazard_copies` (0–1 per sort position) and `neutral_copies` (0–2 per sort position) fields. The standard Wire Co-op registry supplies their sort positions and game effects.

### `GET /api/cards`

The `civ-draft` building cards the server currently plays with:

```json
{"cards": [{"id": 0, "key": "...", "age": 1, "min_players": [3], "category": "raw",
            "cost": {"coin": 1}, "chain_to": [], "effects": [{"type": "points", "points": 3}]}]}
```

`cards` has the format of `crates/civ-draft/data/cards.json`: resources and science symbols by name, `id` equal to the list index. The card ids of `state` and of the moves refer to this list.

The list is the built-in `cards.json` unless the server has a card-forge bundle (`CARD_BUNDLE_FILE`, format `card-forge-game/1`, element `buildings`; names, art and texts are ignored). The server reads a changed bundle at startup and then only when a game starts (a room, a lab run or a lab replay) while no other `civ-draft` game is in progress, so the cards never change during a game. An unfinished game blocks the reload until it ends or its room expires (`ROOM_IDLE_HOURS`). A missing or invalid bundle (including one whose cards cannot be dealt to 3-7 players) keeps the current cards, and the server logs why. The list may therefore differ between games: fetch it again when a game starts.

### `POST /api/rooms`

Creates a room in the lobby.

```json
{"game": "civ-draft", "seats": 4, "bots": [2, 3], "sides": "random"}
```

```json
{"game": "wire-coop", "seats": 4, "bots": [2, 3],
 "config": {"mission": "example-hazard", "equipment": ["example-spyglass"], "seed": 7}}
```

| Field | Default | Meaning |
|---|---|---|
| `game` | `"civ-draft"` | Game id: `"civ-draft"` or `"wire-coop"`. `ruleset` is the older name of this field and is still accepted (when both are sent they must agree). |
| `seats` | required | Number of seats: 3-7 for `civ-draft`; the `players` range of the mission for `wire-coop`. |
| `bots` | `[]` | Seat indices played by bots (the heuristic bot for `civ-draft`, the deduction bot for `wire-coop`). At least one seat must stay human. |
| `sides` | `"random"` | `civ-draft` only: wonder board sides `"A"`, `"B"` or `"random"` (per seat). Refused for other games. |
| `config` | none | `wire-coop` only (refused for `civ-draft`): `mission` (a mission id from `GET /api/games`, default `default_mission`), `equipment` (card ids, each at most once, default none) and `seed` (an unsigned integer that fixes the deal, default random). The seed is never sent to clients. Whoever knows it can work out every stand, so use it for tests and puzzles only. |

Unknown fields are rejected, also inside `config`. The response is `201` with the [room info](#room-info). Errors: `400` (`bad_request`: unknown game, mission or card, seats out of range, bad bots, settings of another game), `503` (`too_many_rooms`).

### `GET /api/rooms/{code}`

Returns `200` with the [room info](#room-info), or `404` (`room_not_found`). Codes are 5 characters from `ABCDEFGHJKMNPQRSTUVWXYZ23456789` and are case-insensitive.

### Room info

```json
{
  "room": "J9MVB",
  "game": "civ-draft",
  "ruleset": "civ-draft",
  "sides": "random",
  "status": "lobby",
  "host": 0,
  "seats": [
    {"seat": 0, "kind": "human", "taken": true, "connected": true, "name": "Ola"},
    {"seat": 1, "kind": "human", "taken": false, "connected": false, "name": null},
    {"seat": 2, "kind": "bot", "taken": true, "connected": false, "name": null}
  ]
}
```

- `game`: the game id. `ruleset` repeats it for older clients.
- `sides`: `civ-draft` rooms only, absent for other games.
- `config`: public game settings, `wire-coop` rooms only: `{"mission": "example-hazard", "equipment": ["example-spyglass"]}`. It never holds the seed.
- `status`: `"lobby"`, `"playing"` or `"over"`.
- `host`: the seat allowed to start the game: the first human who joined. It is `null` until someone joins.
- `taken`: a human claimed the seat (always `true` for bots).
- `connected`: a client is connected to the seat right now.

### REST errors

Errors use the same body as the WebSocket [`error`](#error) message: `{"type": "error", "code": "bad_request", "message": "..."}`.

## WebSocket `/api/ws`

### Session flow

1. Create a room (`POST /api/rooms`) and share the link `/r/<code>`.
2. Each player opens `/api/ws` and sends `join` with the room code. The server answers `joined` with the seat and a **seat token**. The client keeps the token, e.g. in `localStorage` under the room code.
3. After a reload or a dropped connection, the client sends `join` again with the token and gets the same seat back. The server then sends the current `state` right away. If the seat is opened in a second window, the older connection gets `error` `replaced` and can no longer act.
4. The host sends `start`. Human seats nobody claimed are played by bots.
5. Each acting seat sends `act`. What a step is depends on the game. In `civ-draft` all seats choose at the same time and the step resolves once every acting human and bot has chosen (bots choose at once). In `wire-coop` the seats take turns, one action per `act`, and bots move one at a time after a short pause. Each connected seat then gets a fresh `state`.
6. When the game ends, every seat gets a final `state` and `game_over`.

The interactive table mission has its own WebSocket and REST routes under `/api/mission`: see `docs/mission-protocol.md`.

The server pings the socket every 25 s. Rooms are removed after `ROOM_IDLE_HOURS` (default 6) without any activity. Messages larger than 16 KiB are refused.

### Client → server

#### `join`

```json
{"type": "join", "room": "J9MVB", "token": null, "name": "Ola"}
```

- `token` (optional): the seat token from an earlier `joined`, to reconnect.
- `name` (optional): a display name, trimmed to 24 characters.

Without a valid token, `join` claims the first free human seat. This works only in the lobby. A connection joins one room only.

#### `start`

```json
{"type": "start"}
```

Only the host may start, or any seated human while the host is disconnected.

#### `act`

```json
{"type": "act", "move": {"kind": "build", "card": 12, "pay": "trade", "left": 0, "right": 2}}
```

`move` is one of the `legal` moves of the last `state`. Its shape depends on the game: [`civ-draft` moves](#moves), [`wire-coop` moves](#moves-1). Extra fields such as `coins` may be left out. A `move` of the wrong shape is `bad_request`, a well-formed move the rules refuse is `illegal_move`. In `civ-draft` a seat may send `act` again to change its choice until the step resolves; in `wire-coop` every accepted `act` is final.

### Server → client (shared)

#### `joined`

```json
{"type": "joined", "room": "J9MVB", "seat": 0, "token": "3f9c0a7e1b2d4c5f8a9e0b1c2d3e4f50"}
```

The token is the only secret of a seat. Store it and never show it to other players.

#### `room`

The [room info](#room-info) with `"type": "room"`. Sent to every connected seat when someone joins, connects, disconnects or the game starts.

### `civ-draft`

#### `state`

The receiving seat's own state. Sent after every change: a step resolved, a seat chose, the game started, or the seat (re)joined a running game.

```json
{
  "type": "state",
  "step": 3,
  "view": {
    "player": 0,
    "num_players": 3,
    "age": 1,
    "turn": 4,
    "phase": "Draft",
    "to_act": [0, 1, 2],
    "hand": [12, 4, 30, 7],
    "players": [
      {"wonder": 5, "side": 0, "stages_built": 1, "coins": 2, "built": [0, 9],
       "hand_size": 4, "military_victories": 0, "defeats": 0, "free_build_used_age": 0}
    ],
    "discard_count": 1,
    "discard": null,
    "pending_discard_builds": [],
    "seventh_players": [],
    "seventh_done": false
  },
  "legal": [
    {"kind": "build", "card": 12, "pay": "trade", "left": 0, "right": 2, "coins": 2},
    {"kind": "build", "card": 30, "pay": "chain", "left": 0, "right": 0, "coins": 0},
    {"kind": "wonder", "card": 12, "left": 0, "right": 0, "coins": 0},
    {"kind": "discard", "card": 12, "coins": 0}
  ],
  "waiting": [1],
  "chosen": null
}
```

(`players` is shortened to one entry. It has one entry per seat.)

| Field | Meaning |
|---|---|
| `step` | Number of resolved steps so far. A higher value means the table changed. A state with the same `step` only updates `waiting` or `chosen`. |
| `view` | The engine view of the receiving seat (`civ_draft::View`), see below. |
| `legal` | The seat's legal [moves](#moves). Empty when the seat does not act in this step. |
| `waiting` | Acting seats that have not chosen yet. |
| `chosen` | The seat's current choice (a move without `coins`), or `null`. |

`view` fields:

| Field | Meaning |
|---|---|
| `player` | The receiving seat. |
| `age`, `turn` | Age 1-3 and turn 1-6 within the age. |
| `phase` | `"Draft"` (everyone picks), `"SeventhCard"` (players with that wonder power play their last card), `"DiscardBuild"` (the first seat of `pending_discard_builds` builds from the discard pile) or `"Over"`. |
| `to_act` | Seats that choose in this step. |
| `hand` | Card ids in the receiving seat's own hand. **No other hand is ever sent.** |
| `players[]` | Public state of every seat: `wonder` id, `side` (0 = A, 1 = B), `stages_built`, `coins`, `built` card ids, `hand_size`, `military_victories` (sum of 1/3/5 tokens), `defeats` (-1 tokens), `free_build_used_age` (0 = unused). |
| `discard_count` | Size of the discard pile. |
| `discard` | Card ids of the discard pile, only for the seat building from it (`DiscardBuild`), otherwise `null`. |
| `pending_discard_builds`, `seventh_players`, `seventh_done` | Progress of the wonder powers in this age. |

Seat neighbours: the left neighbour of seat `p` is `p + 1`, the right one is `p - 1` (mod the number of seats). Hands pass left in ages 1 and 3 and right in age 2.

#### Moves

Each legal move is a flat object with a `kind` and a `card` id, plus `coins`: the total coins it costs (the card's or wonder stage's coin cost plus the coins paid to the neighbours).

| `kind` | Fields | Meaning |
|---|---|---|
| `build` | `card`, `pay`, `left`, `right` | Build the card from the hand. `pay`: `"trade"` (coin cost, plus `left`/`right` coins to the neighbours for bought resources), `"chain"` (free through an owned chain card), `"free"` (the once-per-age free build of a wonder). `left`/`right` are 0 unless `pay` is `"trade"`. |
| `wonder` | `card`, `left`, `right` | Build the next wonder stage, using `card` from the hand; `left`/`right` coins go to the neighbours. |
| `discard` | `card` | Discard the card for 3 coins. |
| `build_discard` | `card` | Build this card from the discard pile for free (wonder power, phase `DiscardBuild`). |

The server lists only the cheapest payment combinations: no listed option pays at least as much to both neighbours as another one. Each option is one move, so a card with two ways to trade appears twice.

#### Examples

**The setup marks.** The first `state` of a game with `setup_marks` (3 players, seat 0 receiving; the stands are shortened). The captain marks first (`active` 0, `marked` all `false`); `legal` holds one `mark` per own face-down numbered wire whose value still has a token. Special wires (hazard, neutral) are never offered.

```json
{
  "type": "state", "step": 0,
  "view": {
    "player": 0, "mission": "example-basic", "turn": 0, "active": 0, "outcome": null,
    "failures": 0, "failure_limit": 3,
    "marking": true, "marked": [false, false, false],
    "tokens_left": {"number:1": 2, "number:2": 2, "number:3": 2},
    "owners": [0, 1, 2, 0],
    "stands": [
      [{"state": "hidden", "wire": "number:2", "mark": null}, {"state": "hidden", "wire": "number:7", "mark": null}],
      [{"state": "hidden", "wire": null, "mark": null}, {"state": "hidden", "wire": null, "mark": null}],
      [{"state": "hidden", "wire": null, "mark": null}, {"state": "hidden", "wire": null, "mark": null}],
      [{"state": "hidden", "wire": "number:3", "mark": null}, {"state": "hidden", "wire": "number:9", "mark": null}]
    ],
    "log": [], "log_len": 0
  },
  "legal": [
    {"kind": "mark", "own": {"stand": 0, "slot": 0}},
    {"kind": "mark", "own": {"stand": 0, "slot": 1}},
    {"kind": "mark", "own": {"stand": 3, "slot": 0}},
    {"kind": "mark", "own": {"stand": 3, "slot": 1}}
  ],
  "waiting": [0],
  "chosen": null
}
```

The seat sends its choice and the next seat gets the turn to mark. Every seat then receives a `state` where `view.marking` and the pool changed and the `log` has a `mark` event (`wire` is the public value, `own` the place):

```json
{"type": "act", "move": {"kind": "mark", "own": {"stand": 0, "slot": 1}}}
```

```json
{"n": 0, "type": "mark", "actor": 0, "own": {"stand": 0, "slot": 1}, "wire": "number:7"}
```

Marking a value whose pool is empty (two tokens already placed) is `illegal_move`, and so is a `mark` from a seat that is not the active one (`not_your_turn`). When the last seat has marked, `marking` becomes `false` and `active` is the first seat of the game.

**A guess with an own wire.** A `guess` names the actor's own wire, never a bare value. Legal moves with two stands on the table of seat 0 (each pointed-at wire is combined with each own uncut wire):

```json
{"kind": "guess", "target": {"stand": 1, "slot": 0}, "own": {"stand": 0, "slot": 1}}
```

A hit cuts exactly those two wires, a miss advances the failure counter (log events, `wire` is the type of the named own wire). On a hit the own wire is cut and so public. **On a miss `own` is `null` for every seat except the actor**: the named type stays public, where the actor holds it does not. Seat 0 sees (as the actor) and every other seat sees:

```json
{"n": 9, "type": "guess", "actor": 0, "target": {"stand": 1, "slot": 0}, "own": {"stand": 0, "slot": 1}, "wire": "number:7", "hit": true, "no_token": false}
{"n": 10, "type": "guess", "actor": 1, "target": {"stand": 3, "slot": 2}, "own": {"stand": 1, "slot": 0}, "wire": "number:4", "hit": false, "no_token": false}
{"n": 10, "type": "guess", "actor": 1, "target": {"stand": 3, "slot": 2}, "own": null, "wire": "number:4", "hit": false, "no_token": false}
```

(The last two lines are the same miss as seen by its actor, seat 1, and by anybody else.)

**Twin guess (equipment).** Two own wires of different types; on a hit the own wire whose type matched is cut. Other seats see only that cut wire in `own` (`[null, {...}]`, same order as `wires`); on a miss `own` is `[null, null]`. The actor sees both.

```json
{"kind": "double_guess", "equipment": "example-twin-guess", "target": {"stand": 2, "slot": 0}, "own": {"stand": 0, "slot": 1}, "other": {"stand": 3, "slot": 0}}
{"n": 11, "type": "double_guess", "actor": 0, "target": {"stand": 2, "slot": 0}, "own": [{"stand": 0, "slot": 1}, {"stand": 3, "slot": 0}], "wires": ["number:7", "number:3"], "hit": true, "cut": "number:3", "no_token": false}
```

**Helper: double detector.** Two different uncut wires on one stand of another seat plus one own wire. Hit: the target wire that has the value is cut (the lower slot if both match) together with the own wire. Miss: a failed guess at `a`.

```json
{"kind": "double_detector", "a": {"stand": 1, "slot": 0}, "b": {"stand": 1, "slot": 1}, "own": {"stand": 0, "slot": 1}}
{"n": 12, "type": "double_detector", "actor": 0, "a": {"stand": 1, "slot": 0}, "b": {"stand": 1, "slot": 1}, "own": {"stand": 0, "slot": 1}, "wire": "number:7", "hit": true, "cut": {"stand": 1, "slot": 1}, "no_token": false}
```

After it, the seat's entry in `view.helpers` shows `"uses_left": 0, "used": true`, and `double_detector` is no longer in its `legal` list.

**Failed guess when the pool is empty.** `no_token` is `true`: the pointed-at wire stays `hidden` and everybody knows its value has no token left (`tokens_left` of its value is `0`).

```json
{"n": 13, "type": "guess", "actor": 2, "target": {"stand": 0, "slot": 3}, "own": null, "wire": "number:7", "hit": false, "no_token": true}
```

#### `game_over`

```json
{
  "type": "game_over",
  "scores": [
    {"military": 6, "treasury": 2, "wonder": 10, "civilian": 12, "commercial": 3, "guilds": 5, "science": 10, "total": 48}
  ],
  "winners": [0]
}
```

`scores` holds one breakdown per seat, indexed by seat (shortened here). `winners` lists the seats with the highest total. Ties are not broken.

### `wire-coop`

Polish UI name: **Kable**. A cooperative deduction game for 2-5 players (the mission sets the range). The wires sit on **stands**: face-down rows sorted by sort position, so a wire's place in its stand says something about its value. There are always four stands (five with five players), dealt round the table from the captain (seat 0): with 4 players each seat holds one, with 3 players the captain holds stands 0 and 3, with 2 players seat 0 holds stands 0 and 2 and seat 1 stands 1 and 3. A seat may use any wire on any of its stands, but may never point at its own stands.

**Setup marks.** Before the first turn each seat in order, starting with the captain, marks one of its own numbered wires with a public info token (`mark` moves, `view.marking` is `true`). There are two tokens per value for the whole game (`view.tokens_left`): setup marks, tokens of failed guesses and announcements all draw from that pool. When the pool of a value is empty no token is placed (a failed guess leaves the wire face down, and the table learns it from `no_token` in the log). A mission may switch the marks off.

**Mark slots.** Every wire position of a stand has a mark slot in front of it (`stands[s][i].mark`). A token stays in its slot for the rest of the game: also after the wire is cut, and the owner sees the marks on their own wires too (a `mark` is public). The mark's value is stored apart from the wire: `mark.wire` is the key the token shows, `stands[s][i].wire` is the wire itself. They are equal unless the mission rule `rules.mark_value` is `"adjacent"`: then a **setup mark** may show the wire's value or the value one below or above (only values in play that still have a token in `tokens_left`; the token comes from the pool of the shown value). Under `adjacent` every setup mark has `exact: false` (even a truthful one): the others only learn that the wire is the shown value or its neighbour, so such a wire stays `null` for them. Tokens of failed guesses, announcements and `face_up_start` wires always show the true type (`exact: true`). A mark travels with its wire when `swap_wires` sorts a stand again.

**Equipment unlocks.** A shared equipment card may be **locked** (`unlocked: false`) until its `unlock` condition holds. A locked card has no moves in `legal`, `act` refuses it with `illegal_move`, and a passive card (`absorb_failure`) does not work. `progress` (`{"have", "need"}`) shows how far the condition is; it is `null` for a card without one.

On a turn the active seat takes any number of **free actions** (use equipment, announce a wire) and then one **main action** that ends the turn:

- **guess**: point at an uncut wire on a stand of another seat and name one of **your own** uncut wires (stand and slot); its type is the guess. If the pointed-at wire has that type, exactly those two wires are cut. If not, the shared failure counter advances and the pointed-at wire gets a public info token (unless the mission uses hidden tokens or the pool of its value is empty). Revealing a game-ending wire (hazard) loses at once,
- **solo cut**: cut every remaining copy of a wire type that you hold all by yourself (on all your stands),
- **double guess** (equipment): a guess that names two own wires of different types; on a hit the own wire whose type matched is cut,
- **double detector** (the seat's helper card, once per game): point at two uncut wires on one stand of another seat and name one own wire; a hit if either pointed-at wire has that type (that wire is cut, the lower slot if both match, and the own wire too). A miss counts as a failed guess at the first pointed-at wire.

The team wins when every wire that must be cut is cut. It loses when the failure counter reaches the limit, a hazard wire is revealed, the mission's turn limit runs out, or nobody can act any more. All seats win or lose together.

Turns are strictly sequential: only the active seat may `act`; everybody else gets `not_your_turn`. The first active seat after the setup marks is random. The server never sends another seat's face-down wire (see [What a seat may know](#what-a-seat-may-know)).

**Keys and places.** A wire type is named by its key: `number:5` for a numbered wire, `hazard:6.5` or `neutral:6.25` for a special wire (kind, colon, sort position). Equipment cards are named by their id. The table of wire types in play is in `view.wires`, sorted by sort position. **Stands are sorted the same way**, so slot `i` of a stand is its `i`-th smallest wire (cut wires stay in place). A place is `{"stand": 1, "slot": 3}`, and `view.owners[stand]` is the seat that holds the stand. A slot index is a position at the time of the message: `swap_wires` sorts two stands again.

**Bots.** Bot seats play the deduction bot. Each bot action (a free action or the main action) is sent on its own, after a pause of `BOT_DELAY_MS` (default 2500 ms), as a new `state` with new `log` entries, so a bot turn with free actions arrives as several states. While a bot is active, `waiting` holds its seat and nobody can act. Unclaimed human seats become bots at `start`.

#### `state`

Sent after every applied action (human or bot), at the start, and when a seat (re)joins a running game.

```json
{
  "type": "state",
  "step": 7,
  "view": {
    "player": 0,
    "mission": "example-basic",
    "turn": 3,
    "active": 1,
    "failures": 1,
    "failure_limit": 3,
    "outcome": null,
    "toggles": {"solo_cut": true, "public_claims": true},
    "rules": {"hidden_tokens": false, "sequence": [], "turn_limit": null, "communication": false,
              "setup_marks": true, "helpers": true, "mark_value": "exact"},
    "wires": [
      {"key": "number:1", "kind": "number", "value": 1, "copies": 4, "nameable": true, "ends_game_on_cut": false}
    ],
    "equipment": [
      {"id": "example-spyglass", "number": 4,
       "description": "Example card: the active player secretly looks at one face-down wire of another player. Usable from the start.",
       "uses": 2, "uses_left": 1, "effect": {"type": "peek"},
       "unlock": null, "unlocked": true, "progress": null},
      {"id": "example-parity-probe", "number": 1,
       "description": "Example card: the table learns whether one face-down wire of another player is odd or even. Locked until two wires of value 1 are cut.",
       "uses": 2, "uses_left": 2, "effect": {"type": "reveal_parity", "modulus": 2},
       "unlock": {"cut": {"value": 1, "count": 2}}, "unlocked": false, "progress": {"have": 1, "need": 2}}
    ],
    "helpers": [
      {"seat": 0, "id": "helper-sapper", "name": "...", "description": "...", "effect": {"type": "double_detector"},
       "uses": 1, "uses_left": 1, "used": false, "side": "front"},
      {"seat": 1, "id": "helper-dispatcher", "name": "...", "description": "...", "effect": {"type": "double_detector"},
       "uses": 1, "uses_left": 0, "used": true, "side": "back"}
    ],
    "announced": [false, false, false],
    "marking": false,
    "marked": [true, true, true],
    "tokens_left": {"number:1": 2, "number:2": 1, "number:3": 0},
    "track": {
      "numbers": [
        {"value": 1, "total": 4, "cut": 1},
        {"value": 2, "total": 4, "cut": 0},
        {"value": 3, "total": 4, "cut": 0}
      ],
      "specials": [
        {"wire": "hazard:3.5", "kind": "hazard", "pos": 3.5, "total": 1, "cut": 0, "revealed": 0, "ends_game_on_cut": true},
        {"wire": "neutral:6.25", "kind": "neutral", "pos": 6.25, "total": 2, "cut": 1, "revealed": 1, "ends_game_on_cut": false}
      ]
    },
    "owners": [0, 1, 2, 0],
    "stands": [
      [{"state": "hidden", "wire": "number:2", "mark": null},
       {"state": "cut", "wire": "number:5", "mark": {"wire": "number:5", "exact": true}},
       {"state": "marked", "wire": "number:9", "mark": {"wire": "number:9", "exact": true}}],
      [{"state": "hidden", "wire": null, "mark": null},
       {"state": "marked", "wire": "number:6", "mark": {"wire": "number:6", "exact": true}},
       {"state": "cut", "wire": "number:11", "mark": null}],
      [{"state": "hidden", "wire": null, "mark": null}, {"state": "hidden", "wire": null, "mark": null},
       {"state": "cut", "wire": "number:8", "mark": null}],
      [{"state": "hidden", "wire": "number:4", "mark": null}]
    ],
    "log": [
      {"n": 5, "type": "guess", "actor": 0, "target": {"stand": 1, "slot": 1}, "own": {"stand": 0, "slot": 0},
       "wire": "number:5", "hit": false, "no_token": false},
      {"n": 6, "type": "peek", "actor": 2, "equipment": "example-spyglass", "target": {"stand": 0, "slot": 2}}
    ],
    "log_len": 7
  },
  "legal": [],
  "waiting": [1],
  "chosen": null
}
```

(Shortened: a real `wires`, `stands` and `legal` are complete. Here seat 1 is active, so the receiving seat 0 has no legal moves.) The envelope matches `civ-draft`: `step`, `view`, `legal`, `waiting`, `chosen`. When the receiving seat is the active one, `legal` lists its [moves](#moves-1):

```json
"legal": [
  {"kind": "guess", "target": {"stand": 1, "slot": 0}, "own": {"stand": 0, "slot": 0}},
  {"kind": "guess", "target": {"stand": 1, "slot": 0}, "own": {"stand": 3, "slot": 0}},
  {"kind": "solo_cut", "wire": "number:2"},
  {"kind": "peek", "equipment": "example-spyglass", "target": {"stand": 1, "slot": 0}}
]
```

| Field | Meaning |
|---|---|
| `step` | Number of applied actions so far (free actions included). A higher value means the table changed. |
| `legal` | The receiving seat's legal [moves](#moves-1); empty unless the seat is the active one. |
| `waiting` | `[active seat]` while the game runs (a bot or a human), `[]` when it is over. |
| `chosen` | Always `null`: there are no simultaneous choices. |

`view` fields:

| Field | Meaning |
|---|---|
| `player` | The receiving seat. |
| `mission` | Mission id. |
| `turn` | Main actions taken so far. |
| `active` | The seat to act, `null` when the game is over. |
| `failures`, `failure_limit` | The shared failure counter and the loss threshold. |
| `outcome` | `null` while the game runs, then `{"result": "won"}` or `{"result": "lost", "cause": <cause>}` with cause `failure_limit`, `hazard`, `turn_limit` or `stalemate`. |
| `toggles` | `solo_cut` (solo cuts allowed) and `public_claims` (the wire named in a wrong guess is public, so it appears in the log). |
| `rules` | `hidden_tokens` (a wrong guess leaves no info token), `sequence` (ordered groups of wire keys: a type can only be named once every wire of the earlier groups is cut), `turn_limit` (main actions after which an unwon game is lost, or `null`), `communication` (every seat may announce one wire once), `setup_marks` (every seat marks one own wire before the first turn), `helpers` (every seat holds a helper card) and `mark_value` (`"exact"`, the default: a mark shows its wire; `"adjacent"`: a setup mark may show the wire's value or one below or above, see [Mark slots](#wire-coop)). |
| `wires` | The wire types in play, sorted by sort position: `key`, `kind`, `value` (the number, or `null` for special wires), `copies` in play, `nameable` (can be named in a guess), `ends_game_on_cut` (a hazard). Public. |
| `equipment` | The team's cards: `id`, `number` (or `null`), `description`, `uses`, `uses_left`, the `effect` (`peek`, `reveal_parity` with `modulus`, `compare` with `or_equal`, `double_guess`, `absorb_failure`, `swap_wires`) and the lock state: `unlock` (the condition, `{"cut": {"value": 1, "count": 2}}`, or `null`), `unlocked` (the card may be used now; `true` when there is no condition) and `progress` (`{"have": 1, "need": 2}`, `null` without a condition; `have` counts the cut wires of that number and may exceed `need`). A locked card is not in `legal`. Public. |
| `helpers` | One entry per seat, in seat order (empty when the mission has no helpers): `seat`, `id`, Polish `name` and `description`, `effect` (`{"type": "double_detector"}`), `uses` (always 1 for now), `uses_left`, `used` (`uses_left` is 0 once used) and `side`: the card is two-sided, `"front"` while unused and `"back"` once used. Public. |
| `track` | The public progress track, for drawing a track with the special wires between the numbers. `numbers`: one entry per value `1`-`12` (more if a mission uses higher numbers): `value`, `total` (wires of that value in play, `0` if none) and `cut`. `specials`: the special wire types in play (no number), sorted by sort position: `wire` (key), `kind`, `pos` (sort position, e.g. `3.5` lies between the numbers 3 and 4), `total` (copies in play), `cut`, `revealed` (uncut copies that are face up with a token) and `ends_game_on_cut`. Public. |
| `announced` | Per seat: has announced a wire already. |
| `marking` | `true` while the setup marks go on: `active` is the seat to mark and its legal moves are `mark` moves (only for wires whose value still has a token in `tokens_left`). |
| `marked` | Per seat: has made its setup mark already. All `false` at the start of the marking, all `true` once it is over (and when the mission has no setup marks, always `false`). One mark per seat, even for a seat with two stands. |
| `tokens_left` | Info tokens left in the pool per numbered wire key (two per value at the start, for the whole game). A key with `0` takes no more tokens. |
| `owners` | The seat that holds each stand. |
| `stands` | One list per stand, in stand order, each wire `{"state", "wire", "mark"}`; see below. |
| `log` | The newest public events, at most 40, oldest first; see below. |
| `log_len` | Events in the whole log. Every entry has its position `n`, so a client can skip entries it already has. |

#### What a seat may know

Each wire in `stands` has a `state`:

- `hidden`: face down. `wire` is its key **only on the receiving seat's own stands**, or for another seat's wire that the receiving seat has peeked at (the `peek` equipment). Otherwise `wire` is `null`.
- `marked`: face down with a public info token (after a setup mark, a wrong guess, a `face_up_start` setup or an announcement). The wire is known to everybody, `wire` is its key, **except** for a setup mark under `mark_value: adjacent` (`mark.exact` is `false`): there `wire` is `null` for everybody but the owner, because the token may be one off.
- `cut`: cut and revealed, `wire` is its key.

`mark` is the token in the mark slot in front of the wire, `null` when there is none. It is public (also the owner sees it) and stays after the wire is cut: `{"wire": "number:5", "exact": true}`. `mark.wire` is the key the token shows, stored apart from `wire`: with `exact: true` it equals the wire, with `exact: false` the wire is `mark.wire` or its neighbour (a value one below or above). Example under `mark_value: adjacent`, seen by the owner (first) and by another seat (second) of a wire `number:2` that was marked as a 3:

```json
{"state": "marked", "wire": "number:2", "mark": {"wire": "number:3", "exact": false}}
{"state": "marked", "wire": null,       "mark": {"wire": "number:3", "exact": false}}
```

Everything else is public: the failure counter, the equipment, its uses and lock state, the progress track, the helper cards and whether they are used, the token pool, whose turn it is, and the `log`. A guess shows the type the actor named; the place of the named own wire is public only when the wire is cut (a hit), so a missed guess never tells the other seats where the actor holds it (`own` is `null` for them; only the actor's own `state` has it). A look with `peek` is public (the `peek` event names actor, target and slot) but never carries the value; only the looking seat sees the wire in its own `stands`. At the end of the game nothing more is revealed.

#### Log events

Every entry has `n` (its position in the log) and `type`. Wires are keys, equipment is an id, `actor` is a seat, places are `{"stand", "slot"}`.

| `type` | Fields | Meaning |
|---|---|---|
| `mark` | `actor`, `own`, `wire` | A setup mark: the own wire at `own` got a token showing `wire` (the shown value; under `mark_value: adjacent` it may differ from the wire's own type by one). |
| `guess` | `actor`, `target`, `own`, `wire`, `hit`, `no_token` | A guess at `target` naming the own wire `own` (`null` on a miss for every seat but the actor). `wire` is the named type: always set on a hit, set on a miss only when `public_claims` is on, else `null`. `no_token`: a miss that left the wire face down because the token pool of its value is empty. |
| `solo_cut` | `actor`, `wire`, `count` | A solo cut of `count` wires. |
| `double_guess` | `actor`, `target`, `own`, `wires`, `hit`, `cut`, `no_token` | `own`: the two named own wires; for other seats only the cut one is set, the rest are `null` (on a miss both). `wires`: the two named keys (on a hit, or when `public_claims` is on), else `null`. `cut`: the type that was cut on a hit (the own wire of that type is cut). |
| `double_detector` | `actor`, `a`, `b`, `own`, `wire`, `hit`, `cut`, `no_token` | The helper ability. `own` is `null` on a miss for every seat but the actor. `wire`: the named type (always on a hit, on a miss only when `public_claims` is on). `cut`: the place of the target wire that was cut on a hit. A miss is counted at `a`. |
| `announce` | `actor`, `own`, `wire` | The actor announced one of their own wires (it gets a token when the pool allows). |
| `parity` | `actor`, `equipment`, `target`, `modulus`, `residue` | `reveal_parity`: the number modulo `modulus` (`null` for a wire without a number). |
| `compare` | `actor`, `equipment`, `a`, `b`, `or_equal`, `holds` | `compare`: does wire `a` sort below (or, with `or_equal`, equal to) wire `b`? `a` and `b` are places. |
| `peek` | `actor`, `equipment`, `target` | A secret look. No value. |
| `swap` | `actor`, `equipment`, `a`, `b` | `swap_wires`: two wires swapped blindly. Slots are as they were before the stands were sorted again. |
| `absorb` | `equipment` | `absorb_failure` cancelled a failure. |

Mission goals (crate README) are used by the simulation lab only: rooms play missions without them, so the move `{"kind": "declare", "target": …}`, the events `declare` (`actor`, `target`, `hit`, `no_token`) and `mine` (`actor`, `target`, `wire`) and the causes `wrong_declaration` and `goal_impossible` do not occur here. The same holds for the turn rules and events (crate README): the moves `bet_guess`, `pass`, `free_guess` and `free_token` and the events `roll`, `pass`, `no_taker`, `bet`, `free_guess`, `free_token`, `fuse`, `ability`, `crossed` and `stand_swap` do not occur here.

#### Moves

A move is a flat object with a `kind`. `legal` holds every move the seat may make now, and `act` accepts exactly those (equipment moves also need uses left).

| `kind` | Fields | Type | Meaning |
|---|---|---|---|
| `mark` | `own`, optional `shows` | setup | Put a public info token on your own face-down numbered wire at `own`, while `view.marking` is `true` (one per seat, in seat order, only for values whose pool is not empty). Without `shows` the token shows the wire's own value. Under `mark_value: adjacent`, `shows` (a wire key) puts a token with the value one below or above the wire's (only values in play whose pool is not empty); `legal` then lists the plain mark and one entry per allowed `shows`. `shows` equal to the wire's own key is the plain mark. |
| `guess` | `target`, `own` | main | Point at the uncut wire `target` on a stand of another seat and name your own uncut wire `own` (a type you may name now); a hit cuts exactly those two wires. |
| `solo_cut` | `wire` | main | Cut all remaining copies of `wire`; you hold all of them. |
| `double_guess` | `equipment`, `target`, `own`, `other` | main | Like `guess`, naming two own wires of different types; a hit if the wire has either type, and the own wire of that type is cut. |
| `double_detector` | `a`, `b`, `own` | main | Helper, once per game: point at two different uncut wires `a` and `b` on one stand of another seat and name your own wire `own`. |
| `announce` | `own` | free | Place a public info token on your own face-down wire (mission rule `communication`, once per game). |
| `reveal_parity` | `equipment`, `target` | free | Everybody learns the number modulo `modulus` of a face-down wire of another seat. |
| `compare` | `equipment`, `a`, `b` | free | Everybody learns whether face-down wire `a` sorts below `b`. `a` and `b` are places; at least one is on another seat's stand. |
| `swap_wires` | `equipment`, `a`, `b` | free | Two face-down wires of two different seats swap places. |
| `peek` | `equipment`, `target` | free | You secretly see a face-down wire of another seat. |

All places (`target`, `own`, `a`, `b`, `other`) are `{"stand": 1, "slot": 3}`.

`equipment` is a card id. A **free** action keeps the seat active (the next `state` has the same `active` and a higher `step`); a **main** action passes the turn to the next seat that can act.

```json
{"type": "act", "move": {"kind": "mark", "own": {"stand": 0, "slot": 1}}}
{"type": "act", "move": {"kind": "mark", "own": {"stand": 0, "slot": 1}, "shows": "number:8"}}
{"type": "act", "move": {"kind": "peek", "equipment": "example-spyglass", "target": {"stand": 1, "slot": 2}}}
{"type": "act", "move": {"kind": "guess", "target": {"stand": 1, "slot": 2}, "own": {"stand": 0, "slot": 3}}}
{"type": "act", "move": {"kind": "solo_cut", "wire": "number:3"}}
{"type": "act", "move": {"kind": "double_guess", "equipment": "example-twin-guess", "target": {"stand": 2, "slot": 0}, "own": {"stand": 0, "slot": 1}, "other": {"stand": 0, "slot": 4}}}
{"type": "act", "move": {"kind": "double_detector", "a": {"stand": 2, "slot": 0}, "b": {"stand": 2, "slot": 1}, "own": {"stand": 0, "slot": 1}}}
```

Errors: `not_your_turn` when another seat is active (also while a bot is), `illegal_move` for a well-formed move the rules refuse (a target on an own stand, a wire that is not yours, no uses left, a locked equipment card, a `shows` that is not one off or not allowed by the mission, a guess during the setup marks), `bad_request` for an unknown `kind`, wire key or equipment id.

#### `game_over`

```json
{
  "type": "game_over",
  "outcome": {"result": "lost", "cause": "failure_limit"},
  "won": false,
  "scores": [0, 0, 0],
  "winners": []
}
```

`scores` has 1 per seat when the team won and 0 when it lost. `winners` lists every seat on a win and is empty on a loss. It follows the final `state` (and is sent again after a reconnect).

### Errors (all games)

#### `error`

```json
{"type": "error", "code": "illegal_move", "message": "illegal move"}
```

| Code | When |
|---|---|
| `bad_request` | Invalid JSON, unknown message type, a `move` of the wrong shape (unknown `kind`, wire key or equipment id) or invalid room settings. |
| `not_found` | Unknown `/api` path. |
| `room_not_found` | No room with this code (it may have expired). |
| `room_full` | No free human seat. |
| `game_started` | Joining a running game without a seat token, or `start` twice. |
| `not_joined` | `start`/`act` before `join`. |
| `already_joined` | A second `join` on the same connection. |
| `not_host` | `start` from a seat that is not the host while the host is connected. |
| `not_running` | `act` before the start or after the end. |
| `not_your_turn` | `act` from a seat that does not act in this step. |
| `illegal_move` | The move is not one of the seat's legal moves. |
| `replaced` | The seat was opened by another connection. This connection can no longer act. |
| `too_many_rooms` | The server holds `MAX_ROOMS` rooms (REST only). |

## Server settings

| Variable | Default | Meaning |
|---|---|---|
| `PORT` | `8080` | HTTP port inside the container. |
| `STATIC_DIR` | `web/dist` (`/app/web/dist` in the image) | Built web client, served when it has an `index.html`. |
| `ROOM_IDLE_HOURS` | `6` | Idle rooms are removed after this time. |
| `MAX_ROOMS` | `500` | Most rooms at the same time. |
| `BOT_DELAY_MS` | `2500` | Pause before each bot move in `wire-coop` rooms, so humans can follow (`civ-draft` bots answer at once). `0` plays bots at once. |
| `CARD_BUNDLE_FILE` | unset (compose: `/card-bundle/dziewiec-twarzy-grupy/bundle.json`) | card-forge bundle with the `civ-draft` building cards, see [`GET /api/cards`](#get-apicards). Unset keeps the built-in cards. Compose mounts the host directory `CARD_BUNDLE_DIR` (default: card-forge's `public/games` directory) read-only at `/card-bundle`. The parent directory is mounted, not the game subdirectory, because card-forge recreates the game directory on publish. |
| `WIRE_MISSION_BUNDLE_FILE` | unset (compose: `/card-bundle/bomba/bundle.json`) | `card-forge-game/1` bundle on the same mount. The `missions` element uses `number`, optional `title`, `story`, `components`, `setup`, optional `two_players`, `rules`, and numeric `min_players`, `max_players`, `wire_copies`, `failure_limit`; optional `hazard_copies` (0–1) and `neutral_copies` (0–2) add every registered special-wire sort position. Text is shown to players; the numeric settings control play. `helpers`, `equipment`, `wires`, `markers`, `hazard-wires` and `neutral-wires` elements may add matching published artwork. |
