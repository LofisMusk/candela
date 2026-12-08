# crates/chart: chart model and renderer

Read first: [docs/design.md](../../docs/design.md) (look and layout), [docs/keybindings.md](../../docs/keybindings.md), [docs/architecture.md](../../docs/architecture.md#platform-surface-hosting-chart).

## Responsibilities

- **Model:** panes, series (candles, bars, line, area, baseline, Heikin-Ashi, columns), price scales (normal/log/percent/indexed, invert, auto-scale, margins), time scale (bar spacing, right offset, gaps for sessions), crosshair, status line data.
- **Drawings:** tool state machines (create, select, drag handles, magnet, constrain angle), hit-testing, serialisation (synced via the server). Coordinates are stored as (time, price), never pixels.
- **Indicator rendering:** draws `candela-pine` outputs (plots, shapes, fills, bgcolor, lines, labels, boxes, tables).
- **Input:** a platform-agnostic event API (`pointer_down/move/up`, `scroll`, `pinch`, `key`) plus the shared **keymap** (see keybindings.md). Platforms forward raw events and don't implement chart gestures themselves.
- **Rendering:** wgpu. Instanced quads for candles; line strips with proper joins for plots; text through `glyphon`. Target: 60 fps at 20k bars and 10 indicators on mid-range phones; 120 Hz on ProMotion.

## Surface integration

Expose `ChartSurface::new(raw_window_handle | platform-specific handle, size, scale_factor)`. Each platform owns the native view and calls `resize`, `render` and the input events. Rendering is on demand (when dirty), not a busy loop.

## Rules

- The model and layout math (`viewport`, scales, hit-testing) must be **renderer-independent** and unit-tested without a GPU.
- Colours come from design tokens; never hardcode them in shaders.
- Keep a `demo` binary (winit) for fast iteration without any app.

## Status

First session done (chart core):
- **Model** (no GPU, unit-tested): `TimeScale` (logical bar index <-> x, bar spacing, right offset, zoom around a point, pan, fit, clamping; follows new bars unless scrolled back), `PriceScale` (normal/log/percent via internal coordinates, invert, auto-scale with margins, manual scale/pan, nice ticks), `Layout` (main pane + volume overlay in its bottom 20%, price and time axes, hit-testing), crosshair snapped to bars with price/time labels, last price label, status line (OHLC of the hovered bar), time ticks weighted by calendar boundaries (UTC for now).
- **Input** (`input.rs`, `keymap.rs`): `pointer_down/move/up/cancel/leave`, `wheel`, `pinch`, `key`, `tick`/`next_deadline` (long press; the chart never reads a clock). Mouse drag pans, axis drags scale, the wheel zooms around the cursor; touch: one-finger pan, two-finger pinch, long-press crosshair. The keymap covers the navigation shortcuts of keybindings.md (not yet verified per platform; no rebinding yet).
- **Scene** (`scene.rs`): `Chart::scene()` emits pixel-snapped rects, triangles and text runs in physical pixels, in five layers (base, indicators, labels, last price, crosshair).
- **Renderer** (`render/`): one instanced-quad pipeline for all rects, one triangle pipeline (`tri.wgsl`) for indicator geometry (lines carry a per-vertex distance from the centre line for 1 px edge anti-aliasing), glyphon text with the embedded Inter font (`fonts/`, OFL 1.1; `font.rs` measures text from the font's advance widths, digits use the `tnum` feature so prices stay aligned), colours only from `Theme` (a test checks them against `docs/design-tokens.json`). `ChartSurface::new(target, w, h)` takes any `wgpu::SurfaceTarget` (winit window, canvas); `render` draws only when the chart is dirty. The GPU test is `#[ignore]` (run `cargo test -p candela-chart -- --ignored` locally).
- **Demo:** `cargo run -p candela-chart --example demo` (winit, generated bars, simulated live updates, `T` toggles the theme).
- **Web:** `candela-wasm` exposes `createChart(canvas)` → `CandelaChart` (WebGPU with WebGL2 fallback).

Second session done (Pine indicators):
- **Indicators** (`indicator.rs`): `Chart::add_indicator(source, inputs) -> Result<IndicatorId, Vec<IndicatorError>>`, `remove_indicator`, `set_indicator_inputs` (replaces overrides, recomputes), `set_indicator_visible`, `indicators()`, `indicator_pane`, `set_script_context(SymInfo, timeframe)`, `set_indicator_clock`. Each indicator owns a `candela_pine::Runtime` and stores outputs column-wise (`OutputData`), aligned with the chart's bars. History bars run confirmed; the last bar runs unconfirmed, so `update_last_bar` ticks never commit state and a newer bar confirms the previous one first. `set_bars` and `prepend_bars` recompute from scratch. Runtime errors are kept on the indicator (`error()`, with location and `bar_index`) and the values up to that bar stay drawn.
- **Panes** (`layout.rs`): overlay indicators draw on the price pane (and extend its auto-scale); others get a pane below it with its own `PriceScale`, axis labels and crosshair label. Panes are sized by weights (price pane 1.0, new panes 0.3), have a minimum height, and the separators are draggable (`Cursor::RowResize`); the time scale and crosshair are shared.
- **Plots** (`plots.rs`): `plot` styles line, step line, line/area with breaks (`*br`), histogram, columns, area, circles and cross; `hline` (solid/dashed/dotted); `fill` between plots or hlines (per-bar colour); `bgcolor`; `plotshape`/`plotchar`/`plotarrow` basic shapes (characters as text) at absolute/above/below bar positions; `offset`, `show_last`, `display`, per-bar colours with transparency, `linewidth`. `na` values break lines except for `style_line/stepline/area`, which bridge them like Pine; an `na` colour hides that segment. Geometry is clipped to the pane on the CPU (no scissor rects).
- **Status lines** (`legend.rs`): one line per indicator under the main one: short title, inputs summary, values at the crosshair bar (or the last bar) in each output's colour, or the runtime error. `indicator_at(x, y)` hit-tests them; value labels for each plot's last value go on the pane's price axis.
- **History paging:** `take_history_request() -> Option<TimestampMs>` returns the first bar's time once when the view comes within `HISTORY_MARGIN_BARS` (50) of it, then stays quiet until `prepend_bars(bars)` (keeps the view: the time scale is anchored to the latest bar) or `history_request_failed()`. `prepend_bars` with nothing older marks the start of history.
- **Demo:** adds BB, EMA, RSI, MACD and Volume from the built-in library, `I` toggles them, and scrolling back pages in generated history.

Known gaps: plot value labels on the axis are not de-overlapped; `plotcandle`/`plotbar`/`barcolor` are ignored; `plotshape` `size`/`text` and `location.top/bottom` in the price pane are basic; no drawings (`line/label/box/table`, Pine phase 2); prepend recomputes every indicator (fine for ~10 indicators x 5k bars, revisit for 20k+); no per-indicator price scale settings (log/percent) in sub-panes; indicator panes cannot be reordered, collapsed or maximised yet.

Next: a raw-window-handle constructor for the native shells (needs `unsafe` with `// SAFETY:`), countdown to bar close under the last price label, exchange time zones on the time axis, kinetic scrolling, double-click to reset the price scale, more series types and indicator panes, then the Linux GTK4 hosting spike (open decision #2).
