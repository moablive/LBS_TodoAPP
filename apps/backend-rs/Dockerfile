# syntax=docker/dockerfile:1.7
# Backend do TodoAPP em Rust (Axum + SQLx). Contexto de build: apps/backend-rs.

FROM rust:1-slim-bookworm AS build
WORKDIR /src
# Camada de dependências: só recompila tudo quando Cargo.toml/Cargo.lock mudam.
COPY Cargo.toml Cargo.lock ./
RUN mkdir src migrations && echo 'fn main() {}' > src/main.rs && touch src/lib.rs \
    && cargo build --release --locked && rm -rf src
COPY migrations ./migrations
COPY src ./src
RUN touch src/main.rs src/lib.rs && cargo build --release --locked

FROM debian:bookworm-slim AS runtime
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --uid 10001 --no-create-home app
COPY --from=build /src/target/release/todoapp-backend /usr/local/bin/todoapp-backend
USER app
ENV PORT=3000 RUST_LOG=info
EXPOSE 3000
HEALTHCHECK --interval=30s --timeout=5s --start-period=20s --retries=3 CMD ["todoapp-backend", "--healthcheck"]
CMD ["todoapp-backend"]
