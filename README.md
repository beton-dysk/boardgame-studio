# boardgame-studio

AI-assisted board game studio: card generator, rules engine and bots

Created from **beton-dysk/nas-app-template** and wired into the homelab conventions.
- Traefik + TSDProxy labels, with names scoped by `${APP_NAME}`.
- Deploys on every merge to `main`: GitHub Actions builds the image, pushes it to `ghcr.io/beton-dysk/boardgame-studio`, then calls the QNAP webhook, which only pulls it.
- PR previews at `<app>-pr<N>.osabosa.pl`, running the image tag `:pr-<N>`.
- lab agent tooling.

## Rules engine (Rust)

| Crate | Purpose |
|---|---|
| `crates/engine` | Generic turn-based core: simultaneous actions, per-player views with hidden information, seeded RNG, determinization hook, one `Agent` interface for humans, bots and LLMs. |
| `crates/civ-draft` | Rules of a 3-7 player card-drafting civilization game, data in `crates/civ-draft/data/` (numeric ids, English keys only), and `HeuristicAgent`, a greedy bot. |
| `crates/wire-coop` | Original engine for a cooperative wire-cutting deduction game (2-5 players), data-driven missions and equipment in `crates/wire-coop/data/` (invented examples only, with JSON Schemas), `DeductionAgent` and the `wire-sim` batch simulator (`--compare`, `--csv`). See [`crates/wire-coop/README.md`](crates/wire-coop/README.md). |
| `crates/server` | `boardgame-server`: in-memory rooms (3-7 seats, bots, join by room code, reconnect by seat token), WebSocket play at `/api/ws`, REST under `/api`, static web client. Protocol: [`docs/protocol.md`](docs/protocol.md). |

Run the tests with `cargo test --workspace`. Run the server locally with `cargo run -p server` (port 8080, see `docs/protocol.md` for the settings).

## Web client

`web/` is the mobile web client (TypeScript + Vite, Polish UI): create a room with bots, share `/r/<code>`, play on a phone, see the score table. Card, wonder board and token graphics come at runtime from the card-forge embed module (the card-forge game decks `dziewiec-twarzy-grupy-buildings`, `-wonders`, `-tokens`, with a style switch); set `VITE_CARD_FORGE_URL` at build time to use another card-forge site. Without card-forge the client shows a plain text rendering.

```sh
npm --prefix web ci
npm --prefix web test       # vitest
npm --prefix web run dev    # proxies /api to cargo run -p server on :8080
```

## Interactive table mission

`/mission/tv` plays reaction clips on a TV; `/mission/controller` runs on a phone (game-master panel, optional microphone). The protocol is in `docs/mission-protocol.md`.

One-time setup on the NAS (the compose file bind-mounts it read-only; Docker would otherwise create it as root):

```sh
mkdir -p /share/Container/stacks/ops/boardgame-studio/mission-media
chown 1000:100 /share/Container/stacks/ops/boardgame-studio/mission-media
```

Drop mp4/mp3 files there; they are served at `/media/mission/*` without a rebuild. The GitHub Secret `OPENAI_API_KEY` enables the microphone (without it the controller still works manually). The controller needs the lab password (`STUDIO_PASSWORD`).

## ESP32 device API

The GitHub Secret `DEVICE_TOKEN` enables `/api/devices*` (remote control of an ESP32 with an LCD by long-polling); without it those routes are 404. Contract: `docs/devices-api.md`.

## Create a new project from this template

Use `/lab:new-project <name> "<description>"` in Claude Code, or `lab new-project` from the stacks repository. It creates the repository from this template and replaces the APP_NAME / DESCRIPTION placeholders. Then it deploys to `https://<name>.osabosa.pl`.

## Files

| File | Purpose |
|---|---|
| `Dockerfile` | Multi-stage build: the web client (Node), the game server (Rust), then a slim runtime image. `.dockerignore` is an allowlist of the build inputs. |
| `docker-compose.yml` | Service definition with the standard labels; runs `ghcr.io/beton-dysk/boardgame-studio:${IMAGE_TAG:-latest}` (`pull_policy: always`, no `build:`); never add `ports:`. |
| `lab.toml`, `CLAUDE.md` | Agent tooling configuration and project rules. |
| `.github/workflows/deploy.yml` | `main` → build and push the image to GHCR (`:latest`, `:sha-<short>`) → QNAP webhook (`/hooks/deploy-project`). Needs the `WEBHOOK_SECRET` secret; the GHCR package must be public. |
| `.github/workflows/validate.yml` | PR check: homelab policies (`.github/lab/labcheck.py`) and `[test] cmd`. |
| `.github/workflows/preview.yml` | Label a PR `preview` to deploy `<app>-pr<N>.osabosa.pl` from the image `:pr-<N>` it builds; removed when the PR closes. |
