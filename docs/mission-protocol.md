# Mission protocol

Interactive table mission for the cooperative wire-defusal game. A TV page plays reaction clips; a phone on the table streams the microphone to the OpenAI Realtime API (listen-only, text output, server VAD) and doubles as a manual game-master panel. The backend (`crates/server`) is authoritative for `MissionState`. The rules live in the pure engine `crates/server/src/mission/engine.rs` (no I/O, no async).

UI text is Polish; code and docs are English.

## Web routes

- `/mission/tv?code=XXXXX`: TV page.
- `/mission/controller?code=XXXXX`: phone page. Without a code it creates a session and shows the TV link and code.

## MissionState

```json
{
  "code": "ABCDE",
  "players": [{"name": "Ala", "voiceNotes": "...", "seat": 0, "wiresLeft": 10}],
  "pool": {"1": 4, "2": 4, "...": 4, "12": 4, "red": 1},
  "mistakes": 0,
  "mistakesLimit": 4,
  "pendingAction": null,
  "turn": 1,
  "phase": "setup",
  "log": ["last 20 strings"]
}
```

- `pool`: string keys `"1"`..`"12"` and `"red"`, values are remaining counts (never negative).
- `pendingAction`: `null` or `{kind: "inquiry"|"declare", player, actionType?: "safe_cut"|"risky_cut"|"equipment", targetPlayer?, wireValue?}`. `wireValue` is a pool key string (`"5"`, `"red"`). For `inquiry`, `player` is the asker.
- `phase`: `setup` | `playing` | `won` | `lost`.
- `seat` is 0-based, in registration order.
- `turn` starts at 1.

## Engine semantics

Every tool returns `{ok, message, events: [keys]}`. On `ok:false` the state is unchanged and `message` is a Polish text for the model.

Player names are matched case-insensitively: an exact match wins, otherwise a unique prefix. Unknown or ambiguous names give `ok:false`.

Wire values accept an integer 1-12, a numeric string, or `"red"` (also `czerwony`/`czerwone`).

| Tool | Arguments | Effect |
| --- | --- | --- |
| `register_players` | `players: [{name, voiceNotes?}]` | Seats in order, `wiresLeft` = setup `wiresPerPlayer` (default 10), phase `playing`. Event `intro`. |
| `declare_action` | `player, actionType, targetValue?` | `pendingAction` of kind `declare`. Events: `risky_cut` -> `risky_cut`, `equipment` -> `equipment_used`, `safe_cut` -> none. |
| `register_inquiry` | `asker, targetPlayer, wireValue` | `pendingAction` of kind `inquiry`. No event. |
| `resolve_turn` | `success, wireValue?, playersInvolved?` | See below. |
| `trigger_custom_event` | `eventKey` | Emits `eventKey`, nothing else. |

`resolve_turn`:

- Value defaults to the pending `wireValue`/`targetValue`; players default to pending asker + target (inquiry) or the declaring player.
- `success=true`: each involved player `wiresLeft - 1` (min 0), `pool[value] -= number involved` (min 0, skipped when no value), event `success`, plus `low_wires_warning` once per player when they first drop to <= 2 wires, plus `victory` (phase `won`) when every player has 0 wires. With no pending action and no `playersInvolved` the call fails (`ok:false`).
- `success=false`: `mistakes + 1`, event `mistake`, plus `defeat` (phase `lost`) when `mistakes >= mistakesLimit` (default 4).
- Either way `pendingAction` is cleared and `turn` increases.
- Tools other than `register_players` fail with `ok:false` before registration and after `won`/`lost`.

Events are emitted in order, e.g. `["success", "low_wires_warning", "victory"]`.

Manual actions (controller only, same effects without the model): `adjust_wires` (min 0, may warn or win), `adjust_pool` (min 0), `adjust_mistakes` (may end or revive the mission), `trigger` (emit any event key), `reset(setup)`.

`reset` setup: `{wiresPerPlayer?, mistakesLimit?, pool?}`; missing fields use the defaults. After reset the phase is `setup` with no players.

### Summary for the model

`summary(state)` is a short Polish text, sent after every change:

```
Tura 7. Gracze: Ala 5 kabli, Bartek 3 kabli. Pula: 1x2, 5x4, czerwone 1. Pomyłki 1/4. Oczekuje: Ala pyta gracza Bartek o 5.
```

Pool entries are `<value>x<count>`; zero counts are omitted.

## Event keys

`idle`, `intro`, `mistake`, `success`, `risky_cut`, `equipment_used`, `low_wires_warning`, `victory`, `defeat`, plus custom keys.

## WebSocket `/api/mission/ws?code=X&role=tv|controller`

`role=controller` requires the lab session (cookie from `POST /api/lab/login`, scoped to `Path=/api` so it also reaches `/api/mission`, or `X-Lab-Password`, like `/api/lab`); `role=tv` is open.

Server -> client:

- `{"type":"state","state":MissionState,"summary":string}` after every change and on connect.
- `{"type":"play","event":string,"seq":n}` for every emitted event, to everyone.
- `{"type":"tool_result","call_id":string,"output":{ok,message,events},"summary":string}` to the sender.
- `{"type":"error","message":string}`.

Controller -> server:

- `{"type":"tool_call","call_id","name","arguments":object}` (names: `register_players`, `declare_action`, `register_inquiry`, `resolve_turn`, `trigger_custom_event`)
- `{"type":"adjust_wires","player","delta"}`
- `{"type":"adjust_pool","value","delta"}`
- `{"type":"adjust_mistakes","delta"}`
- `{"type":"trigger","event"}`
- `{"type":"reset","setup":{wiresPerPlayer?,mistakesLimit?,pool?}}`

The TV sends nothing.

## REST

- `POST /api/mission/sessions` (lab auth) -> `{code}`.
- `GET /api/mission/sessions/{code}` -> `{state, summary}`.
- `POST /api/mission/realtime/token` (lab auth) -> `{value, expires_at, model}`, minted from `OPENAI_API_KEY` via `POST https://api.openai.com/v1/realtime/client_secrets` with session `{type:"realtime", model:"gpt-realtime", output_modalities:["text"], instructions, tools, tool_choice:"auto", audio:{input:{turn_detection:{type:"server_vad"}, transcription:{model:"gpt-4o-mini-transcribe", language:"pl"}}}}`. Returns `503 {"error":"no_openai_key"}` when `OPENAI_API_KEY` is unset (test mode keeps working without it).
- `GET /api/mission/realtime/config` -> `{instructions, tools}`: the same Polish instructions and JSON tool schemas (`instructions()` and `tool_schemas()` of the engine module), so the controller can send `session.update`.

Sessions are in memory and expire like rooms (`ROOM_IDLE_HOURS`).

## Model instructions

The Polish instructions tell the model to be listen-only: never answer in prose or voice, only call tools. After a `register_inquiry`, if nobody says "nie"/"pudło" and the table moves on, it calls `resolve_turn(success=true)` without extra arguments (a silent success). A "nie"/"pudło" gives `resolve_turn(success=false)`. Tools are Realtime API function tools (`type:"function"`, `name`, `description`, `parameters`).

## Server settings and NAS setup

| Variable | Default | Meaning |
| --- | --- | --- |
| `MISSION_MEDIA_DIR` | unset | Directory served at `/media/mission/*`. Unset or missing files give `404` (never `index.html`). |
| `OPENAI_API_KEY` | unset | Enables `POST /api/mission/realtime/token`; unset gives `503 no_openai_key`. Comes from the GitHub Secret `OPENAI_API_KEY` packed into `.env` on deploy. |
| `LAB_PASSWORD` | unset | Controller routes (`role=controller`, session creation, token) use the lab auth; unset gives `404` like the lab. |

On the NAS, once (compose bind-mounts it read-only at the same path):

```sh
mkdir -p /share/Container/stacks/ops/boardgame-studio/mission-media
chown 1000:100 /share/Container/stacks/ops/boardgame-studio/mission-media
```

At most 200 sessions are kept; idle ones are removed with the rooms. The SPA fallback serves `index.html` for `/mission/tv` and `/mission/controller`.

## Media

The server serves `/media/mission/*` from `MISSION_MEDIA_DIR` when set (host bind `/share/Container/stacks/ops/${APP_NAME}/mission-media`, read-only), so mp4/mp3 files can be dropped on the NAS without a rebuild. In dev, Vite serves `web/public/media/mission/`. An optional `/media/mission/config.json` merges over the built-in config. Media files are never committed.
