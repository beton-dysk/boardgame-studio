# boardgame-studio

AI-assisted board game studio: card generator, rules engine and bots

Created from **beton-dysk/nas-app-template** and wired into the homelab conventions.
- Traefik + TSDProxy labels, with names scoped by `${APP_NAME}`.
- Deploys to the QNAP webhook on every merge to `main`.
- PR previews at `<app>-pr<N>.osabosa.pl`.
- lab agent tooling.

## Rules engine (Rust)

| Crate | Purpose |
|---|---|
| `crates/engine` | Generic turn-based core: simultaneous actions, per-player views with hidden information, seeded RNG, determinization hook, one `Agent` interface for humans, bots and LLMs. |
| `crates/civ-draft` | Rules of a 3-7 player card-drafting civilization game, data in `crates/civ-draft/data/` (numeric ids, English keys only), and `HeuristicAgent`, a greedy bot. |
| `crates/server` | `boardgame-server`: in-memory rooms (3-7 seats, bots, join by room code, reconnect by seat token), WebSocket play at `/api/ws`, REST under `/api`, static web client. Protocol: [`docs/protocol.md`](docs/protocol.md). |

Run the tests with `cargo test --workspace`. Run the server locally with `cargo run -p server` (port 8080, see `docs/protocol.md` for the settings).

## Create a new project from this template

Use `/lab:new-project <name> "<description>"` in Claude Code, or `lab new-project` from the stacks repository. It creates the repository from this template and replaces the APP_NAME / DESCRIPTION placeholders. Then it deploys to `https://<name>.osabosa.pl`.

## Files

| File | Purpose |
|---|---|
| `Dockerfile`, `index.html` | Multi-stage build of the game server; `index.html` is the placeholder page until the web client exists. `.dockerignore` is an allowlist of the build inputs. |
| `docker-compose.yml` | Service definition with the standard labels; never add `ports:`. |
| `lab.toml`, `CLAUDE.md` | Agent tooling configuration and project rules. |
| `.github/workflows/deploy.yml` | `main` → QNAP webhook (`/hooks/deploy-project`). Needs the `WEBHOOK_SECRET` secret. |
| `.github/workflows/validate.yml` | PR check: homelab policies (`.github/lab/labcheck.py`) and `[test] cmd`. |
| `.github/workflows/preview.yml` | Label a PR `preview` to deploy `<app>-pr<N>.osabosa.pl`; removed when the PR closes. |
