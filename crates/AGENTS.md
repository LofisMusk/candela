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

`src/web.rs` is the `wasm32`-only binding layer; `src/api.rs` holds the target-independent JSON conversions and is unit-tested natively (`cargo test -p candela-wasm`). Basic chart wiring (events, resize, render loop) is in the `lib.rs` doc comment.

### TypeScript contract: Pine and indicators

All positions are **UTF-16 code units** (JS string indices, CodeMirror/Monaco); `byteStart/byteEnd` are the raw UTF-8 offsets. Times are UTC milliseconds. Inputs are keyed by **input id** (source order, from `compilePine().inputs[i].id`), as strings in JSON. Colours are `"#RRGGBBAA"`. Script errors are values, never exceptions; the functions only throw for malformed JSON from the host.

```ts
interface PineDiagnostic {
  severity: "error";
  message: string;
  line: number; column: number;          // 1-based, column in UTF-16 units
  endLine: number; endColumn: number;
  from: number; to: number;              // UTF-16 offsets
  byteStart: number; byteEnd: number;    // UTF-8 offsets
  barIndex?: number;                     // runtime errors only
}
type PineValue = number | boolean | string | null;   // null = na
interface PineInput {
  id: number;
  kind: "int" | "float" | "bool" | "string" | "color" | "source" | "timeframe";
  title: string; defval: PineValue; options: PineValue[];
  min?: number | null; max?: number | null; step?: number | null;   // unset: null
  group?: string; tooltip?: string; inline?: string; confirm?: boolean; // unset: ""
}
interface PineScriptInfo {
  title: string; shortTitle: string; overlay: boolean;
  precision: number | null; format: string;            // "inherit" | "price" | "volume" | "percent" | ...
  inputs: PineInput[];
  outputs: { id: number; kind: "plot" | "plotshape" | "plotchar" | "plotarrow" | "plotcandle"
             | "plotbar" | "hline" | "fill" | "bgcolor" | "barcolor"; title: string }[];
}
type PineCompileResult =
  | ({ ok: true; diagnostics: [] } & PineScriptInfo)
  | { ok: false; diagnostics: PineDiagnostic[] };
interface IndicatorState extends PineScriptInfo {
  id: number;
  pane: number | null;                    // 0 = price pane
  visible: boolean;
  inputValues: Record<string, PineValue>; // effective values (overrides or defaults)
  inputsSummary: string;                  // as shown in the status line
  error: PineDiagnostic | null;           // runtime error: the script stopped at error.barIndex
}

// free functions
compilePine(source: string): PineCompileResult;
listBuiltinIndicators(): { id: string; title: string; shortTitle: string; category: string }[];
builtinIndicatorSource(id: string): string | undefined;

// CandelaChart
addIndicator(source: string, inputsJson: string): { ok: true; id: number } | { ok: false; diagnostics: PineDiagnostic[] };
removeIndicator(id: number): boolean;
setIndicatorInputs(id: number, inputsJson: string): boolean;   // replaces all overrides
setIndicatorVisible(id: number, visible: boolean): boolean;
indicators(): IndicatorState[];
indicatorAt(x: number, y: number): number | undefined;         // status line hit (CSS px)
cursorAt(x: number, y: number): string;                        // CSS cursor value
setScriptContext(json: string): void;   // { ticker, prefix, description, currency, baseCurrency,
                                        //   type, mintick, pointValue, timezone, session, timeframe }
prependBars(flat: Float64Array): number;            // older bars, oldest first; 0 = start of history
wantsHistoryBefore(): number | undefined;           // take semantics: once per request
historyRequestFailed(): void;
showSince(fromMs: number): void;                    // range buttons: bars from fromMs to the latest; fits all if before the first bar
```

Indicators recompute on `setBars`, `updateLastBar` (the last bar runs unconfirmed, so ticks never commit state; a newer bar confirms it), `prependBars` and `setScriptContext`. The chart draws status lines, panes and axis labels itself; the host only needs the dialog, the editor and the settings form.

```ts
import init, { createChart, compilePine, listBuiltinIndicators, builtinIndicatorSource } from "./wasm-pkg/candela_wasm.js";
await init();
const chart = await createChart(canvas);
chart.setBars(flat);                                    // [time, o, h, l, c, v, ...]
chart.setScriptContext(JSON.stringify({ ticker: "BTCUSDT", prefix: "BINANCE", type: "crypto", mintick: 0.01, timeframe: "60" }));

const rsi = chart.addIndicator(builtinIndicatorSource("rsi")!, JSON.stringify({ 0: 21 }));
if (!rsi.ok) showErrors(rsi.diagnostics);

const check = compilePine(editor.value);                // as the user types
markers = check.ok ? [] : check.diagnostics.map(d => ({ from: d.from, to: d.to, message: d.message }));

const frame = (t: number) => {
  chart.tick(t); chart.render();
  const before = chart.wantsHistoryBefore();            // user scrolled near the first bar
  if (before !== undefined)
    fetchBars({ to: before - 1, limit: 1000 })
      .then(bars => chart.prependBars(bars), () => chart.historyRequestFailed());
  requestAnimationFrame(frame);
};
requestAnimationFrame(frame);
canvas.addEventListener("click", e => {
  const id = chart.indicatorAt(e.offsetX, e.offsetY);
  if (id !== undefined) openIndicatorMenu(chart.indicators().find(i => i.id === id)!);
});
```
