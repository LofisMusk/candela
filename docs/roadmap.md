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
- [x] `server`: market gateway (history endpoint, WS ticks, bar cache), provider keys and symbol search; client contract in [api-market.md](api-market.md)
- [x] `chart`: viewport, candles, volume, crosshair, scales, wgpu on WebGPU/WebGL2
- [x] `ta`: core functions (sma, ema, rma, wma, rsi, macd, bb, atr, stoch, vwap, …); the whole priority list from [pine.md](pine.md) is implemented
- [x] `pine`: lexer, parser, AST (with spans and error recovery)
- [x] `pine`: type checker, runtime for indicators (`plot*`, `input.*`, `ta.*`, `math.*`, `str.*`, `color.*`)
- [x] `pine`: built-in indicator library (SMA, EMA, WMA, VWAP, BB, Donchian, Keltner, RSI, MACD, Stochastic, CCI, Volume, OBV, ATR, Supertrend, DMI) with golden tests
- [x] `chart`: Pine indicators (overlay and stacked panes, plot styles, fills, shapes, status lines), history paging; exposed in `candela-wasm` (`compilePine`, `addIndicator`, …)
- [x] `apps/web`: SolidJS app shell and design tokens (scaffold)
- [x] `apps/web`: login/register/reset screens (passkeys follow with M3)
- [x] `apps/web`: desktop layout: chart + watchlist + symbol search, indicators dialog, Pine editor (plus indicators sheet and user scripts on phones, history paging; tested in Chrome desktop/mobile emulation and the iOS Simulator)
- [x] `apps/web`: mobile layout (bottom tabs: Watchlist, Chart, Trade, Alerts, More), touch gestures on the chart, safe areas (tested in the iOS Simulator, Safari and installed app, and in Chrome mobile emulation; no physical device, by owner decision)
- [x] `apps/web`: PWA (manifest, service worker, offline shell, install prompt) (tested in the iOS Simulator: install, standalone launch, offline launch, update prompt; and in Chrome mobile emulation; no physical device, by owner decision)

### M2: Trading
- [x] `paper`: accounts, market/limit/stop orders, brackets (TP/SL), commission models, leverage and margin, liquidation (tiered commissions, margin-call warnings and FX conversion still open, see [crates/paper/AGENTS.md](../crates/paper/AGENTS.md#status))
- [x] `server`: paper API + journal API; client contract in [api-paper.md](api-paper.md)
- [x] `server`: journal attachments (screenshots) stored on a local disk volume; client contract in [api-paper.md](api-paper.md#attachments)
- [x] `pine`: `strategy.*` + strategy tester report
- [x] `chart`: drawings (trend line, ray, extended line, horizontal line/ray, vertical line, fib retracement, rectangle, text, measure) with magnet, angle constraint, lock/hide, touch; JSON format and `candela-wasm` drawing API
- [x] Drawings: web toolbar (desktop toolbar, phone sheet, floating style bar, shortcuts) and per-symbol storage in `localStorage`
- [ ] Drawings: server sync
  - [x] `server`: per-symbol drawings with versions (`If-Match`), WebSocket `drawings_changed`; client contract and `localStorage` migration in [api-drawings.md](api-drawings.md)
  - [ ] `apps/web`: sync drawings with the server and migrate `candela.drawings.v1`
- [x] `chart`: order/position lines (drag to move with tick snapping, cancel "×", TP/SL dragged out of a position, events with take semantics) and strategy trade markers with entry–exit lines; `candela-wasm` trading API
- [x] `apps/web`: paper trading (accounts, order ticket, positions/orders/history/summary with live updates; phone Trade tab)
- [x] `apps/web`: journal (list with filters, Markdown editor with preview, linked fills, "Add to journal" from a fill; phones under More)
- [x] `apps/web`: strategy tester, on-chart order/position lines and trade markers, journal attachments UI (tested in Chrome desktop and mobile emulation against a local server; the defaults listed in [apps/web/AGENTS.md](../apps/web/AGENTS.md#status) are provisional)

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
| Journal attachments | Stored on a local disk volume only (a directory mounted into the server container, backed up with the database); no S3-compatible storage for now (owner, Dec 2026) (was open decision #4) |
| GitHub Actions versions | Keep the versions currently pinned in the workflows; Dependabot bump PRs were declined by the owner |
| Pine: numeric semantics | `int / int` always yields `float` (v6 manual); division or `%` by zero yields `na`; comparisons with `na` are `false`; `bool` is never `na`. Provisional (overnight), confirm with owner |
| Pine: qualifiers | Variables reassigned with `:=` anywhere are `series`; `ta.*` lengths must be `simple int` (no series lengths yet). Provisional (overnight), confirm with owner |
| Pine: local history | Series inside a function or local block only advance on bars where that code ran (Pine's documented behaviour for functions, applied to blocks too). Provisional (overnight), confirm with owner |
| Pine: loops | `for i = a to b by s`: `s` is a magnitude, direction comes from `a`/`b`, `b` is re-evaluated each iteration; `for…in` iterates tuples until arrays land. Provisional (overnight), confirm with owner |
| Pine: limits | Defaults: 100 000 iterations per loop, 5 000 000 evaluation steps per bar, 500 ms per bar when the host sets a clock, `max_bars_back` 5000. Provisional (overnight), confirm with owner |
| Pine: inputs and colours | Host input values are keyed by input index in source order; named colours use the public reference palette (`color.red` = `#FF5252`, …); `ta.vwap` anchors at the UTC day. Provisional (overnight), confirm with owner |
| Chart text rendering | glyphon with an embedded proportional font, Inter Regular (OFL 1.1, `crates/chart/fonts/`), instead of the system UI font, so the web (where wasm has no system fonts) and native look the same. Digits use OpenType tabular figures (`tnum`) so prices line up; the model measures labels with the font's real advance widths (`ttf-parser`). Owner rejected the earlier monospace font (Hack) |
| Chart defaults | Bar spacing 6 px, right offset 5 bars, price margins 10% top / 20% bottom, volume overlay in the bottom 20%, price axis at least 56 px; axis and crosshair times in UTC until exchange time zones are wired in. Provisional (overnight), confirm with owner |
| Chart touch gestures | One finger pans, two fingers pinch-zoom; long press (500 ms within 8 px) shows the crosshair, which follows the finger and stays until a tap. Provisional (overnight), confirm with owner |
| Chart GPU stack | wgpu 30 (the version glyphon 0.12 targets) with non-sRGB surface formats so blending matches browsers; the `demo` is an example target (`cargo run -p candela-chart --example demo`) so winit stays a dev-dependency. Provisional (overnight), confirm with owner |
| Chart label colours | Crosshair labels: `text.primary` background with `bg.chart` text; last price label: candle colour with the light theme's `bg.chart` (white) text. Provisional (overnight), confirm with owner |
| Web: token storage | Access token in memory only; refresh token in `localStorage` so reloads and new tabs resume the session; refreshes serialised across tabs with the Web Locks API (one in-flight refresh per tab). Provisional (overnight), confirm with owner |
| Web: API types | `openapi-typescript` types plus a committed `openapi.json` snapshot, regenerated by `pnpm gen:api`; offline export through a standalone crate in `apps/web/scripts/openapi-export` (no server change, no DB). Unit tests with Vitest. Provisional (overnight), confirm with owner |
| Web: auth forms | Register asks for email, username and password once (show/hide toggle, no "confirm password" field); "Forgot password?" sits on the login form; verify-email posts the token automatically on page load. Provisional (overnight), confirm with owner |
| Web: service worker | Hand-written (no Workbox), bundled by a Vite plugin from the build output: one versioned cache per build (`candela-shell-<hash>`), older ones deleted on activate; app shell and hashed assets precached (the WASM engine when it was built); `/api` and `/healthz` network-only; navigations fall back to the cached shell. A new version waits until the user taps "Reload". Registered in production builds only. Provisional (overnight), confirm with owner |
| Web: app icon | Temporary flat icon (two candles) from one source SVG, `apps/web/brand/icon.svg`; `pnpm icons` regenerates every size. Swap it for the owner's logo by replacing that SVG. Provisional (overnight), confirm with owner |
| Web: iOS standalone | `apple-mobile-web-app-status-bar-style` = `default` (the page starts below the status bar, so `100dvh` fills the screen and the bar follows the theme colour); `black-translucent` was rejected because iOS left a gap under the tab bar. Landscape chart stays inside the safe area. Provisional (overnight), confirm with owner |
| Web: indicators storage | Chart indicators and user scripts in `localStorage` until the server has layouts/scripts APIs: `candela.pine.v1` (`{version, scripts, charts: {default: [...]}}`; a newer version is opened read-only), the editor draft in `candela.pine-editor.v1`, the bottom panel in `candela.desktop-panel.v1`. Built-ins are stored by id, scripts by id plus a copy of their source. Provisional (overnight), confirm with owner |
| Web: Pine editor | CodeMirror 6 with our own Pine v6 stream grammar (no third-party Pine grammar), lint from `compilePine` after 300 ms; lazy-loaded chunk; the bottom panel opens on the Pine Editor tab; `Mod+Enter` adds/updates on chart, `Mod+S` saves, `Mod+E` toggles the editor. Phones get a Scripts screen under More (paste, file, link, add to chart) instead of an editor. Provisional (overnight), confirm with owner |
| Web: script URL import | Fetched in the browser (no credentials, no referrer, 512 KB cap, HTML rejected); GitHub blob URLs map to `raw.githubusercontent.com`, Gists go through the public Gist API; `tradingview.com` refused. Provisional (overnight), confirm with owner |
| Web: history paging | `GET /bars?to=<oldest−1>` with 1000 bars per page, one request at a time, cancelled on symbol/timeframe change; an empty page ends history; after an error the pager waits (1 s, doubling up to 30 s) before calling `historyRequestFailed`, so the chart asks again without hammering a failing server. Provisional (overnight), confirm with owner |
| Paper: fill model | Market orders fill at the next tick or the next bar's open. Bars walk `open -> nearer extreme -> other extreme -> close` (ties: high first); a gap fills at the gap price, continuous moves at the order price; bracket legs may fill in the same bar as the entry. Slippage only on market/stop fills. Provisional (overnight), confirm with owner |
| Paper: margin and liquidation | Margin used = notional at the last price / leverage; a fill that opens or grows exposure is rejected if equity would drop below margin used (pending orders reserve nothing). Liquidation when equity <= margin used x maintenance fraction (default 0.5, i.e. a 50 % stop-out level), at the exact intrabar price or the gap price; all positions closed, all orders cancelled, no liquidation fee, a negative balance is kept. Provisional (overnight), confirm with owner |
| Paper: commissions and money | Commission = per order + per unit + % of notional, clamped to min/max per order and charged incrementally over partial fills; amounts are exact `Decimal`s (no rounding to cents), serialised as JSON strings. No FX conversion: every symbol is treated as quoted in the account currency. Withdrawals are limited to min(balance, free margin). Provisional (overnight), confirm with owner |
| Server: Alpaca fallback | A user without Alpaca keys who requests `ALPACA:X` gets Yahoo's `X` (`BRK.B` → `BRK-B`); responses carry the actual `source`. Shared bar cache is keyed by source, so Alpaca data fetched with one user's key is only served to users who have Alpaca keys themselves; Alpaca streams are per user. Provisional (overnight), confirm with owner |
| Server: market gateway limits | `/bars`: `limit` default 1000, max 5000; `from`/`to` spans up to 50 000 bars. Bars are cached once closed + 2 min (+ feed delay). WebSocket: auth by first message (not URL), 100 symbols and 8 timeframes per symbol per connection, close code 4401 for auth failures. `CANDELA_SECRET_KEY` is now required. Keys are not verified with the provider when saved. Provisional (overnight), confirm with owner |
| Web: layout | Follows the approved mockup in [mockups/layout.html](mockups/layout.html). Controls for features that are not built yet stay visible but disabled, so the layout does not shift as they land |
| Web: watchlist storage | Watchlist (with `###` section rows), active symbol, timeframe and theme live in `localStorage` until the server has a watchlists/layouts API. Proposed in the web layout PR, confirm with owner |
| Web: range buttons | `1D`→1m, `5D`→5m, `1M`→1h, `3M`/`6M`→4h, `YTD`/`1Y`→D, `5Y`/`All`→W; the chart shows that period from now (UTC), `All` fits everything loaded. Every range fits one history request (≤ 2000 bars). Provisional, confirm with owner |
| Web: chart engine loading | `pnpm wasm` builds `candela-wasm` into the git-ignored `apps/web/src/wasm-pkg/`; the app finds it through `import.meta.glob`, so CI and `pnpm build` work without Rust and the chart shows a hint when the engine is missing. Release builds must run `pnpm wasm` first. Proposed in the web layout PR, confirm with owner |
| Chart: indicator panes | Non-overlay indicators get their own pane below the price pane, default height weight 0.3 (price pane 1.0), minimum 32 px, separators draggable; `location.abovebar/belowbar` in a sub-pane draws at the pane's top/bottom. Provisional (overnight), confirm with owner |
| Chart: `na` in plots | `plot.style_line`, `style_stepline` and `style_area` bridge `na` gaps (as Pine draws them); the `*br` styles break; an `na` colour hides that segment. Fills are drawn before lines; `hline` defaults to dashed. Provisional (overnight), confirm with owner |
| Chart: history paging | The chart asks for older bars (`take_history_request` / `wantsHistoryBefore`) when the view is within 50 bars of the first bar, one request at a time; an empty page ends the history. Indicators recompute fully after a prepend. Provisional (overnight), confirm with owner |
| Chart: drawings | Drawings belong to a symbol, shared across timeframes and layouts; the host loads them with `setDrawings` when the symbol changes. They live on the price pane only (indicator panes later). Points are `(time ms, price)` snapped to bar open times; past the last bar they extrapolate with the last bar interval (session gaps such as weekends shift future points). Fib levels on a linear price scale, level 1 at the first point and 0 at the second, defaults 0/0.236/0.382/0.5/0.618/0.786/1 in the drawing's colour. Default colours are the theme accent (stored as absent, so drawings follow the theme). Locked drawings can be selected but not moved or deleted with the keyboard. `Shift`+click on empty space measures; `Shift` while dragging a drawing keeps the move on one axis; holding `Mod` toggles the magnet (weak = within 24 px). Touch: tap-tap or drag to create, tap selects, a selected drawing drags directly, an unselected one after a long press. Only user changes are reported (`takeDrawingChanges`), never API calls. Provisional, confirm with owner |
| Wasm: drawings API | One JSON object per drawing (`{version, id, kind, points, style, locked, visible}`, kinds in `snake_case`), stored as-is by hosts and later by the server; a missing `version` means 1, a newer one is refused. `setDrawings` skips and reports invalid entries instead of failing; `updateDrawing` takes a JSON merge patch (RFC 7386); generated ids are `<prefix><n>` with a host-set prefix. Contract in `crates/AGENTS.md`. Provisional, confirm with owner |
| Wasm: Pine API shape | Results are plain JS objects built from JSON; text positions are UTF-16 offsets (plus raw byte offsets); inputs are passed as JSON keyed by input id; script errors are returned as values, only malformed host JSON throws. Contract in `crates/AGENTS.md`. Provisional (overnight), confirm with owner |
| Chart: trading lines | Lines are host state: the chart draws what `setTradingLines` sets and reports user actions as events (`move`, `cancel`, `createBracket`); it never changes the account itself, and the next set wins (an unconfirmed move snaps back). Label block at the left of the price pane: type text in the line colour (default LONG/SHORT, BUY/SELL, TP, SL; `label` overrides), quantity, P&L for positions (2 decimals), "×" when cancellable; price label on the axis above the last price. Colours: buy `accent`, sell `down`, take profit `up`, stop loss `down`, P&L `up`/`down`; pending orders dashed, positions solid. Positions never move: `draggable` on a position means "drag out a TP/SL" (long: up = TP; short: up = SL); `cancel` on a position means close it. Snapping: `setTickSize`, else `syminfo.mintick`, else the price precision. Routing: active drawing tool / drawing in progress / `Shift` > trading lines > drawings > pan; touch: "×" and labels direct with 44 px targets, bare lines after a long press. Lines are not hidden by "hide all drawings" and do not extend the auto-scale. Provisional, confirm with owner |
| Chart: trade markers | Strategy fills as arrows below (buy) / above (sell) the bar with label and signed quantity, collapsed to arrows below 6 px bar spacing or when labels would overlap; buy `accent`, sell `down`. Dashed entry→exit lines (FIFO pairing, on by default) coloured by profit. Hidden with "hide all drawings". `tradeMarkersFromFills` maps report fills: entry when the fill grows or reverses the position, else exit; label = comment, else order id. Provisional, confirm with owner |
| Paper: OCO, brackets, TIF | An OCO fill reduces the other legs by the filled quantity (cancelled at zero). Bracket legs are reduce-only, grow with partial entry fills and stay when the entry is cancelled; reduce-only orders are cancelled once they can no longer reduce. Day orders expire when the host calls `expire_day_orders` at session end. Partial fills are opt-in via a fraction of bar/tick volume. Provisional (overnight), confirm with owner |
| Server: paper accounts | The engine's event log in PostgreSQL is the only source of truth (no snapshots yet); every account is loaded into memory at startup and rebuilt with `Engine::restore`; one server process per database. At most 20 accounts per user, names unique per user (case-insensitive), currency 1–10 characters `A-Z0-9`. Fills come from the trades of the gateway stream the user would see (own Alpaca keys or the Yahoo fallback); last prices are not stored, so after a restart positions are valued at their average price until the next trade. Contract multiplier 1 (the gateway has none yet). Provisional (overnight), confirm with owner |
| Server: day orders | A day order expires at the end of the first regular session of its instrument that ends after it was placed (placed while closed: valid for the next session); 24×7 instruments expire at midnight in the instrument's timezone; checked every 15 s. Provisional (overnight), confirm with owner |
| Server: paper real-time | Opt-in per account on the market WebSocket (`account_subscribe`); the server pushes the new events (`account_events`) and then the full account state (`account`); price moves alone push the state at most once per second. Provisional (overnight), confirm with owner |
| Server: journal | Entries: title (required), Markdown notes, symbol, side `long`/`short`, tags (lower-cased), 1–5 rating, one setup label, mistake labels, optional paper account + fill ids (validated; symbol/side default to the first fill's). `PUT` replaces an entry; list is newest first with `limit`/`offset` and a `total`; deleting a paper account keeps its entries but clears the account and fill references. Attachments: see "Server: journal attachments". Provisional (overnight), confirm with owner |
| Pine: strategy fills | Orders placed on a bar fill from the next bar (market at its open; at the same close with `process_orders_on_close`), along `candela-paper`'s intrabar path; every fill is a market order executed by a paper `Engine` at the chosen price; leverage = `100 / margin_long|short`; a margin call closes the whole position (exit id `"Margin call"`). Provisional (overnight), confirm with owner |
| Pine: strategy orders | `strategy.exit` applies once per (exit id, trade), legs active on the entry's bar, `qty`/`qty_percent` reserved in creation order; `strategy.close` closes by entry id oldest first for both `close_entries_rule` values; `strategy.order` and reversals reduce FIFO. Computed sizes (`cash`, `percent_of_equity`) use the placing bar's close and are rounded down to a quantity step (1 for stocks/funds/DRs/indices/futures, `1e-8` otherwise, host-overridable `qtyStep`). Provisional (overnight), confirm with owner |
| Pine: strategy report | Sharpe/Sortino from calendar-month (UTC) equity returns with `risk_free_rate / 12`, population stdev, `null` under two months; drawdown/run-up on the close-equity curve; buy & hold from the first bar's close; losses positive; undefined metrics `null`. Wasm: `runStrategy(source, inputsJson, flatBars, contextJson, propsJson?)` returns `{ok, report}`; built-in strategies are listed by `listBuiltinIndicators` with category `"Strategies"`. Provisional (overnight), confirm with owner |
| Server: journal attachments | Images only (PNG, JPEG, WebP, GIF; detected from the bytes, SVG refused), one file per upload. Limits: `CANDELA_ATTACHMENT_MAX_SIZE` per file (default 10 MiB), `CANDELA_ATTACHMENT_QUOTA` per user (default 1 GiB), 20 per entry. Files live in `$CANDELA_DATA_DIR/attachments/<uuid>` (default `./data`; `/var/lib/candela/data` in the container); deleting an entry deletes its files; an hourly sweep (also at startup) removes files without a row once they are an hour old. Downloads need the bearer token (no signed URLs), are `inline` by default (`?download=true` for `attachment`) and cacheable privately forever (`ETag` = SHA-256). No thumbnails. Provisional, confirm with owner |
| Server: drawings | One document per (user, symbol): the price-pane drawings as a JSONB array of candela-wasm drawing objects, checked structurally (id, version, kind, point counts for known kinds; newer versions and unknown kinds kept as sent). Every write needs `If-Match` with the base version and bumps it by one; a stale one is `412 version_conflict`, a missing one `428 precondition_required`; `DELETE` clears but keeps counting versions. Limits: 1000 drawings and 512 KiB per symbol, 2000 symbols per user. WebSocket `drawings_subscribe` → `drawings_changed {symbol, version, count}` after every write. Clients merge conflicts per drawing id (three-way; both changed → the saving device wins); legacy `localStorage` drawings go to the first account that signs in. Contract in [api-drawings.md](api-drawings.md). Provisional, confirm with owner |
| Web: drawings | Left toolbar with flyout groups (lines, fib, shapes, text, measure), magnet (weak/strong), stay in drawing mode, lock/hide/remove all; a floating style bar for the selected drawing (colour, width, line style, extend, font size, lock, delete); phones get a drawing-tools sheet and the style bar at the bottom. Stored per symbol in `localStorage` (`candela.drawings.v1`: `{version: 1, symbols: {SYMBOL: [drawing JSON]}}`; entries the engine skipped are kept as-is; a newer `version` makes drawings read-only); toolbar state in `candela.drawing-tools.v1`. Provisional, confirm with owner |
| Web: paper trading | Bottom panel tab "Paper Trading" (account bar, Positions / Orders / History / Account summary) and an order ticket in the right panel (`Shift+B` / `Shift+S`, rail button); phones: Trade tab with the ticket as a bottom sheet. The selected account is remembered in `candela.paper.v1` and followed live over the market WebSocket. Decimals stay strings end to end (formatted without floats); estimates (cost, margin, commission) are approximate and computed client-side from the account config. Provisional, confirm with owner |
| Web: journal | Desktop: bottom panel tab "Journal" (filters on top, list left, entry right) and the book button on the rail; phones: More → Journal (list → entry → full-screen editor). Notes are Markdown rendered by our own small renderer (headings, emphasis, code, lists, quotes, links http/https/mailto only; all HTML escaped). "Add to journal" on a fill prefills title, symbol, account, the fill and the side of the *trade* (selling out of a long = long), because the server default copies the fill's buy/sell. No attachments UI yet. Provisional, confirm with owner |
