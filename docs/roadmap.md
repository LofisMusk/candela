# Roadmap and workstreams

Work is split into **workstreams**. Each one maps to a directory and an area `AGENTS.md`, so it can be handled by a separate agent session (see [sessions.md](sessions.md)). Checkboxes are updated by the session that completes the item.

## Milestones

### M0: Foundation
- [x] Repository, license, contributing guide, agent guides
- [x] Cargo workspace with crate skeletons
- [x] CI (fmt, clippy, test), Docker image to GHCR, release workflow skeleton

### M1: Core MVP (web first, to validate the core end to end)
- [ ] `model`: symbols, instruments, bars, timeframes, sessions/timezones
- [ ] `market`: provider trait; Binance (no key needed) and Alpaca adapters; Yahoo fallback
- [ ] `server`: config, DB, migrations, auth (email + username + password, verification, reset), JWT + refresh
- [ ] `server`: market gateway (history endpoint, WS ticks, bar cache)
- [ ] `chart`: viewport, candles, volume, crosshair, scales, wgpu on WebGPU/WebGL2
- [ ] `ta`: core functions (sma, ema, rma, wma, rsi, macd, bb, atr, stoch, vwap, …)
- [ ] `pine`: lexer, parser, AST, type checker, runtime for indicators (`plot*`, `input.*`, `ta.*`, `math.*`, `str.*`, `color.*`)
- [ ] `apps/web`: login, chart + watchlist + symbol search, indicators dialog, Pine editor

### M2: Trading
- [ ] `paper`: accounts, market/limit/stop orders, brackets (TP/SL), commission models, leverage and margin, liquidation
- [ ] `server`: paper API + journal API
- [ ] `pine`: `strategy.*` + strategy tester report
- [ ] Drawings (trend line, horizontal/vertical, ray, fib, rectangle, text, measure) with sync

### M3: Alerts and push
- [ ] Price alerts, Pine `alertcondition()` / `alert()` on the server
- [ ] ntfy publisher, UnifiedPush sender, email fallback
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
| 1 | Web UI framework (proposal: SolidJS or Svelte 5; plain TS also possible) | Decide in the first `apps/web` session. |
| 2 | Linux chart surface approach (texture via GdkTexture vs. GtkGLArea) | Spike in the `chart` workstream. |
| 3 | Registration mode default: open, invite codes, or admin-created accounts | Server auth session. |
| 4 | Journal attachment storage: local disk volume only, or optional S3-compatible | Server journal session. |
| 5 | Exact provider list for v1 (Alpaca + Binance + Yahoo proposed; Coinbase, Finnhub, Twelve Data later?) | Market workstream. |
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
