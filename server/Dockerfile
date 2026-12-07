# syntax=docker/dockerfile:1
# Build context: repository root.  docker build -f server/Dockerfile .

FROM rust:1.98-slim-trixie AS build
WORKDIR /src
COPY . .
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked -p candela-server \
 && cp target/release/candela-server /candela-server

FROM debian:trixie-slim
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates \
 && rm -rf /var/lib/apt/lists/* \
 && useradd --system --uid 10001 --home /var/lib/candela --create-home candela
COPY --from=build /candela-server /usr/local/bin/candela-server
USER candela
WORKDIR /var/lib/candela
ENV CANDELA_BIND=0.0.0.0:8080 RUST_LOG=info
EXPOSE 8080
LABEL org.opencontainers.image.source="https://github.com/LofisMusk/candela" \
      org.opencontainers.image.licenses="PolyForm-Noncommercial-1.0.0" \
      org.opencontainers.image.description="Candela server"
ENTRYPOINT ["/usr/local/bin/candela-server"]
