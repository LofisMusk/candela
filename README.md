# Candela

**Self-hosted, native, multi-platform charting and paper-trading platform with a Pine Script® v6 interpreter.**

Candela is a hobby project for a small group of friends: a charting workstation that feels like the big web charting platforms, with no feature paywalls. You run it yourself and use it from native apps on every major platform.

> **Status: early development.** The repository is scaffolded and the architecture is defined; most features below are planned, not yet implemented. The first milestone is the web app for desktop and phones (installable PWA); native apps follow. See [docs/roadmap.md](docs/roadmap.md).

## How to start?

Just go on https://candelatrade.online and make an account, that's it, you're using our infrastructure. If you'd like to host it yourself see Self-hosting below.
## Self-hosting

Quick start with Docker:

```bash
git clone https://github.com/LofisMusk/candela.git
cd candela/deploy
cp .env.example .env
docker compose up -d
```

Make sure to configure the .env properly, here's the minimal config 
```bash
# --- Required ---
CANDELA_PUBLIC_URL=https://candela.example.com   # public HTTPS address of the server
POSTGRES_PASSWORD= # a strong password here
CANDELA_SECRET_KEY= # openssl rand -base64 32 (or whatever lenght you need)
CANDELA_JWT_SECRET= # openssl rand -base64 32 (or whatever lenght you need)
```

The server image is published to `ghcr.io/lofismusk/candela-server`. For bare-metal installs see [docs/self-hosting.md](docs/self-hosting.md).

## Downloads

Builds for every platform are attached to [GitHub Releases](https://github.com/LofisMusk/candela/releases). Desktop and Android apps update themselves from GitHub Releases (we are working on F-Droid and SideStore support). See [docs/distribution.md](docs/distribution.md) for signing status and installing unsigned builds.

## Repository layout

| Path | What |
|---|---|
| `crates/model` | Shared domain types (symbols, bars, timeframes) |
| `crates/market` | Market data provider trait + providers |
| `crates/ta` | Built-in technical analysis functions (`ta.*`) |
| `crates/pine` | Pine Script v6 lexer, parser, type checker, interpreter |
| `crates/paper` | Paper trading engine (orders, fills, commission, margin) |
| `crates/chart` | Chart model and wgpu renderer |
| `crates/client` | API client (REST + WebSocket) shared by all apps |
| `crates/ffi` | UniFFI bindings for Swift, Kotlin and C# |
| `crates/wasm` | WebAssembly bindings for the web app |
| `server/` | `candela-server` backend |
| `apps/<platform>/` | Native apps |
| `deploy/` | Docker Compose and example configuration |
| `docs/` | Architecture, design, roadmap, guides |

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). Contributions require agreeing to the [CLA](CLA.md) (sign-off).

AI coding agents: start with [AGENTS.md](AGENTS.md).

## License

Copyright © 2026 LofisMusk.

Candela is free software: you can redistribute it and/or modify it under the terms of the [GNU Affero General Public License, version 3](LICENSE) (AGPL-3.0-only), as published by the Free Software Foundation. It comes without any warranty; see the license for details.

The AGPL also covers running Candela as a service: if you run a modified version on a server, its users must be able to get the source of exactly that version.

## Disclaimer

Candela is not affiliated with, endorsed by or connected to TradingView, Inc. *Pine Script* is a trademark of TradingView, Inc.; Candela implements a compatible interpreter written from scratch. Market data is provided by third parties under their own terms; you are responsible for complying with them. Candela is for education and paper trading only. Nothing in it is financial advice.
