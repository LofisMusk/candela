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

Not started. First session: viewport + candles/volume + crosshair + winit demo, then the Linux GTK4 hosting spike (open decision #2).
