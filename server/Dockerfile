# syntax=docker/dockerfile:1
# Build context: repository root.  docker build -f server/Dockerfile .
#
# The image holds the server and the web app it serves at / (CANDELA_WEB_DIR):
#
#   wasm-bindgen  version of the wasm-bindgen crate in Cargo.lock (its own stage,
#                 so the CLI below is only rebuilt when that version changes)
#   wasm          chart engine: candela-wasm → wasm-bindgen --target web
#   web           apps/web: pnpm build (base "/", same-origin API), then .br/.gz
#                 twins of the text files for the server to send as they are
#   build         candela-server
#   runtime       debian slim + binary + web build
#
# `wasm` and `web` run on the build machine's own platform ($BUILDPLATFORM):
# their output does not depend on the architecture, so a multi-arch build
# (linux/amd64 + linux/arm64) makes them once and natively instead of under
# emulation. Only the server is compiled per target platform.
#
# Rust builds keep cargo's downloads and `target` in cache mounts, so a new
# commit compiles the workspace crates only (`--no-cache` starts them empty):
#
#   - Every cargo stage and architecture has mounts of its own (`id`), so they
#     compile at the same time. cargo's lock for the registry is outside the
#     mounted directory: two cargo runs on one registry mount break each other
#     while unpacking crates. `sharing=locked` makes a second image build wait.
#   - `cargo clean --workspace` runs right before `cargo build`: it removes the
#     workspace crates from `target` and keeps the dependencies. cargo trusts
#     file times, and a layer from the build cache keeps old ones: after a build
#     of a newer commit, an older or reverted source would look unchanged and the
#     newer code would be linked again. (Not by `touch`ing the sources: that
#     copies every file into a new layer, which takes minutes on a hard disk.)

FROM --platform=$BUILDPLATFORM debian:trixie-slim AS wasm-bindgen
COPY Cargo.lock /tmp/Cargo.lock
RUN sed -n '/^name = "wasm-bindgen"$/{n;s/^version = "\(.*\)"$/\1/p;}' /tmp/Cargo.lock > /wasm-bindgen.version \
 && test -s /wasm-bindgen.version

FROM --platform=$BUILDPLATFORM rust:1.98-slim-trixie AS wasm
WORKDIR /src
COPY rust-toolchain.toml ./
RUN (rustup show active-toolchain || rustup toolchain install) \
 && rustup target add wasm32-unknown-unknown
# The CLI must match the wasm-bindgen crate (apps/web/scripts/build-wasm.ts checks the same).
COPY --from=wasm-bindgen /wasm-bindgen.version /tmp/wasm-bindgen.version
RUN --mount=type=cache,id=candela-cargo-wasm,sharing=locked,target=/usr/local/cargo/registry \
    cargo install wasm-bindgen-cli --version "$(cat /tmp/wasm-bindgen.version)" --locked --root /usr/local
# What `pnpm wasm` does (apps/web/scripts/build-wasm.ts), without needing Node here.
# The workspace needs every member's manifest; the server's sources are not
# compiled here, so stand-ins keep server changes from rebuilding the engine.
COPY Cargo.toml Cargo.lock ./
COPY crates crates
COPY server/Cargo.toml server/Cargo.toml
RUN mkdir -p server/src && touch server/src/lib.rs server/src/main.rs
RUN --mount=type=cache,id=candela-cargo-wasm,sharing=locked,target=/usr/local/cargo/registry \
    --mount=type=cache,id=candela-target-wasm,sharing=locked,target=/src/target \
    cargo clean --workspace --release --locked --target wasm32-unknown-unknown \
 && cargo build --release --locked -p candela-wasm --target wasm32-unknown-unknown \
 && wasm-bindgen --target web --out-dir /wasm-pkg --out-name candela_wasm \
      target/wasm32-unknown-unknown/release/candela_wasm.wasm

FROM --platform=$BUILDPLATFORM node:22-slim AS web
# pnpm in the version of "packageManager" in apps/web/package.json.
ENV COREPACK_ENABLE_DOWNLOAD_PROMPT=0
RUN corepack enable
WORKDIR /src/apps/web
COPY apps/web/package.json apps/web/pnpm-lock.yaml ./
RUN --mount=type=cache,id=candela-pnpm,target=/pnpm-store \
    pnpm install --frozen-lockfile --store-dir /pnpm-store
COPY docs/design-tokens.json /src/docs/design-tokens.json
COPY apps/web ./
COPY --from=wasm /wasm-pkg src/wasm-pkg
# Served by candela-server at "/", talking to the API on the same origin.
ENV VITE_DEFAULT_SERVER_URL=
# The commit the app shows (see CANDELA_COMMIT below). Declared only here, so a
# new hash keeps every layer above.
ARG CANDELA_COMMIT=
RUN VITE_COMMIT="$CANDELA_COMMIT" pnpm build --base / \
 && test -f dist/index.html \
 && ls dist/assets/*.wasm >/dev/null
# Brotli (q11) and gzip (-9) twins of every compressible file worth it: the
# server picks them by Accept-Encoding, so nothing is compressed per request.
RUN node <<'EOF'
const fs = require("node:fs");
const path = require("node:path");
const zlib = require("node:zlib");
const exts = new Set([".html", ".js", ".mjs", ".css", ".wasm", ".svg", ".json", ".webmanifest", ".txt", ".map"]);
const walk = (d) => fs.readdirSync(d, { withFileTypes: true })
  .flatMap((e) => e.isDirectory() ? walk(path.join(d, e.name)) : [path.join(d, e.name)]);
for (const file of walk("dist")) {
  if (!exts.has(path.extname(file))) continue;
  const raw = fs.readFileSync(file);
  if (raw.length < 1024) continue;
  const br = zlib.brotliCompressSync(raw, { params: {
    [zlib.constants.BROTLI_PARAM_QUALITY]: 11,
    [zlib.constants.BROTLI_PARAM_SIZE_HINT]: raw.length,
  } });
  const gz = zlib.gzipSync(raw, { level: 9 });
  if (br.length < raw.length * 0.9) fs.writeFileSync(file + ".br", br);
  if (gz.length < raw.length * 0.9) fs.writeFileSync(file + ".gz", gz);
}
EOF

FROM rust:1.98-slim-trixie AS build
WORKDIR /src
# In a layer of its own: only downloaded again when the pinned version changes.
COPY rust-toolchain.toml ./
RUN rustup show active-toolchain || rustup toolchain install
COPY Cargo.toml Cargo.lock ./
COPY crates crates
COPY server server
ARG TARGETARCH
RUN --mount=type=cache,id=candela-cargo-server-$TARGETARCH,sharing=locked,target=/usr/local/cargo/registry \
    --mount=type=cache,id=candela-target-server-$TARGETARCH,sharing=locked,target=/src/target \
    cargo clean --workspace --release --locked \
 && cargo build --release --locked -p candela-server \
 && cp target/release/candela-server /candela-server

FROM debian:trixie-slim
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates \
 && rm -rf /var/lib/apt/lists/* \
 && useradd --system --uid 10001 --home /var/lib/candela --create-home candela
COPY --from=build /candela-server /usr/local/bin/candela-server
COPY --from=web /src/apps/web/dist /usr/share/candela/web
COPY LICENSE /usr/share/doc/candela/LICENSE
USER candela
WORKDIR /var/lib/candela
# CANDELA_WEB_DIR: unset it (e.g. `CANDELA_WEB_DIR=` in .env) to serve the API only.
ENV CANDELA_BIND=0.0.0.0:8080 CANDELA_WEB_DIR=/usr/share/candela/web RUST_LOG=info
EXPOSE 8080
# The commit this image was built from, shown by the web app and by /healthz:
#   docker build --build-arg CANDELA_COMMIT="$(git rev-parse HEAD)" …
# Optional. A runtime variable, so a new hash alone never recompiles the server.
ARG CANDELA_COMMIT=
ENV CANDELA_COMMIT=$CANDELA_COMMIT
LABEL org.opencontainers.image.source="https://github.com/LofisMusk/candela" \
      org.opencontainers.image.licenses="AGPL-3.0-only" \
      org.opencontainers.image.description="Candela server and web app"
ENTRYPOINT ["/usr/local/bin/candela-server"]
