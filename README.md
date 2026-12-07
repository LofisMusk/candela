# Candela

**Self-hosted, native, multi-platform charting and paper-trading platform with a Pine Script® v6 interpreter.**

Candela is a hobby project for a small group of friends: a charting workstation that feels like the big web charting platforms, with no feature paywalls. You run it yourself and use it from native apps on every major platform.

> **Status: early development.** The repository is scaffolded and the architecture is defined; most features below are planned, not yet implemented. The first milestone is the web app for desktop and phones (installable PWA); native apps follow. See [docs/roadmap.md](docs/roadmap.md).

## Features (planned)

- **Charts:** candles, bars, line, area and Heikin-Ashi charts on a fast GPU renderer (wgpu), multi-chart layouts, synced crosshair, replay.
- **Drawings:** trend lines, rays, horizontal and vertical lines, Fibonacci tools, rectangles, text, measure. Synced across devices.
- **Indicators:** a built-in `ta.*` library plus a **Pine Script v6 interpreter**, so community scripts can be pasted, uploaded as `.pine` files or imported from GitHub. Unlimited indicators per chart.
- **Paper trading:** several paper accounts per user with custom starting balance, commission model, leverage and margin, plus a trading **journal** (notes, tags, screenshots, stats).
- **Alerts:** price and Pine `alertcondition()` / `alert()` alerts evaluated on the server and delivered via **ntfy** and **UnifiedPush**, with no Google or Apple push services required on Android.
- **Market data:** pluggable providers, each user brings their own free API keys:
  - US stocks: Alpaca (IEX real-time, history since 2016)
  - Crypto: Binance, Coinbase (real-time, full history)
  - Futures and indices: Yahoo Finance (unofficial, delayed; best effort)
- **Accounts:** email + username registration, email verification, password reset, **passkeys**.
- **Native apps, no Electron:**

  | Platform | UI toolkit |
  |---|---|
  | iOS / iPadOS | SwiftUI (Liquid Glass) |
  | macOS | SwiftUI + AppKit |
  | Android | Jetpack Compose (Material 3) |
  | Windows | WinUI 3 (Windows App SDK) |
  | Linux | GTK 4 + libadwaita |
  | Web (desktop + phones, installable PWA) | SolidJS + TypeScript + WebAssembly |

  All apps share one Rust core: Pine interpreter, indicators, chart renderer and API client.

- **Keyboard first:** shortcuts that follow the conventions traders already know ([docs/keybindings.md](docs/keybindings.md)).

## Architecture in one picture

```
 ┌───────────── native apps (SwiftUI / Compose / WinUI 3 / GTK4 / Web) ─────────────┐
 │  thin platform UI  ──►  candela-ffi / candela-wasm  ──►  Rust core               │
 │                         (pine, ta, chart renderer, paper engine, API client)      │
 └───────────────────────────────────────┬──────────────────────────────────────────┘
                                         │ HTTPS + WebSocket
                         ┌───────────────▼────────────────┐
                         │  candela-server (Rust, axum)   │──► ntfy / UnifiedPush
                         │  auth, sync, paper accounts,   │
                         │  market-data gateway + cache,  │──► Alpaca / Binance /
                         │  server-side Pine alerts       │    Coinbase / Yahoo
                         └───────────────┬────────────────┘
                                         │
                                   PostgreSQL
```

Details: [docs/architecture.md](docs/architecture.md).

## Self-hosting

Quick start with Docker:

```bash
git clone https://github.com/LofisMusk/candela.git
cd candela/deploy
cp .env.example .env    # then edit it: domain, SMTP, secrets
docker compose up -d
```

The server image is published to `ghcr.io/lofismusk/candela-server`. For bare-metal installs (systemd + PostgreSQL + reverse proxy), see [docs/self-hosting.md](docs/self-hosting.md).

## Downloads

Builds for every platform are attached to [GitHub Releases](https://github.com/LofisMusk/candela/releases). Desktop and Android apps update themselves from GitHub Releases. See [docs/distribution.md](docs/distribution.md) for signing status and installing unsigned builds.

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

[PolyForm Noncommercial 1.0.0](LICENSE.md): free to use, study, modify and fork for **non-commercial** purposes. Commercial use is not permitted. Copyright © 2026 LofisMusk.

## Disclaimer

Candela is not affiliated with, endorsed by or connected to TradingView, Inc. *Pine Script* is a trademark of TradingView, Inc.; Candela implements a compatible interpreter written from scratch. Market data is provided by third parties under their own terms; you are responsible for complying with them. Candela is for education and paper trading only. Nothing in it is financial advice.
