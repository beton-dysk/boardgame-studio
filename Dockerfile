# Multi-stage build: compile the Rust game server and the web client, then
# ship only the binary and the static files in a small runtime image. No
# BuildKit-only features, so it also builds with the classic builder on the NAS.

FROM node:22-bookworm-slim AS web
WORKDIR /src/web
COPY web/package.json web/package-lock.json ./
RUN npm ci --no-audit --no-fund
# The client bundles the rules data (card and wonder keys) at build time.
COPY crates/civ-draft/data /src/crates/civ-draft/data
COPY web ./
# card-forge site root for the graphics (default: the production site).
ARG VITE_CARD_FORGE_URL=
ENV VITE_CARD_FORGE_URL=${VITE_CARD_FORGE_URL}
RUN npm run build

FROM rust:1-slim-bookworm AS build
WORKDIR /src

# Build the dependencies first, with stub crates, so this layer stays cached
# while only the workspace sources change.
COPY Cargo.toml Cargo.lock ./
COPY crates/engine/Cargo.toml crates/engine/
COPY crates/civ-draft/Cargo.toml crates/civ-draft/
COPY crates/wire-coop/Cargo.toml crates/wire-coop/
COPY crates/crew-landing/Cargo.toml crates/crew-landing/
COPY crates/lab/Cargo.toml crates/lab/
COPY crates/server/Cargo.toml crates/server/
RUN mkdir -p crates/engine/src crates/civ-draft/src crates/wire-coop/src crates/crew-landing/src crates/lab/src crates/server/src \
 && touch crates/engine/src/lib.rs crates/civ-draft/src/lib.rs crates/wire-coop/src/lib.rs crates/crew-landing/src/lib.rs crates/lab/src/lib.rs crates/server/src/lib.rs \
 && echo 'fn main() {}' > crates/server/src/main.rs \
 && cargo build --release --locked -p server \
 && rm -rf crates

# Identifies the build in lab runs (the CI passes the commit); declared here so
# changing it does not invalidate the dependency layer above.
ARG BUILD_ID=
COPY crates crates
# Newer mtimes than the stub build, so cargo rebuilds the workspace crates.
RUN find crates -name '*.rs' -exec touch {} + \
 && cargo build --release --locked -p server \
 && cp target/release/boardgame-server /boardgame-server

FROM debian:bookworm-slim
WORKDIR /app
COPY --from=build /boardgame-server /app/boardgame-server
COPY --from=web /src/web/dist /app/web/dist
ENV PORT=8080 \
    STATIC_DIR=/app/web/dist \
    ROOM_IDLE_HOURS=6
USER 1000:100
EXPOSE 8080
CMD ["/app/boardgame-server"]
