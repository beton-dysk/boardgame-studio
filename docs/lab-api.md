# Lab API

The simulation lab runs batches of bot games (`crates/lab`, adapters `civ-draft`, `wire-coop` and `crew-landing`) in the background and serves the results as JSON under `/api/lab`. It is the contract for the lab web client. The game server (`docs/protocol.md`) is unaffected.

- **Disabled by default.** Without `LAB_PASSWORD` every `/api/lab/*` path answers `404`.
- **Password gate.** Every route except `login` and `logout` needs the password or a session cookie (see [Authentication](#authentication)).
- **One job at a time.** Runs are queued and executed one after another; a run spreads its games over `LAB_THREADS` threads.
- **Persistence.** Each finished run is one file `LAB_DATA_DIR/<id>.json` with the run info, the summary and the game **records** (never traces). Runs survive a restart; runs that were queued or running at shutdown are lost. A single game's trace is re-created on demand by replaying it from its seed (see [log](#get-apilabrunsidgamesseedlog)).
- All bodies are JSON. Texts meant for people (verdicts, labels, trace texts) are Polish; ids and keys are English.
- **Big numbers:** game seeds are full `u64` values. A client must read them losslessly (e.g. as strings or `BigInt`, JavaScript's `number` is exact only up to 2^53) and use them verbatim in the log URL.

## Errors

Every error has the same shape:

```json
{"type": "error", "code": "bad_request", "message": "games must be at most 20000"}
```

| status | `code` | when |
| --- | --- | --- |
| 400 | `bad_request` | invalid scenario, query or body |
| 401 | `unauthorized` | missing or wrong password / session |
| 404 | `not_found` | lab disabled, unknown path, run or game |
| 409 | `conflict` | the run is in the wrong state (still running, already finished, ...) |
| 429 | `too_many_attempts` | too many failed logins, see below |
| 429 | `queue_full` | `POST /runs` while 10 runs already wait |
| 500 | `internal` | e.g. the run file cannot be read |

## Authentication

The password is the `LAB_PASSWORD` environment variable. Either:

- send it in every request as the header `X-Lab-Password: <password>` (scripts, tests), or
- `POST /api/lab/login` once and let the browser send the session cookie.

Passwords and session tokens are compared in constant time. The cookie holds a random token, never the password. Sessions live in memory (7 days, at most 64): a server restart logs everybody out.

Failed authentications are rate limited **globally** (the server sits behind a proxy and cannot tell clients apart): after 20 failures within 60 seconds every login and password-header request, even with the right password, gets `429 too_many_attempts` until the window clears. Requests carrying a valid session cookie keep working, so an attacker cannot lock out a logged-in user. Requests without any credentials answer `401` and do not count.

### `POST /api/lab/login`

Body `{"password": "..."}`. `200 {"ok": true}` and `Set-Cookie: lab_session=<token>; Path=/api; Max-Age=604800; HttpOnly; SameSite=Strict` (plus `Secure` when `X-Forwarded-Proto: https`). Wrong password: `401`.

### `POST /api/lab/logout`

Forgets the session and clears the cookie. `200 {"ok": true}`.

## Endpoints

### `GET /api/lab/games`

Schemas of all games plus the server limits. A UI builds the scenario form from `games` without game-specific code.

```json
{
  "games": [
    {
      "game": "wire-coop",
      "outcome": "coop",
      "players": {"min": 2, "max": 5},
      "options": [
        {"id": "mission", "label": "...", "description": "...", "type": "enum",
         "choices": [{"id": "example-basic", "label": "..."}], "default": "example-basic"}
      ],
      "profiles": [{"id": "ostrozny", "label": "...", "description": "..."}],
      "metrics": [{"id": "failures", "label": "...", "unit": "", "higher_is_better": false}]
    }
  ],
  "limits": {"max_games": 20000, "max_runs": 30, "max_queue": 10, "threads": 3},
  "build_id": "5f59bf3"
}
```

`outcome` is `competitive` or `coop`. Option `type` is `enum`, `int` (`min`, `max`, `default`), `bool` or `multi` (see `crates/lab/src/schema.rs`).

### `POST /api/lab/runs`

Queues a run. The body is a scenario:

```json
{
  "game": "wire-coop",
  "players": 3,
  "options": {},
  "profiles": ["ostrozny", "odwazny", "odwazny"],
  "seat_rotation": true,
  "games": 500,
  "seed": 42
}
```

`profiles` has one id per seat. With `seat_rotation` the profile list is rotated by the game index so every profile sits in every seat equally often. The game with index `i` is played with seed `game_seed(seed, i)`; two runs with the same `seed` and `games` play the same deals, which is what [compare](#get-apilabcomparea-b) needs.

`202` with the run info (status `queued`). `400` for an unknown game, wrong player count, unknown profile, `games` of 0 or above `limits.max_games`. `429 queue_full` when 10 runs already wait.

Run info:

```json
{
  "id": "19b2c0a1d3f04a7",
  "status": "queued",
  "created_at": 1765100000,
  "started_at": null,
  "finished_at": null,
  "build_id": "5f59bf3",
  "scenario": {"game": "wire-coop", "...": "..."},
  "total": 500,
  "done": 0,
  "error": null
}
```

`status` is `queued`, `running`, `done`, `cancelled` or `failed` (the run file could not be written). Times are Unix seconds. `done` counts games played so far (live while queued or running). `build_id` is the build that played the games.

### `GET /api/lab/runs`

`{"runs": [<run info>, ...]}`, newest first.

### `GET /api/lab/runs/{id}`

The run info plus `summary` (`null` until the run ends, or when a cancelled run played no game). Poll this for progress: `done` / `total`. `summary` is `lab::Summary` (`crates/lab/src/stats.rs`): counts, per-profile and per-seat win rates with 95% intervals, score histogram, game length, coop win rate and loss causes, `interesting` games (`closest`, `blowout`, `error`) and Polish `verdicts`. `404` for an unknown run.

### `POST /api/lab/runs/{id}/cancel`

Cancels a queued or running run. A running run stops at the next game boundary and keeps the games played so far (status `cancelled`, summary over them); the response (`200`, run info) can still say `running`: poll until the status changes. `409` when the run already finished.

### `DELETE /api/lab/runs/{id}`

Deletes a queued or finished run and its file: `204`. `409` while the run is running (cancel it first). The oldest finished runs are also deleted automatically beyond `LAB_MAX_RUNS`.

### `GET /api/lab/runs/{id}/games`

The game records of a finished (or cancelled) run, `409` while it is queued or running.

Query parameters (all optional):

| parameter | meaning |
| --- | --- |
| `sort` | `interesting` (default: games flagged in the summary first, in the summary's order, then by index), `index`, `seed`, `steps`, `margin` (gap between first and second place) |
| `order` | `asc` (default) or `desc`; ignored for `interesting` |
| `outcome` | only games with this outcome tag (coop: the loss cause) |
| `status` | `ok` (completed) or `error` (failed or hit the step limit) |
| `profile` | only games where this profile id sat at any seat |
| `winner` | only games won by this seat (0-based) |
| `offset`, `limit` | paging, `limit` default 50, at most 500 |

```json
{
  "run_id": "19b2c0a1d3f04a7",
  "total": 500,
  "offset": 0,
  "limit": 50,
  "games": [
    {
      "seed": 11400714819323198485,
      "index": 17,
      "profiles": ["ostrozny", "odwazny", "odwazny"],
      "scores": [41, 38, 30],
      "metrics": [{"failures": 1.0}, {"failures": 0.0}, {"failures": 2.0}],
      "winners": [0],
      "outcome": "...",
      "steps": 63,
      "error": null,
      "step_limit": false,
      "margin": 3,
      "interesting": {"kind": "closest", "note": "..."}
    }
  ]
}
```

`interesting` is `null` for games the summary does not flag. Records carry no trace.

### `GET /api/lab/runs/{id}/games/{seed}/log`

Replays the single game with this `seed` (as listed in `games`) **with a trace** and returns it. The replay is deterministic: the same request always returns the same body. `404` for an unknown run or seed, `409` while the run has not finished.

```json
{
  "run_id": "19b2c0a1d3f04a7",
  "seed": 11400714819323198485,
  "index": 17,
  "build_id": "5f59bf3",
  "run_build_id": "5f59bf3",
  "matches_stored": true,
  "warning": null,
  "record": {"seed": 11400714819323198485, "scores": [41, 38, 30], "...": "...",
             "trace": {"steps": [{"seats": [0], "actions": [{}], "text": "..."}]},
             "frames": {"version": 1, "...": "wire-coop only, see below"}}
}
```

`build_id` is the build now running on the server, `run_build_id` the one that played the run. When they differ, `warning` explains that the replay can differ from the stored record; it is also set when the replay differs although the builds match. `matches_stored` says whether the replayed record (without trace and frames) equals the stored one. At most two replays run at the same time.

### `POST /api/lab/crew-landing/inspect`

Reads a track generator link for the Lądowanie panel. Body: `{"link": "https://…#…", "track": "<code>"?}`. `track` is optional; with several approach tracks and no `track` the answer lists the codes and leaves `track` null. `400` for an unreadable link.

```json
{"tracks": ["A1"], "track": "A1", "airport": 7, "rounds": 7, "unsupported": [], "error": null}
```

`unsupported` lists features of the chosen track the engine ignores; `error` says why the track cannot be played (e.g. take-off scenarios).

#### Replay frames (`record.frames`, wire-coop)

What a viewer needs to draw the table step by step. It is an **omniscient spectator view**: every wire of every stand is listed and events are unredacted. Games without frames (`civ-draft`) omit the field, and run files never store it. Frames are deterministic like the rest of the replay.

```json
{
  "version": 1,
  "setup": {
    "mission": "example-basic", "players": 3, "failure_limit": 3,
    "wires": [{"key": "number:1", "kind": "number", "value": 1, "pos": 1.0,
               "copies": 4, "ends_game_on_cut": false, "nameable": true}],
    "equipment": [], "helpers": ["..."], "helper_of": [0, 1, 2],
    "owners": [0, 1, 2], "start": 0
  },
  "initial": {
    "stands": [[{"wire": 0, "state": "hidden", "mark": null}]],
    "failures": 0, "turn": 0, "active": 0, "marking": true,
    "uses_left": [], "helper_used": [false, false, false], "outcome": null
  },
  "steps": [
    {
      "actor": 0,
      "action": {"type": "mark", "own": {"stand": 0, "slot": 0}},
      "events": [{"type": "mark", "actor": 0, "own": {"stand": 0, "slot": 0}, "wire": 0}],
      "changes": [{"stand": 0, "slot": 0, "wire": 0, "state": "marked",
                   "mark": {"value": 0, "exact": true}}],
      "failures": 0, "turn": 0, "active": 1, "marking": true,
      "uses_left": [], "helper_used": [false, false, false], "outcome": null
    }
  ]
}
```

- A wire id (`wire`, `mark.value`) indexes `setup.wires`; `card` in actions and events indexes `setup.equipment`; `helper_of` indexes `setup.helpers`; `owners[stand]` is the seat holding the stand. Seats, stands and slots are 0-based.
- Wire Co-op has an `enum` option `goal` (default `none`: the mission as written; else `red_hunt`, `red_hunt_forgiving`, `streak`, `streak_forgiving`, `vip`, `core`, `minefields`, `collector`; see the crate README). With a goal, `setup.goal` describes it, steps of a streak carry `streak` (`{"value", "length"}`), actions may be `declare`, events `declare` and `mine`, and loss causes also `wrong_declaration` and `goal_impossible`. A goal the mission cannot play gives failed game records.
- Wire Co-op has `multi` options `rules` (`value_die`, `bet`, `fuse`, `bomb_in_hand`), `on_value_closed` and `on_miss` (event abilities: `peek`, `free_guess`, `extra_life`, `free_token`, `lose_life`, `swap_adjacent`, `swap_stands`), all empty by default; see the crate README. With them, actions may be `bet_guess`, `pass`, `free_guess` and `free_token`, events `roll` (`dice`, `value`), `pass`, `no_taker` (`value`), `bet`, `free_guess`, `free_token` (`actor`, `own`, `wire`), `fuse`, `ability` (`actor`, `trigger`: `value_closed` or `miss`, `ability`, `target` of a peek or `null`), `crossed` (`a`, `b`: two places that changed places) and `stand_swap` (`a`, `b`: stand numbers). Steps carry `die` (`{"dice", "value"}`) while a roll is on offer, `bomb` (the holder's seat) and `owners` once stands have changed hands (else `setup.owners`); slots in `changes` carry `not_values` (bit `X` set: the wire is not `X`) when not zero. `value_die` with `fuse` or with the goal `red_hunt` gives failed game records.
- `steps[i]` matches `record.trace.steps[i]`. `action` and `events` are the serialized `Action` and `Event` of `crates/wire-coop/src/game/types.rs`; `state` is `hidden`, `marked` or `cut`.
- For the table after step `i`, start from `initial.stands` and overwrite the places listed in `changes` of steps `0..=i`. Rows never change length. The counters in each step are the values after it.
- `outcome` is `null` until the game ends, then `{"result": "won"}` or `{"result": "lost", "cause": "..."}`.
- Size: one frame per step (bounded by the game's step limit), holding only the changed places; a game stays well below 512 KB.

### `GET /api/lab/compare?a={id}&b={id}`

Paired comparison of two finished runs of the same game (`a` = before, `b` = after), pairing games by seed (`lab::compare`): `paired_games`, `skipped`, per-profile win-rate and score deltas with 95% intervals, the team win-rate delta for coop games and Polish `verdicts`.

```json
{
  "a": {"id": "...", "...": "run info"},
  "b": {"id": "...", "...": "run info"},
  "comparison": {"paired_games": 500, "skipped": 0, "profiles": [], "team": null, "verdicts": []},
  "warnings": ["The runs use different seeds: ..."]
}
```

`400` when a parameter is missing or the runs are of different games, `404` for an unknown run, `409` for an unfinished one. `warnings` flags runs with different seeds (few or no games pair) or player counts. Runs of different builds are the usual use of compare and give no warning: see `a.build_id` and `b.build_id`.

## Configuration

Environment variables of `boardgame-server`:

| variable | default | meaning |
| --- | --- | --- |
| `LAB_PASSWORD` | unset | enables the lab; unset or empty = disabled (`404`) |
| `LAB_DATA_DIR` | `/data/lab` | where runs are persisted; created if missing, must be writable by the container user (`1000:100`) |
| `LAB_THREADS` | cores - 1 (min 1) | threads simulating the games of the running job |
| `LAB_MAX_GAMES` | `20000` | most games in one run |
| `LAB_MAX_RUNS` | `30` | most finished runs kept (oldest deleted) |
| `BUILD_ID` | compile-time `BUILD_ID`, else `dev-<version>` | identifies the code that plays the games |

Sizing: only records of the running job are held in memory (about 0.5 KB per game, so 20000 games stay below ~20 MB), and the run files are read from disk per request. A run file is the same size, so `LAB_MAX_RUNS` x `LAB_MAX_GAMES` bounds the disk use (~300 MB at the defaults).

## Deployment changes still needed

The lab task deliberately does not touch `docker-compose.yml`, the workflows or `ops/`; to turn the lab on in production a human (or the deployment task) must:

1. **Volume** for the run files, owned by `1000:100` on the NAS:

   ```yaml
   volumes:
     - /share/Container/stacks/ops/${APP_NAME}/lab:/data/lab
   ```

   and create `/share/Container/stacks/ops/boardgame-studio/lab` (`chown 1000:100`). Without it runs live in the container and are lost on every deploy.
2. **Password:** pass the GitHub Secret `STUDIO_PASSWORD` (packed into `.env` by the deploy workflow) on as the lab password:

   ```yaml
   environment:
     - PORT=8080
     - LAB_PASSWORD=${STUDIO_PASSWORD}
     - LAB_DATA_DIR=/data/lab
   ```

   Previews only receive `PREVIEW_*` secrets, so a preview has no lab unless `PREVIEW_STUDIO_PASSWORD` is set.
3. **Memory:** raise `mem_limit` from `128m` to `512m` (the simulation threads and the largest run file read for a games list or a compare); optionally set `LAB_THREADS` (the QNAP TS-464 has 4 cores, the default of 3 leaves one for the game rooms).
4. **Build id:** pass the commit to the image build so runs record the build that played them, in `deploy.yml` and `preview.yml` (`docker/build-push-action`): `build-args: BUILD_ID=${{ github.sha }}` (the `Dockerfile` already has `ARG BUILD_ID`). Without it the build id is `dev-<version>` and the log endpoint cannot warn about a changed build.
5. **Proxy:** the lab uses plain `/api/lab` paths on the existing router; no new Traefik labels are needed. Replays and compares can take a few seconds; keep the proxy timeouts at their defaults or higher.

## Crew Landing

Game id `crew-landing` (UI name "Lądowanie"), always **2 players** (seat 0 pilot, seat 1 copilot) on one cooperative table. The adapter is `crates/crew-landing/src/lab.rs`; it plays the same bots as the `landing-sim` binary (`crates/crew-landing/src/bin/landing-sim.rs`), whose text report adds the loss round histogram and the approach positions per round.

- **Profiles** (one per seat; they may differ): `zaloga` (the honest crew bot: own dice and the public board, moves tried on sampled partner hands), `wyrocznia` (the oracle: sees both hands, an upper bound of how winnable a scenario is) and `losowy` (a random legal move).
- **Option `scenario`** (`enum`, default `training`): `training`, `poz` (the Poznań-Ławica sample track) or `baseline` (planes only, no modules).
- **Option `effort`** (`enum`, default `fast`): `fast`, `normal` or `deep`, how hard the bots think. On the NAS (4 cores) 1000 games take about 31 s (`fast`) or 84 s (`normal`) with two `zaloga` seats, and 17 s or 40 s with `wyrocznia`; `deep` is several times slower than `normal`. A run is bounded by this thinking (`losowy` is instant), so use `fast` for quick looks and `normal` or `deep` for numbers to rely on; `fast` bots win less often than `normal` ones.
- **Hidden options** (not in the schema, API only, first one present wins): `custom` (a full scenario object in the card-forge track format, see `crates/crew-landing/src/scenario.rs`), `link` (a link of the community track generator `https://skyteam.fly.dev/#...`, optionally with `track`, the code of the approach track when the link holds several; the altitude track is the one with the same code, else the only altitude track of the link, else the default seven spaces with a reroll token on the first and the fifth round; the generator stores altitude spaces ground-first, so they are reversed on import to the round-first order of a scenario) and `scenario`. A bad scenario or link gives failed game records with the error text.
- **Metrics** (per seat, all "lower is better"): `round` (the round the game ended in, from 1), `position` (space of the plane at the end, 0 = closest to the airport), `coffee`, `rerolls`, and the dice this seat put on `radio`, `gear`, `flaps`, `brakes`, `concentration`, `axis` and `engines`.
- **Outcome** (`outcome` of a game record): `won` or the loss cause (`spin`, `collision`, `overshoot`, `turn`, `ground`, `missing_mandatory`, `landing_axis`, `landing_planes`, `landing_gear`, `landing_flaps`, `landing_speed`, see `LossCause` in `crates/crew-landing/src/game.rs`). `scores` is 1 for both seats on a win, else 0.
- **Trace** (`record.trace.steps[i]`): `seats`, `actions` (the serialized `Action` of `crates/crew-landing/src/game.rs`: `place`, `spend_reroll`, `reroll`) and a Polish `text`. There are no replay `frames`.
- Modules and take-off tracks are accepted by the scenario format but not played yet; a take-off scenario gives failed records.
