# Splitting work into agent sessions

Candela is too big for one agent context. Work is done in **separate sessions, one workstream each**. Each session reads the root `AGENTS.md` plus its area `AGENTS.md`, does its task, keeps `main` green and ticks items in [roadmap.md](roadmap.md).

## Rules for every session

1. Start by reading `AGENTS.md`, your area's `AGENTS.md` and the docs it links to. Don't read the whole repo.
2. Work on a branch `area/topic`, open a PR (or commit to `main` if the owner says so), and make sure CI passes.
3. Only touch your area. Contract changes in other areas (API, DB, FFI, crate public API) must be minimal and documented.
4. If an **open decision** blocks you, ask the owner instead of guessing.
5. At the end, update the roadmap checkboxes and the area `AGENTS.md` (current status, gotchas you discovered) so the next session starts warm.
6. Save tokens: use subagents only for broad searches or independent research, not for small edits.

## Dependency order

```
model ──► market ──► server (gateway) ──► client ──► ffi ──► apple / android / windows
  │                                          └──► wasm ──► web
  ├──► ta ──► pine ──► (server alerts, chart indicator plots)
  ├──► paper ──► server (paper API), pine (strategy.*)
  └──► chart ──► all apps
server auth: independent, can start immediately
```

### M1 waves (web + mobile PWA)

- **Wave 1 (now, in parallel):** server auth · model + market · Pine front-end.
- **Wave 2:** server market gateway · chart renderer (wgpu/WASM, touch + mouse input) · TA library · web app shell + auth screens.
- **Wave 3:** web desktop layout + mobile layout + PWA · Pine runtime + indicator plots on the chart.

Other sessions that could also run in parallel at any time: `ta`, `chart spike`.

When several sessions run at once, each one ticks **only its own lines** in the roadmap to avoid merge conflicts.

## Ready-to-paste session prompts

Copy one into a new Claude Code session opened in the repo root.

**1. Model + market data**
> Read AGENTS.md and crates/market/AGENTS.md. Implement `candela-model` (symbols, instruments, bars, timeframes, exchange sessions) and the `candela-market` provider trait with Binance and Alpaca adapters (history + live stream), with tests against recorded fixtures. Ask me about anything unclear.

**2. Server auth**
> Read AGENTS.md and server/AGENTS.md. Implement config, PostgreSQL + migrations, and auth: register (email + username + password; registration open by default via `CANDELA_REGISTRATION`), email verification, login by email or username, JWT access + refresh tokens, password reset via SMTP. Ask me about anything unclear.

**3. TA library**
> Read AGENTS.md and crates/AGENTS.md. Implement the core `candela-ta` functions listed in docs/pine.md with exact-value tests (the reference values must come from your own calculations or public formulas, not copied from TradingView output).

**4. Pine front-end**
> Read AGENTS.md, crates/pine/AGENTS.md and docs/pine.md. Implement the Pine v6 lexer (including indentation and line continuation rules), parser and AST, with golden tests. No runtime yet.

**5. Chart renderer spike**
> Read AGENTS.md and crates/chart/AGENTS.md. Build the chart viewport and candle/volume rendering with wgpu, plus a small native winit demo binary. Then spike the Linux GTK4 hosting options and report back.

**6+. Apps**: start after M1. Use `apps/<platform>/AGENTS.md` as the brief.
