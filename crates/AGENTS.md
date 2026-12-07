# crates/: Rust core

Shared logic for the server and all apps. Crate-specific guides: [market](market/AGENTS.md), [pine](pine/AGENTS.md), [paper](paper/AGENTS.md), [chart](chart/AGENTS.md). This file covers the rest and the rules for all crates.

## Rules for all crates

- Library crates must not depend on `tokio` unless they do I/O (`market`, `client`). `model`, `ta`, `pine`, `paper` and `chart` must compile to `wasm32-unknown-unknown`, so no threads, filesystem or system time inside them (pass time in).
- Public APIs are contracts used across FFI. Keep them small; prefer plain data structs + `enum`s that map well to UniFFI (no generics or lifetimes on FFI-facing types).
- `#![forbid(unsafe_code)]` everywhere except `ffi` and the platform-surface code in `chart`, where each `unsafe` gets a `// SAFETY:` comment.
- Every public item has a doc comment.

## candela-model
Domain types used everywhere: `Symbol` (`PROVIDER:TICKER`), `Instrument` (tick size, currency, exchange, timezone, session), `Timeframe`, `Bar` (OHLCV + time in UTC ms), `Tick`/`Quote`. Serde-serialisable, stable wire format (it is part of the API). `Session` uses Pine-style strings (`0930-1600:23456`, `24x7`), `Timezone` IANA names (tz data compiled in via `chrono-tz`, so it works on wasm). `BarAligner` defines which bar an instant belongs to; its conventions are documented in [docs/data-providers.md](../docs/data-providers.md#bar-time-conventions) and must match wherever bars are built (server, chart, Pine).

## candela-ta
Pure functions and incremental (streaming) versions of technical indicators; Pine's `ta.*` calls into this crate. Every function needs:
- a batch form over slices and an incremental state struct (for bar-by-bar Pine execution and real-time updates);
- `na` handling consistent with Pine (warm-up periods produce `NaN`);
- exact-value tests (reference values computed independently: hand calculations or published formulas; never copied from TradingView output).
Priority list: [docs/pine.md](../docs/pine.md#built-in-ta-priority-list-for-candela-ta).

**Status:** the whole priority list is implemented (batch `fn(&[f64], ..) -> Vec<f64>` plus an incremental struct per function, 42 exact-value tests, compiles for `wasm32-unknown-unknown`). Design:
- Every state implements `Indicator`: `update(x)` commits a confirmed bar, `peek(x)` evaluates the unconfirmed realtime bar without committing (default = clone + update), `step(x, confirmed)` picks one. Batch functions just run the same state over slices.
- Multi-series inputs are tuples: `(src, high, low)` for `stoch`/`Stoch`, `(high, low, close)` for `tr/atr/wpr/dmi/supertrend/sar`, `(src, volume)` for `vwma/mfi/obv`, `(src, high, low, close)` for `kc`.
- `na` = `NaN`. Windowed functions are `NaN` while any value in the window is `NaN`; recursive ones (`ema`, `rma`, `cum`, `rsi`, ...) return `NaN` for a `NaN` input and keep their state. Length `0` is clamped to `1` (the Pine front-end must reject it).
- Choices where Pine's docs are ambiguous (revisit when Pine golden tests exist): `ema` is seeded with the SMA of the first `len` valid values (not the first source value); `pivothigh/low` treat the first bar of a tie as the pivot; `highestbars/lowestbars` prefer the most recent bar on ties; `rising/falling` compare against each of the previous `len` values; `tsi` returns the ratio in `[-1, 1]`; `dmi` has no `fixnan`; `supertrend` direction is `NaN` in warm-up; `sar` follows the pseudo-code from Pine's reference (hand-checked, not verified against another implementation).
- Not implemented (not on the list): `vwap` standard-deviation bands, `ta.sar` bar-index quirks beyond the reference algorithm.

## candela-client
The API client used by every app: REST + WebSocket (tokio + reqwest + tokio-tungstenite), token refresh, reconnect with backoff, subscription multiplexing, a small local cache. It exposes an async, callback/stream-friendly API that `ffi` can wrap. It mirrors the server API: when the server API changes, update the client in the same PR or the next one.

## candela-ffi
UniFFI bindings over `client`, `chart`, `pine` (compile/check for the editor) and `paper` (local preview). It generates:
- Swift package → consumed by `apps/apple`
- Kotlin → consumed by `apps/android` (built with `cargo-ndk`)
- C# (via `uniffi-bindgen-cs`) → consumed by `apps/windows`
Build scripts live in `crates/ffi/scripts/` (to be created). Only this crate defines `#[uniffi::export]` items; other crates stay FFI-agnostic.

## candela-wasm
`wasm-bindgen` bindings for the web app: chart renderer (WebGPU/WebGL2 canvas), Pine, TA, paper preview. The web app does networking in TypeScript (the browser's fetch/WebSocket), not through `client`.
