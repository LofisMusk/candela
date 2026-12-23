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
- [x] `apps/web`: login/register/reset screens (passkeys added in M3)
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
- [x] Drawings: server sync
  - [x] `server`: per-symbol drawings with versions (`If-Match`), WebSocket `drawings_changed`; client contract and `localStorage` migration in [api-drawings.md](api-drawings.md)
  - [x] `apps/web`: sync drawings with the server and migrate `candela.drawings.v1`
- [x] `chart`: order/position lines (drag to move with tick snapping, cancel "×", TP/SL dragged out of a position, events with take semantics) and strategy trade markers with entry–exit lines; `candela-wasm` trading API
- [x] `apps/web`: paper trading (accounts, order ticket, positions/orders/history/summary with live updates; phone Trade tab)
- [x] `apps/web`: journal (list with filters, Markdown editor with preview, linked fills, "Add to journal" from a fill; phones under More)
- [x] `apps/web`: strategy tester, on-chart order/position lines and trade markers, journal attachments UI (tested in Chrome desktop and mobile emulation against a local server; the defaults listed in [apps/web/AGENTS.md](../apps/web/AGENTS.md#status) are provisional)

### M3: Alerts and push
- [x] Price alerts, Pine `alertcondition()` / `alert()` on the server
  - [x] `server`: alerts engine (price conditions, Pine alertcondition/alert(), per-alert frequency, expiry, channels), trigger log, REST + WebSocket notices; client contract in [api-alerts.md](api-alerts.md)
  - [x] `apps/web`: create alerts from the chart, Pine alerts, alert list and log (tested in Chrome desktop and mobile emulation against a local server with live Binance data; the chart-crate gaps and the remaining provisional defaults are listed in [apps/web/AGENTS.md](../apps/web/AGENTS.md#status))
- [x] Push: ntfy, UnifiedPush, **Web Push to the PWA** (VAPID; shares encryption code with UnifiedPush), opt-in email
  - [x] `server`: channels, subscriptions, VAPID keys, `Notifier` (retries, expired-subscription cleanup, per-user rate limit), test notification; client contract in [api-notifications.md](api-notifications.md)
  - [x] `apps/web`: notification settings, Web Push subscribe, service worker `push`/`notificationclick` (settings, ntfy QR and test report verified in Chrome against a local server; real Web Push delivery not yet tested on a device, see [apps/web/AGENTS.md](../apps/web/AGENTS.md#status))
- [ ] Passkeys: server, web, then native flows
  - [x] `server`: register/list/rename/delete passkeys, sign-in (usernameless and by username/email), passwordless sign-up; client contract in [api-auth.md](api-auth.md#passkeys)
  - [x] `apps/web`: passkey sign-in (incl. conditional UI), passwordless sign-up, passkey management in settings (ceremonies verified against a local server with a software authenticator; not yet with Touch ID / Face ID or a phone)
  - [ ] Native flows: server-hosted sign-in page + `candela://auth?code=…` exchange with PKCE, then the apps
    - [x] `server`: `GET /api/v1/auth/native/passkey` page, `POST /api/v1/auth/native/token` exchange (client contract in [api-auth.md](api-auth.md#native-apps), notes in [server/AGENTS.md](../server/AGENTS.md#passkey-notes))
    - [ ] apps: open the page in the platform's web-auth session and exchange the code (each native app's workstream, when it exists)

### M3.5: Pine compatibility
Community indicators run natively (no translation step for the user); coverage per built-in in [pine-coverage.md](pine-coverage.md).
- [x] Drawing objects: `line`, `label`, `box`, `table`, `polyline`, `linefill`, `chart.point`
- [x] Collections and types: arrays, matrices, maps, user-defined types, methods, enums
- [x] Built-in gaps + coverage matrix ([pine-coverage.md](pine-coverage.md)): time/date functions, `timestamp`, timezones, `str.format`/`format_time`/`match`, `display.*` flags, `chart.*`, `session.*`, `barstate.*`, more `syminfo.*`, `ta.*` and inputs, `log.*`, precise errors for everything not done
- [x] v4/v5 → v6 auto-upgrade on load ("Show upgraded code" in the web editor), plus a compatibility corpus (`crates/pine/tests/compat/`)
- [ ] Wave 2
  - [x] `request.security` / `request.security_lower_tf` (other symbols and timeframes) and `ticker.*`
  - [ ] `request.financial` / `economic` / `earnings` / `dividends` / `splits` / `quandl`: a clear "no data source" compile error (done); real data only if a source is added later
  - [x] Libraries: `library()`, `import`, `export`; scripts stored on the server and synced across devices
  - [x] Realtime semantics on the web chart and in server alerts: `barstate.*` on every kind of update, `varip` (also collections, UDT fields, drawing objects), strategy `calc_on_every_tick`, closes and gaps on the live feed ([pine.md](pine.md#realtime)); `calc_on_order_fills` stays unsupported

### M3.6: Everyday comfort in the web app (owner's list, Dec 2026)
- [x] Wheel zoom that keeps the right edge, price axis drag, go to date, timeframe changes that keep the time, volume that can be hidden or removed
- [x] Context menus, watchlist items that can be removed, clearer sidebar icons
- [x] Chart types (15, with Heikin Ashi, Renko, line break, Kagi and point & figure), colours of candles and background, gradient `fill()`
- [x] Drawings: 54 kinds in 7 toolbar groups (lines, fib and gann, shapes, text, patterns, positions, measure), zoom to a box and back
- [x] Symbol logos; client contract in [api-market.md](api-market.md#logos)
- [x] Pine: every `strategy.*` and `ticker.*` function, `ta.pivot_point_levels`, series lengths, dynamic and nested `request.*`
- [x] Published indicators and strategies with a Community list; client contract in [api-scripts.md](api-scripts.md#community-scripts)
- [x] Import of watchlists, paper trading history and Pine scripts from files; client contract in [api-paper.md](api-paper.md)
- [x] Compare symbols, bar replay, indicator templates ([api-templates.md](api-templates.md)), chart screenshots
- [x] Event calendar ([api-calendar.md](api-calendar.md)); the user's own Alpaca and Finnhub keys under Settings → Data providers
- [x] Undo and redo (drawings and indicators), notifications panel, help: the last disabled buttons
- [x] Watchlist sections on phones

Checked in Chromium against a mock server, not on physical phones, in Safari or in Firefox.

### M4: Native apps (can start after M1's API stabilises; can run in parallel)
- [ ] `ffi` + `client` crates exposed to Swift/Kotlin/C#
- [ ] `apps/apple` (iOS + macOS)
- [ ] `apps/android` (+ UnifiedPush, self-update)
- [ ] `apps/windows` (+ self-update)
- [ ] `apps/linux` (+ Flatpak/AppImage)

### M5: Polish
- [ ] Multi-chart layouts
- [ ] Pine: order-fill alerts of strategies, `calc_on_order_fills`, currency conversion, bar magnifier, extended sessions
- [ ] Simulated trading in a bar replay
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
| Hosting | The owner's server at https://candelatrade.online is the main one, with web app and API on one origin. The GitHub Pages copy of the web app is a fallback that talks to it (owner, Dec 2026). Details: [self-hosting.md](self-hosting.md#web-app-on-github-pages) |
| Registry | GHCR (`ghcr.io/lofismusk/candela-server`) |
| Apple signing | None for now (no paid developer account); unsigned builds |
| Pine scripts storage | Per user on the server, synced like drawings (versions, `If-Match`, tombstones, client-chosen ids); the web app moves `candela.pine.v1` scripts there on first sign-in ([api-scripts.md](api-scripts.md)) |
| Pine libraries | Versioned: publishing makes `<user>/<Lib>/<n+1>`, old versions stay importable and never change. The library name is the `library()` title. Importable: own libraries plus libraries another user of the server marked **published** (one flag per library, all versions) |
| Pine alerts with imports | Library sources are resolved when the alert is saved and stored with it; unpublishing later does not break the alert |
| Repo language | English; owner communication in Polish |
| Commit attribution | No AI co-author trailers |
| M1 scope | Web app for desktop **and** phones (installable PWA) before native apps |
| Web UI framework | SolidJS + TypeScript + Vite (was open decision #1) |
| PWA push | Web Push to the installed PWA (works on iOS 16.4+ without an Apple Developer account); ntfy stays available everywhere |
| Alert trigger frequency | Chosen per alert: only once, once per bar, once per bar close, or at most once per minute (owner, Dec 2026) |
| Alert defaults | A new alert triggers once, its expiry (when set) is 30 days ahead, and it notifies on every push channel and email (`ntfy`, `web_push`, `unified_push`, `email`; channels the user has not set up are skipped); "×" on an alert's chart line pauses it rather than deleting it (owner, Dec 2026) |
| Alert limits | No per-user limit on the number of alerts (owner, Dec 2026); deliveries are rate-limited per user (30 burst, then 1 per 6 s) to stop floods |
| Email notifications | An opt-in channel per user, off by default; never an automatic fallback for other channels (owner, Dec 2026) |
| Push transport | ntfy (per-user secret topic, rotatable), Web Push and UnifiedPush (RFC 8291 + VAPID, one implementation on RustCrypto); VAPID keys from env or generated once and stored encrypted; endpoints must be public https (SSRF guard), the configured ntfy host exempt. Provisional, confirm with owner |
| Registration | Open by default (`CANDELA_REGISTRATION=open`) with email verification; `closed` disables sign-up. No invite mode and no admin role for now (owner, Dec 2026) (was open decision #3); the only admin concept is `CANDELA_ADMINS`, below |
| Databento history | CME futures (`GLBX.MDP3`) and US stocks/ETFs (`EQUS.MINI`, configurable) through **one server-wide key** (`CANDELA_DATABENTO_API_KEY`), a deliberate exception to per-user keys; usable by everyone, capped by `CANDELA_DATABENTO_MONTHLY_BUDGET_USD` (default 10) with a free cost check before every purchase and the spend recorded per request. Only `ohlcv-1m` is bought and cached; every timeframe is resampled with the instrument's sessions. Crypto stays on Binance/Coinbase; Databento live data is out of scope (recent bars and live from Yahoo). No key = off (owner, Dec 2026). Details: [data-providers.md](data-providers.md#databento-server-wide-history) |
| Databento lookback cap | Per request at most 14 days (≤ 5m), 62 days (≤ 30m), 400 days (other intraday), 2 years (daily), 4 years (weekly/monthly) before `to`; older bars with the next page. Provisional (implementer's choice, Dec 2026): confirm with the owner |
| Exchange symbols | Futures and US stocks are picked as one symbol per market, `CME:NQ1!` (front month; `NQ2!` the next) and `NASDAQ:AAPL`: recent bars and live data from Yahoo (or the user's Alpaca for stocks), older bars from Databento where that history ends. Provider symbols (`YAHOO:NQ=F`, `DATABENTO:NQ.c.0`) stay and are listed below them in search (owner, Dec 2026). Details: [data-providers.md](data-providers.md#exchange-symbols-one-symbol-per-market) |
| Server admins | `CANDELA_ADMINS`: comma-separated usernames that may read server-wide data (today only the Databento spend). No admin role in the database and no admin UI beyond that line (Dec 2026) |
| Passwordless accounts | Passkeys may be the only credential: sign-up with email + username + a passkey and no password is allowed; recovery via email (the reset-password link sets a password). The last sign-in method of an account cannot be deleted (owner, Dec 2026) |
| Server: passkeys | Ceremony state in server memory (5.5 min, single-use; lost on restart); passkeys ask for a discoverable credential (`residentKey: preferred`) and require user verification; sign-in by username/email answers unknown accounts with stable decoy credential IDs; passkeys are disabled (`503 passkeys_unavailable`) when `CANDELA_PUBLIC_URL`'s host cannot be an RP ID (IP address). Provisional, confirm with owner |
| Web: Settings | A page per section at `/settings/:section` (Account, Security, Notifications, Data providers, Import), drawn over the shell so the chart stays mounted; desktop: section list on the left; phones: More → grouped list → one screen per section. Passwords are set or changed through the reset email (no change-password endpoint). Provisional, confirm with owner |
| Auth tokens | Access JWT (HS256) 15 min; opaque rotating refresh token 30 days, extended on each refresh; replaying a rotated refresh token revokes the session. Login is refused until the email is verified |
| v1 data providers | Binance (spot + USDⓈ-M futures), Alpaca (free plan, IEX) and Yahoo (best-effort fallback); Coinbase, Twelve Data later (was open decision #5). Finnhub is used for company earnings only |
| Journal attachments | Stored on a local disk volume only (a directory mounted into the server container, backed up with the database); no S3-compatible storage for now (owner, Dec 2026) (was open decision #4) |
| GitHub Actions versions | Keep the versions currently pinned in the workflows; Dependabot bump PRs were declined by the owner |
| Pine: numeric semantics | `int / int` always yields `float` (v6 manual); division or `%` by zero yields `na`; comparisons with `na` are `false`; `bool` is never `na`. Provisional (overnight), confirm with owner |
| Pine: qualifiers | Variables reassigned with `:=` anywhere are `series`; windowed `ta.*` functions take series lengths ([pine.md](pine.md)). Provisional (overnight), confirm with owner |
| Pine: local history | Series inside a function or local block only advance on bars where that code ran (Pine's documented behaviour for functions, applied to blocks too). Provisional (overnight), confirm with owner |
| Pine: loops | `for i = a to b by s`: `s` is a magnitude, direction comes from `a`/`b`, `b` is re-evaluated each iteration; `for…in` iterates tuples until arrays land. Provisional (overnight), confirm with owner |
| Pine: limits | Defaults: 100 000 iterations per loop, 5 000 000 evaluation steps per bar, 500 ms per bar when the host sets a clock, `max_bars_back` 5000. Provisional (overnight), confirm with owner |
| Pine: inputs and colours | Host input values are keyed by input index in source order; named colours use the public reference palette (`color.red` = `#FF5252`, …); `ta.vwap` anchors at the UTC day. Provisional (overnight), confirm with owner |
| Pine compatibility | Run TradingView-style community scripts natively, with full v6 compatibility as the goal; Pine v4 and v5 scripts are upgraded to v6 automatically on load (source-to-source, errors mapped to the original lines), v3 and older are refused (owner, Dec 2026) |
| Pine `request.*` scope | `request.security` / `security_lower_tf` for any symbol and timeframe come in M3.5 wave 2; `request.financial`, `economic`, `earnings`, `dividends`, `splits`, `quandl` (and `currency_rate`, `seed`, `footprint`) are a compile error saying Candela has no data source for them, and fundamental `syminfo.*` variables are `na` (owner, Dec 2026) |
| Pine: `display.*` | Integer bit flags (`none` 0, `pane` 1, `data_window` 2, `status_line` 4, `price_scale` 8, `pine_screener` 16, `all` 31) so `display.all - display.status_line` works; the chart honours `pane`, `data_window`, `status_line` and `price_scale`. Provisional, confirm with owner |
| Chart text rendering | glyphon with an embedded proportional font, Inter Regular (OFL 1.1, `crates/chart/fonts/`), instead of the system UI font, so the web (where wasm has no system fonts) and native look the same. Digits use OpenType tabular figures (`tnum`) so prices line up; the model measures labels with the font's real advance widths (`ttf-parser`). Owner rejected the earlier monospace font (Hack) |
| Chart defaults | Bar spacing 6 px, right offset 5 bars, price margins 10% top / 20% bottom, volume overlay in the bottom 20%, price axis at least 56 px; axis and crosshair times in UTC until exchange time zones are wired in. Provisional (overnight), confirm with owner |
| Chart wheel zoom | The bar at the right edge stays and history stretches or shrinks to its left, also when scrolled back; `Ctrl`/`Cmd` + wheel zooms around the cursor (owner, Dec 2026) |
| Changing the timeframe | Keeps the time at the right edge instead of jumping to the latest bar; when the latest bar is on screen the view keeps following it (owner, Dec 2026) |
| TradingView import | Files only: watchlist `.txt`, paper trading history CSV and many `.pine` files at once. No account linking, no drawings (owner, Dec 2026) |
| Published indicators | Always open source: everyone on the server can add one, read its code and copy it (owner, Dec 2026) |
| Symbol logos | Fetched and cached by the server, so browsers never contact a third party; a letter stands in for a missing logo; no TradingView logos (owner, Dec 2026) |
| Event calendar | Economic releases and central bank dates from the official calendars (Federal Reserve, BEA, BLS, Eurostat, ECB), company earnings from Finnhub with each user's own free key, never shared between users. No forecasts or results for economic releases: no free source allows them (owner, Dec 2026). The BLS, FOMC and ECB dates are lists in the repository and need a yearly update. Sources and terms: [data-providers.md](data-providers.md#event-calendar) |
| Community limits | At most 100 published scripts per user; only the newest version's source is stored; deleting a script does not unpublish it. Provisional, confirm with owner |
| Position drawings | Long and short positions only draw: quantity = risk / distance to the stop, without commission or leverage, for an account of 10 000 and 1 % risk until changed. They never place orders. Provisional, confirm with owner |
| Inside pitchfork | Our own definition: from the middle of B–C, parallel to the line from the middle of A–B to C. Provisional, confirm with owner |
| Compare | At most 8 symbols, matched by time; while a market is closed its last close carries on. Provisional, confirm with owner |
| Bar replay | A bar exists once it has closed by the replay clock, for the chart, indicators, requested and compared symbols alike. Orders and alerts stay on the live market, so the ticket is blocked, and live prices of the symbols on the chart are hidden. A replay ends with a page reload. Provisional, confirm with owner |
| Indicator templates | Stored per account: at most 100 templates with 100 indicators each. Provisional, confirm with owner |
| Screenshots | Made in the browser and never uploaded. Provisional, confirm with owner |
| Undo: scope | One history per browser tab for drawings and chart indicators, in the order things happened; 100 steps, gone after a reload or sign-out. Steps on drawings belong to their symbol: they wait while another symbol is shown; indicator steps are always there. Not covered: compared symbols, chart look, scales, watchlist, alerts, paper orders. Provisional, confirm with owner |
| Undo: one step | A drag, a new note with its text, a visit to the indicator settings, applying a template, "Remove all", "Lock all" and "Hide all" are one step each. Provisional, confirm with owner |
| Undo: other devices | Undo takes back only what is still as the step left it. A drawing changed or deleted on another device meanwhile stays that way, and steps with nothing left to do are skipped with a notice. When an undo and a remote change meet in the sync, the remote change wins ([api-drawings.md](api-drawings.md)). Provisional, confirm with owner |
| Notifications panel | Lists the alert log (all triggers, the alert's own Log tab adds the deliveries). "New" is counted per device, since the server keeps no read state; on a new device everything counts as read. Opening the panel reads all. Provisional, confirm with owner |
| Watchlist on phones | Edit mode: a tap on a symbol or section opens a sheet (move up or down, move to a section, rename, add, remove) instead of drag and drop. Provisional, confirm with owner |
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
| Web: layout | Follows the approved mockup in [mockups/layout.html](mockups/layout.html). Controls for features that were not built yet stayed visible but disabled until they landed; none is left |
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
| Web: drawings | Left toolbar with flyout groups (lines, fib, shapes, text, measure), magnet (weak/strong), stay in drawing mode, lock/hide/remove all; a floating style bar for the selected drawing (colour, width, line style, extend, font size, lock, delete); phones get a drawing-tools sheet and the style bar at the bottom. Synced with the server per symbol ([api-drawings.md](api-drawings.md) "Client sync": debounced `PUT` with `If-Match` about 1 s after a change, three-way merge on `412`, refresh on `drawings_changed`/`drawings_lagged`, on reconnect and when the app comes back to the foreground). Each tab is its own client; the offline cache is `candela.drawings.cache.v1.<userId>` (base, base version and local copy per symbol; entries the engine skipped are kept as-is). The legacy `candela.drawings.v1` store is imported once into the first account that signs in and renamed to `candela.drawings.v1.migrated`; drawings the server refuses during that import are kept in the cache, unshown. Sync state shows over the chart only on errors ("Drawings not synced: …"). Toolbar state in `candela.drawing-tools.v1`. Provisional, confirm with owner |
| Web: paper trading | Bottom panel tab "Paper Trading" (account bar, Positions / Orders / History / Account summary) and an order ticket in the right panel (`Shift+B` / `Shift+S`, rail button); phones: Trade tab with the ticket as a bottom sheet. The selected account is remembered in `candela.paper.v1` and followed live over the market WebSocket. Decimals stay strings end to end (formatted without floats); estimates (cost, margin, commission) are approximate and computed client-side from the account config. Provisional, confirm with owner |
| Web: journal | Desktop: bottom panel tab "Journal" (filters on top, list left, entry right) and the book button on the rail; phones: More → Journal (list → entry → full-screen editor). Notes are Markdown rendered by our own small renderer (headings, emphasis, code, lists, quotes, links http/https/mailto only; all HTML escaped). "Add to journal" on a fill prefills title, symbol, account, the fill and the side of the *trade* (selling out of a long = long), because the server default copies the fill's buy/sell. No attachments UI yet. Provisional, confirm with owner |
