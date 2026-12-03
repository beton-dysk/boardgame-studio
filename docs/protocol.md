# Game server protocol

The game server (`crates/server`) keeps rooms in memory and is authoritative: clients send moves, the server checks them against the rules, and every seat receives **only its own view** of the game. It sends cards, wonders and resources as numeric ids, never names. The client joins ids to names, icons and art through the theme layer (see `crates/civ-draft/README.md` for the id tables).

- REST endpoints under `/api` (JSON).
- One WebSocket at `/api/ws` per client. Every frame is one JSON text message with a `type` field.
- Any other path serves the web client (`STATIC_DIR`, default `web/dist`). Unknown paths fall back to `index.html`, so client routes such as the room link `/r/<code>` work.

## REST

### `GET /api/health`

`200 {"status": "ok"}`

### `POST /api/rooms`

Creates a room in the lobby.

```json
{"ruleset": "civ-draft", "seats": 4, "bots": [2, 3], "sides": "random"}
```

| Field | Default | Meaning |
|---|---|---|
| `ruleset` | `"civ-draft"` | The only ruleset for now. |
| `seats` | required | Number of seats, 3-7. |
| `bots` | `[]` | Seat indices played by the heuristic bot. At least one seat must stay human. |
| `sides` | `"random"` | Wonder board sides: `"A"`, `"B"` or `"random"` (per seat). |

Unknown fields are rejected. The response is `201` with the [room info](#room-info). Errors: `400` (`bad_request`), `503` (`too_many_rooms`).

### `GET /api/rooms/{code}`

Returns `200` with the [room info](#room-info), or `404` (`room_not_found`). Codes are 5 characters from `ABCDEFGHJKMNPQRSTUVWXYZ23456789` and are case-insensitive.

### Room info

```json
{
  "room": "J9MVB",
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
5. In every step each acting seat sends `act`. When every acting human and bot has chosen, the step resolves. Bots choose at once. Each connected seat then gets a fresh `state`.
6. When the game ends, every seat gets a final `state` and `game_over`.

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

`move` is one of the [`legal`](#moves) moves of the last `state`. The `coins` field may be left out. A seat may send `act` again to change its choice until the step resolves.

### Server → client

#### `joined`

```json
{"type": "joined", "room": "J9MVB", "seat": 0, "token": "3f9c0a7e1b2d4c5f8a9e0b1c2d3e4f50"}
```

The token is the only secret of a seat. Store it and never show it to other players.

#### `room`

The [room info](#room-info) with `"type": "room"`. Sent to every connected seat when someone joins, connects, disconnects or the game starts.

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

#### `error`

```json
{"type": "error", "code": "illegal_move", "message": "illegal move"}
```

| Code | When |
|---|---|
| `bad_request` | Invalid JSON, unknown message type or invalid room settings. |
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
