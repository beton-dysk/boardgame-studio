# Multi-stage build: compile the Rust game server, then ship only the binary
# and the static web client in a small runtime image. No BuildKit-only
# features, so it also builds with the classic builder on the NAS.

FROM rust:1-slim-bookworm AS build
WORKDIR /src

# Build the dependencies first, with stub crates, so this layer stays cached
# while only the workspace sources change.
COPY Cargo.toml Cargo.lock ./
COPY crates/engine/Cargo.toml crates/engine/
COPY crates/civ-draft/Cargo.toml crates/civ-draft/
COPY crates/server/Cargo.toml crates/server/
RUN mkdir -p crates/engine/src crates/civ-draft/src crates/server/src \
 && touch crates/engine/src/lib.rs crates/civ-draft/src/lib.rs crates/server/src/lib.rs \
 && echo 'fn main() {}' > crates/server/src/main.rs \
 && cargo build --release --locked -p server \
 && rm -rf crates

COPY crates crates
# Newer mtimes than the stub build, so cargo rebuilds the workspace crates.
RUN find crates -name '*.rs' -exec touch {} + \
 && cargo build --release --locked -p server \
 && cp target/release/boardgame-server /boardgame-server

FROM debian:bookworm-slim
WORKDIR /app
COPY --from=build /boardgame-server /app/boardgame-server
# Placeholder page until the web client is built into web/dist.
COPY index.html /app/web/dist/index.html
ENV PORT=8080 \
    STATIC_DIR=/app/web/dist \
    ROOM_IDLE_HOURS=6
USER 1000:100
EXPOSE 8080
CMD ["/app/boardgame-server"]
