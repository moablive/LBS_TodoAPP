# syntax=docker/dockerfile:1.7
FROM rust:1-slim AS build
WORKDIR /app
RUN apt-get update && apt-get install -y --no-install-recommends pkg-config ca-certificates \
    && rm -rf /var/lib/apt/lists/*
# Cache das dependências: compila um main vazio antes de copiar o código.
COPY Cargo.toml Cargo.lock* ./
RUN mkdir src && echo 'fn main() {}' > src/main.rs && cargo build --release && rm -rf src target/release/todoapp-bot*
COPY src ./src
RUN touch src/main.rs && cargo build --release --locked

FROM debian:stable-slim AS runtime
# fonts-dejavu-core: o gráfico dos relatórios (resvg) desenha o texto com a DejaVu Sans do sistema.
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates fonts-dejavu-core \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --uid 10001 --no-create-home bot
WORKDIR /app
COPY --from=build /app/target/release/todoapp-bot /usr/local/bin/todoapp-bot
USER bot
ENV RUST_LOG=info
CMD ["todoapp-bot"]
