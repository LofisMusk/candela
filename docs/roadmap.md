# Roadmap and workstreams

Work is split into **workstreams**. Each one maps to a directory and an area `AGENTS.md`, so it can be handled by a separate agent session (see [sessions.md](sessions.md)). Checkboxes are updated by the session that completes the item.

## Milestones

### M0: Foundation
- [x] Repository, license, contributing guide, agent guides
- [x] Cargo workspace with crate skeletons
- [x] CI (fmt, clippy, test), Docker image to GHCR, release workflow skeleton

### M1: Web app (desktop + mobile-optimised PWA) on the core MVP

M1 ships **one web client that works well on desktop and on phones**: an installable PWA. It validates the whole core end to end before any native app exists.

- [x] `model`: symbols, instruments, bars, timeframes, sessions/timezones
- [x] `market`: provider trait; Binance (no key needed) and Alpaca adapters; Yahoo fallback
- [x] `server`: config, DB, migrations, auth (email + username + password, verification, reset), JWT + refresh
- [ ] `server`: market gateway (history endpoint, WS ticks, bar cache)
- [ ] `chart`: viewport, candles, volume, crosshair, scales, wgpu on WebGPU/WebGL2
- [x] `ta`: core functions (sma, ema, rma, wma, rsi, macd, bb, atr, stoch, vwap, …); the whole priority list from [pine.md](pine.md) is implemented
- [x] `pine`: lexer, parser, AST (with spans and error recovery)
- [ ] `pine`: type checker, runtime for indicators (`plot*`, `input.*`, `ta.*`, `math.*`, `str.*`, `color.*`)
- [x] `apps/web`: SolidJS app shell and design tokens (scaffold)
- [ ] `apps/web`: login/register/reset screens
- [ ] `apps/web`: desktop layout: chart + watchlist + symbol search, indicators dialog, Pine editor
- [ ] `apps/web`: mobile layout (bottom tabs: Watchlist, Chart, Trade, Alerts, More), touch gestures on the chart, safe areas
- [ ] `apps/web`: PWA (manifest, service worker, offline shell, install prompt), tested on iOS Safari and Android Chrome

### M2: Trading
- [ ] `paper`: accounts, market/limit/stop orders, brackets (TP/SL), commission models, leverage and margin, liquidation
- [ ] `server`: paper API + journal API
- [ ] `pine`: `strategy.*` + strategy tester report
- [ ] Drawings (trend line, horizontal/vertical, ray, fib, rectangle, text, measure) with sync

### M3: Alerts and push
- [ ] Price alerts, Pine `alertcondition()` / `alert()` on the server
- [ ] ntfy publisher, UnifiedPush sender, **Web Push to the PWA** (VAPID; shares encryption code with UnifiedPush), email fallback
- [ ] Passkeys (server + web), then native flows

### M4: Native apps (can start after M1's API stabilises; can run in parallel)
- [ ] `ffi` + `client` crates exposed to Swift/Kotlin/C#
- [ ] `apps/apple` (iOS + macOS)
- [ ] `apps/android` (+ UnifiedPush, self-update)
- [ ] `apps/windows` (+ self-update)
- [ ] `apps/linux` (+ Flatpak/AppImage)

### M5: Polish
- [ ] Multi-chart layouts, replay mode, more drawing tools, more of Pine (`request.security`, `matrix`, `map`, libraries)
- [ ] OTA update channels, signing (if the owner gets an Apple Developer account)
- [ ] Docker Hub publishing in addition to GHCR

## Open decisions (ask the owner before building)

| # | Question | Context |
|---|---|---|
| 2 | Linux chart surface approach (texture via GdkTexture vs. GtkGLArea) | Spike in the `chart` workstream. |
| 4 | Journal attachment storage: local disk volume only, or optional S3-compatible | Server journal session. |
| 6 | Windows distribution: MSIX + App Installer (auto-update) vs. Velopack-style installer | Windows workstream; signing affects SmartScreen. |
| 7 | Docker Hub namespace, once Docker Hub publishing is wanted | Owner picked GHCR-only for now. |

## Decided

| Topic | Decision |
|---|---|
| UI stack | Rust core + native shells (SwiftUI, Compose, WinUI 3, GTK4, TS + WASM) |
| Market data | Pluggable providers, users' own keys, server-side gateway |
| Pine import | Paste / `.pine` file / GitHub or Gist URL + built-in library. No scraping of tradingview.com |
| License | PolyForm Noncommercial 1.0.0 + CLA via sign-off |
| Registry | GHCR (`ghcr.io/lofismusk/candela-server`) |
| Apple signing | None for now (no paid developer account); unsigned builds |
| Repo language | English; owner communication in Polish |
| Commit attribution | No AI co-author trailers |
| M1 scope | Web app for desktop **and** phones (installable PWA) before native apps |
| Web UI framework | SolidJS + TypeScript + Vite (was open decision #1) |
| PWA push | Web Push to the installed PWA (works on iOS 16.4+ without an Apple Developer account); ntfy stays available everywhere |
| Registration | Open by default (`CANDELA_REGISTRATION=open`) with email verification; `closed` disables sign-up. No invite mode and no admin role for now (owner, Dec 2026) (was open decision #3) |
| Auth tokens | Access JWT (HS256) 15 min; opaque rotating refresh token 30 days, extended on each refresh; replaying a rotated refresh token revokes the session. Login is refused until the email is verified |
| v1 data providers | Binance (spot + USDⓈ-M futures), Alpaca (free plan, IEX) and Yahoo (best-effort fallback); Coinbase, Finnhub, Twelve Data later (was open decision #5) |
| GitHub Actions versions | Keep the versions currently pinned in the workflows; Dependabot bump PRs were declined by the owner |
