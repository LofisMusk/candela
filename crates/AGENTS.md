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

**Status:** the whole priority list is implemented (batch `fn(&[f64], ..) -> Vec<f64>` plus an incremental struct per function, 44 exact-value tests, compiles for `wasm32-unknown-unknown`). Design:
- Every state implements `Indicator`: `update(x)` commits a confirmed bar, `peek(x)` evaluates the unconfirmed realtime bar without committing (default = clone + update), `step(x, confirmed)` picks one. Batch functions just run the same state over slices.
- Multi-series inputs are tuples: `(src, high, low)` for `stoch`/`Stoch`, `(high, low, close)` for `tr/atr/wpr/dmi/supertrend/sar`, `(src, volume)` for `vwma/mfi/obv`, `(src, high, low, close)` for `kc`.
- `na` = `NaN`. Windowed averages and deviations (`sma`, `wma`, `hma`, `vwma`, `stdev`, `bb`, `median`, `cci`, `mfi`, …) use the last `len` valid values; `highest`/`lowest`, `stoch`, `wpr`, `rising`, `falling` skip `NaN` in the window; `alma`, `linreg`, `swma`, `change`, `mom`, `roc`, `percentrank` are `NaN` while the window holds one; recursive ones (`ema`, `rma`, `cum`, `rsi`, ...) return `NaN` for a `NaN` input and keep their state. Length `0` is clamped to `1` (the Pine front-end must reject it).
- Choices where Pine's docs are ambiguous (revisit when Pine golden tests exist): `ema` is seeded with the SMA of the first `len` valid values (not the first source value); `pivothigh/low` treat the first bar of a tie as the pivot; `highestbars/lowestbars` prefer the most recent bar on ties; `rising/falling` compare against each of the previous `len` values; `tsi` returns the ratio in `[-1, 1]`; `dmi` has no `fixnan`; `supertrend` direction is `NaN` in warm-up; `sar` follows the pseudo-code from Pine's reference (hand-checked, not verified against another implementation).
- `charttypes`: Heikin Ashi, Renko, line break, Kagi and point & figure bars (`Builder::push` with confirmed bars, `Builder::unfinished` for the bar in progress). The only implementation: `candela-pine` uses it for `ticker.*`, `candela-chart` for its chart types. Rules: [docs/pine.md](../docs/pine.md#renko-line-break-kagi-and-point--figure).
- Not implemented (not on the list): `vwap` standard-deviation bands, `ta.sar` bar-index quirks beyond the reference algorithm.

## candela-client
The API client of every native app: REST and WebSocket on tokio, reqwest and tokio-tungstenite. GTK uses it directly, the other apps through `ffi`. It mirrors the server API (`docs/api-*.md`): when the server API changes, update the client in the same PR or the next one. The web app has its own in TypeScript (`apps/web/src/api`, `apps/web/src/market/stream.ts`); both should behave the same.

**Shape.** One `Client` per server and user; clones share everything. Public types are owned, without lifetimes or generics. Every call is `async` and returns `Result<_, Error>`; events come from objects with `async fn next(&self) -> Option<Event>` (`None` = over), and dropping the object unsubscribes. The futures run on any executor: the work happens on the Tokio runtime `Client::new` is called in, else on one the crate starts. Dropping a future cancels its request.

| Area | API |
|---|---|
| Server | `ServerUrl::parse` (what people type; https, or http for localhost only), `Client::server_info` (is this a Candela server?) |
| Session | `sign_in`, `resume` (at every start), `sign_out`, `current_user`, `me`, `session_events` (`SignedIn`, `SignedOut { expired }`, `NotSaved`), `shut_down` (before quitting; waits at most 2 s for a token refresh under way, so the store has the new token) |
| Accounts | `register`, `resend_verification`, `forgot_password`; the links in the emails open the web app |
| Passkeys | `passkeys_available`, `begin_passkey_sign_in` → open `PasskeySignIn::url` → `finish_passkey_sign_in` with the `candela://auth?…` redirect (`UnexpectedCallback`: not ours, keep waiting) |
| Market | `bars`, `search_symbols`, `resolve_symbol`, `logo` (an image, an Elbstream address with conditions, or none), `providers`, `provider_credentials`, `save_provider_key`, `delete_provider_key` |
| Live | `stream().subscribe(symbol, timeframe)` → `MarketSubscription`; `stream().state_events()`; `stream().wake()` |
| Drawings | `drawings()` → `Drawings::open(symbol)` → `SymbolDrawings` (`drawings`, `edit`, `status`, `next`); `flush` |
| Scripts | `scripts()` → `Scripts` (`list`, `get`, `create`, `update`, `delete`, `status`, `events`, `flush`): all of the user's scripts, on the device |
| Watchlist, layout | `workspace()` → `Workspace::watchlist` (typed entries) and `::layout` (the JSON document), used like `SymbolDrawings` |
| Libraries, community | `publish_library`, `libraries`, `library`, `set_library_published`, `library_version`, `resolve_libraries`; `publish_script`, `script_publication`, `unpublish_script`, `community_scripts`, `community_script` |
| Templates | `indicator_templates`, `drawing_templates` and `create_`/`update_`/`delete_` of both, with the version the app has |
| Paper trading | `paper_accounts`, `create_`/`update_`/`reset_`/`delete_paper_account`, `deposit`, `withdraw`, `place_order`, `place_oco`, `modify_order`, `cancel_order`, `close_position`, `paper_fills`, `paper_events`; live: `stream().account(id)` → `AccountEvent` |
| Journal | `journal_entries`, `create_`/`update_`/`delete_journal_entry`, `add_`/`delete_journal_attachment`, `journal_attachment` (the bytes), `attachment_usage` |
| Alerts | `alerts`, `create_`/`update_`/`pause_`/`resume_`/`delete_alert`, `alert_triggers`, `alert_log`; live: `stream().alerts()` → `AlertEvent` |
| Notifications | `notification_settings`, `update_notification_settings`, `renew_ntfy_topic`, `push_public_key`, `push_subscriptions`, `register_push`, `unregister_push`, `test_notification` |
| Calendar, imports | `calendar`; `read_watchlist_file`, `preview_paper_import`, `import_paper_history` |

Orders, positions, events and account settings are the types of `candela-paper` (`candela_client::candela_paper`), money is `Decimal`. Values this version does not know become `Other` where the API may grow (alert conditions, channels, …); they are never sent back.

What an app has to do:

- **Implement `TokenStore`** with the platform's secret storage. The methods may block; they run on a thread for blocking work. `save` must be durable when it returns, and only one process may use a stored session (make the app single-instance): the server ends a session when it sees a used refresh token again (after the 30 s in which the client repeats a lost answer).
- **Tell errors apart** by variant and `ErrorCode`, show `Error::user_message()`. `NotSignedIn` = sign-in screen; `is_transient()` = keep what is on screen and try again. `resume` failing with a transient error is "offline", not "signed out".
- **Reload on `MarketEvent::Lagged`** (after a reconnect, or when the listener was too slow): the latest bars from `bars`. `AccountEvent::Reload` and `AlertEvent::Reload` mean the same for fills and alerts.
- **Give `ClientConfig::data_dir`** the app's folder for data, not one for caches: changes made offline wait there. `None` keeps documents in memory only.
- **Documents (drawings, scripts, watchlist, layout): read, show, `edit`.** `edit` gets the whole new content and saves by itself about a second later. On `DocumentEvent::Changed` read again, but not under the user's hands (a drag, an open dialog): what the user does before that is merged with the news. Show `Retrying`, `Refused` and `Newer` of `status()`. Call `flush()` before `sign_out`. The handles end with the session; get new ones after the next sign-in.
- **Layout:** change only what the user changed in the document that `layout()` returned; fields and charts the app does not know must stay.
- **Call `wake()`** when the app returns to the foreground, the computer wakes up or the network changes.

Rules inside the crate:

- `session.rs` is the only place that changes tokens. One change at a time (`State::flight`: refresh, sign-in or sign-out), each in its own task so that a caller that gives up loses no rotated token; the new refresh token is stored before the access token is handed out. A refresh without an answer is repeated once, at once when the connection breaks and after 12 s of silence, on a connection of its own; the first request goes on, up to 45 s in all, because a slow answer is still good. Never repeat later: the server allows it for 30 s after it handled the first one, then the same token ends the session. `generation` voids the answers of a session that is over. A token is asked for in the name of a session (`Session::ended()` when the work began) and refused with `NotSignedIn` once that one is over, so nothing a user started is sent, or repeated after a `401`, as the next user. Never read the current session inside the work itself. Only a problem document with `401`/`403` ends the session, not a proxy's error page.
- Secrets are `token::Secret` (redacted `Debug`); no URL or token in errors and logs. Redirects are not followed.
- `stream/actor.rs` is one task that owns the socket and all subscriptions. Topics besides prices (accounts, alerts, the documents' notices) are in `stream/topics.rs`; the server is asked again for them after every reconnect. Differences to the web app: it closes an unused socket after a minute, treats 75 s of silence as a dead connection (the server pings every 30 s), and replaces a refused token instead of trying it again.
- Listeners' queues (`events.rs`) are bounded: on overflow the data is dropped and `Lagged` queued, never the connection blocked.
- `sync/engine.rs` keeps versioned documents in step: `base` (the server's `version`) and `local` per document, a `PUT` with `If-Match` when they differ, fetch and merge on `412`, one task per busy document. A new kind of document is a `Kind`: its endpoints and its merge. The merges are the web app's: by drawing (`sync/drawings.rs`), by field with a "conflict copy" of the source (`sync/scripts.rs`), three-way JSON (`sync/merge3.rs`, where a spelled-out default such as `visible: true` does not count as a change when the other side removed the entry); keep both sides the same.
- Offline copies (`sync/store.rs`): `<data_dir>/documents/<server and user>/<kind>/<document>.json`, names hashed, written atomically. Unlike the web app, a user who starts offline sees them only once the session has resumed, since nobody knows before who it is; unsaved changes are sent then.
- Tests run against an in-process server (`src/tests/mock.rs`) that rotates refresh tokens, revokes on replay and keeps versioned documents. `tests/live.rs` is the whole way through a real server, ignored by default; its header says how to run it.

Status: everything in the table. The watchlist and the layout need a server with `/api/v1/watchlists` and `/layouts`. Not yet: a typed layout; managing passkeys (list, rename, delete); loading helpers the web app has in TypeScript (`logoLoader.ts`, `liveFeed.ts`, `history.ts`, `quotes.ts`).

## candela-ffi
UniFFI bindings over `client`, `chart`, `pine` (compile/check for the editor) and `paper` (local preview). It generates:
- Swift package → consumed by `apps/apple`
- Kotlin → consumed by `apps/android` (built with `cargo-ndk`)
- C# (via `uniffi-bindgen-cs`) → consumed by `apps/windows`
Only this crate defines `#[uniffi::export]` items; other crates stay FFI-agnostic.

**Swift (done).** `crates/ffi/scripts/build-xcframework.sh` builds the static library for iOS, the iOS Simulator and macOS and writes the Swift package `apps/apple/CandelaCore` (`CandelaFFI.xcframework` and `candela_ffi.swift`, both generated and git-ignored); `--debug` and `--sim` (simulator and macOS, arm64 only) for development. Kotlin and C# are not set up yet.

| Module | What Swift gets |
|---|---|
| `core.rs` | `checkServer`; `CandelaCore(server, dataDir, secrets)` with the session (`resume`, `signIn`, `signOut`, `register`, `forgotPassword`, `resendVerification`, `nextSessionChange`, `nextLinkState`, `wake`, `shutDown`) and the watchlist (`watchlist`, `setWatchlist`, `watchlistState`, `nextWatchlistChange`). The app implements the foreign trait `SecretStore` (Keychain). |
| `market.rs` | `searchSymbols`, `resolveSymbol`, `bars`, `logo` (`SymbolLogo`: the image, an Elbstream address or none), `watchQuote` → `QuoteStream` |
| `chart.rs` | `ChartView.newMetal(layer, …)` draws into a `CAMetalLayer`: `frame`, `resize`, pointer, wheel, pinch and key input, `show(core, symbol, timeframe)` (loads bars and follows the live stream itself), scales, indicators (`addBuiltin`, `addScript`), drawing tools, `drawingsJson`/`setDrawingsJson`, `removeDrawing`, `selectDrawing`, `setDrawingsHidden`, `takeDrawingChanges` (drawings, selection, tool), `drawingSettings(id)` (the style bar's and settings sheet's values, colours resolved against the theme), `updateDrawing(id, patchJson)` (JSON merge patch, the same rules as the web's `updateDrawing`), `cloneDrawing`, `setMagnet`, `setAngleSnap` (45° steps without `Shift`, for touch), `setStayInDrawingMode`, `setFreeTouchScroll` (a finger moves time and price freely, no auto mode; a pinch only zooms), `setConfirmLineMoves` (a moved order, TP or SL waits with ✓ and × before it is reported), chart type (`setChartType` by its JSON `type`), trading lines (`setAccountLines`: also a waiting market order at the last price, following it, and the TP/SL an unfilled entry will place, as lines that cannot be moved or cancelled; `takeTradeLineActions`), the order ticket's draft lines (`setTicketDraft` with a `TicketDraft`; `isDraftLine(id)` picks their actions out of `takeTradeLineActions`, `draftEdit(action)` turns one into a `DraftEdit` for the ticket's fields; `draft.rs`) |
| `paper.rs` | accounts, orders, fills, `watchAccount` → `AccountStream`; `lineRequest(account, action)` turns what the user did to a trading line into a request, `applyLineRequest` carries it out (the same rules as `apps/web/src/paper/lines.ts`) |
| `alerts.rs` | alerts (price conditions; script alerts are listed but made on the web), the log, `watchAlerts` → `AlertStream`, notification settings (ntfy), `testNotification` |

Rules: money crosses as decimal strings (parsed with `,` or `.`), prices as `f64`, times as UTC ms. Every stream object is `next() async -> T?` (`nil` = over) and stops when dropped. Errors are `FfiError` (`NotSignedIn`, `Offline`, `Failed { code, message, fields }`) with a message for people. Not yet: drawings, scripts, layout and journal sync, passkeys, provider keys, the Pine editor's compile/check.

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
  kind: "int" | "float" | "bool" | "string" | "color" | "source" | "timeframe"
      | "time" | "price" | "session" | "symbol" | "text_area";   // time: UTC ms, price: number, the rest: string
  title: string; defval: PineValue; options: PineValue[];
  min?: number | null; max?: number | null; step?: number | null;   // unset: null
  group?: string; tooltip?: string; inline?: string; confirm?: boolean; // unset: ""
  display?: number;                      // display.* bit flags: pane 1, data_window 2, status_line 4, price_scale 8, pine_screener 16, all 31
}
type PineScriptKind = "indicator" | "strategy" | "library";   // the declaration statement
interface PineScriptInfo {
  kind: PineScriptKind;                  // a library on the chart runs its own demo code
  title: string; shortTitle: string; overlay: boolean;
  precision: number | null; format: string;            // "inherit" | "price" | "volume" | "percent" | ...
  inputs: PineInput[];
  outputs: { id: number; kind: "plot" | "plotshape" | "plotchar" | "plotarrow" | "plotcandle"
             | "plotbar" | "hline" | "fill" | "bgcolor" | "barcolor"; title: string }[];
  alertConditions: PineAlertCondition[];  // alertcondition() calls, ids in source order ([] if none)
}
interface PineAlertCondition { id: number; title: string; message: string }   // message: template with {{...}} placeholders
type PineCompileResult =
  | ({ ok: true; diagnostics: []; upgraded: boolean;   // upgraded: a v4/v5 script ran through upgradePine
       library?: PineLibraryInfo } & PineScriptInfo)   // library: set for library() scripts
  | { ok: false; kind: PineScriptKind | null; diagnostics: PineDiagnostic[] };
                                        // kind still read from the declaration; null if none parsed
interface IndicatorState extends PineScriptInfo {
  id: number;
  pane: number | null;                    // 0 = price pane
  visible: boolean;
  inputValues: Record<string, PineValue>; // effective values (overrides or defaults)
  inputsSummary: string;                  // as shown in the status line
  error: PineDiagnostic | null;           // runtime error: the script stopped at error.barIndex
  logCount: number;                       // log.* messages kept for indicatorLogs()
}

interface PineLibraryInfo { title: string; overlay: boolean; dynamicRequests: boolean;
  exports: { kind: "function" | "method" | "type" | "enum" | "constant"; name: string;
             signature: string; doc: string }[] }   // signature e.g. "mid(float a, float b)", doc from //@function

// free functions
compilePine(source: string): PineCompileResult;   // v4/v5 are upgraded first; positions refer to the original source
// library sources `import` resolves to in every later compile (compilePine, addIndicator, runStrategy,
// runPineAlerts): { "owner/Name/version": source }; replaces the previous set; throws for bad JSON/paths
setPineLibraries(json: string): number;
// the import statements of a source (also one that does not compile)
pineImports(source: string): { path: string; owner: string; name: string; version: number; alias: string;
                               line: number; column: number; from: number; to: number }[];
// v4/v5 → v6 source upgrade ("Show upgraded code"); a v6 script comes back unchanged (changed: false)
upgradePine(source: string): { ok: true; fromVersion: number; changed: boolean; source: string;
                               changes: { message: string; line: number; column: number; from: number; to: number }[] }
                           | { ok: false; diagnostics: PineDiagnostic[] };   // change positions: the original source
listBuiltinIndicators(): { id: string; title: string; shortTitle: string; category: string }[];
                                        // also lists the example strategies (category "Strategies"):
                                        // filter them out of the indicators dialog, run them with runStrategy
builtinIndicatorSource(id: string): string | undefined;
// alerts over a history (e.g. preview before creating a server alert); src/alerts.rs.
// inputsJson / scriptContextJson as for runStrategy; nowMs = {{timenow}} (default: the bar time)
runPineAlerts(source: string, inputsJson: string, flatBars: Float64Array, scriptContextJson: string,
              nowMs?: number): { ok: true; conditions: PineAlertHit[]; events: PineAlertEvent[] }
                             | { ok: false; diagnostics: PineDiagnostic[] };
interface PineAlertHit { barIndex: number; time: number; id: number; message: string }   // a true alertcondition, message expanded
interface PineAlertEvent {
  barIndex: number; time: number; message: string;          // alert() message, as evaluated (no placeholders)
  freq: "all" | "once_per_bar" | "once_per_bar_close";
  line: number; from: number; to: number;                   // the alert() call (UTF-16 offsets)
}
formatAlertMessage(template: string, placeholdersJson: string): string;
  // placeholders: { ticker?, exchange?, interval?: string; time?, open?, high?, low?, close?, volume?, timenow?: number;
  //                 plots?: { title: string; value: number | null }[] }   (absent: "" / NaN / 0)

// CandelaChart
addIndicator(source: string, inputsJson: string): { ok: true; id: number } | { ok: false; diagnostics: PineDiagnostic[] };
removeIndicator(id: number): boolean;
setIndicatorInputs(id: number, inputsJson: string): boolean;   // replaces all overrides
setIndicatorVisible(id: number, visible: boolean): boolean;
indicatorLogs(id: number): PineLog[] | null;                   // null = unknown id; oldest first
interface PineLog {
  level: "info" | "warning" | "error"; message: string;
  barIndex: number; time: number;
  confirmed: boolean;                   // false: from the latest unconfirmed tick (replaced on the next one)
  line: number; column: number; from: number; to: number;      // the log.* call
}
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

Alerts (semantics in [docs/pine.md](../docs/pine.md#alerts)): `runPineAlerts` runs every bar as confirmed, so each `alert()` fires at most once per bar and call instance there, and `once_per_bar_close` events show up too. Placeholders (`{{ticker}}`, `{{exchange}}`, `{{interval}}`, `{{open}}`…`{{volume}}`, `{{time}}`, `{{timenow}}`, `{{plot_N}}`, `{{plot("title")}}`) are expanded in `alertcondition` messages only; unknown ones stay verbatim. Rust: `candela_pine::format_alert_message`, `Runtime::alert_placeholders`.

`kind` comes from the first top-level `indicator()` / `strategy()` / `library()` call (comments, `//@` annotations and `strategy.*` calls are ignored), so hosts tell strategies from indicators with `compilePine(source).kind === "strategy"` instead of reading the source; it is set on failed compiles too (a strategy with a typo is still a strategy). Rust: `candela_pine::script_kind(src)` and `ScriptInfo::kind()`.

Scripts see the chart through `ChartContext`: `last_bar_index`/`last_bar_time` are the last loaded bar (a new bar updates them), `chart.bg_color`/`chart.fg_color` follow the theme (a theme change recomputes indicators whose colours differ), `chart.left/right_visible_bar_time` are taken at the last full recalculation, `timenow` is the chart clock. The chart keeps the last 1000 confirmed `log.*` messages per indicator plus those of the latest tick; a recalculation clears them.

Indicators recompute on `setBars`, `prependBars` and `setScriptContext`. `updateLastBar(time, open, high, low, close, volume, closed?)` does not recompute: a tick runs the last bar unconfirmed (nothing commits), `closed: true` runs its confirmed close (later updates of that bar are ignored, `false` returned), and a newer bar confirms the previous one if its close never came. Pass the WebSocket's `closed` flag; reload history after lost updates. Semantics: [docs/pine.md](../docs/pine.md#realtime). The chart draws status lines, panes and axis labels itself; the host only needs the dialog, the editor and the settings form.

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

### TypeScript contract: requested data

`request.security` / `request.security_lower_tf` need bars of other symbols and timeframes. The engine does no networking: the host loads them from `GET /api/v1/bars` and the WebSocket and pushes them in. Bindings in `src/requests.rs` (unit-tested natively); semantics in [docs/pine.md](../docs/pine.md#other-symbols-and-timeframes).

```ts
interface DataRequest {
  symbol: string;            // PROVIDER:TICKER, as for GET /bars
  timeframe: string;         // Pine v6 notation, normalised ("60", "1D", "1W")
  lower: boolean;            // lower than the chart's timeframe: the chart's span is enough
  calcBarsCount: number | null;   // only this many of the latest bars are used
}
// IndicatorState also has
//   requests: DataRequest[];   // every series this indicator uses
//   loading: string | null;    // status line text while it waits, e.g. "Loading BINANCE:ETHUSDT (1D)…"

// CandelaChart
pendingRequests(): DataRequest[];        // series some indicator waits for (merged across indicators)
requestedSeries(): DataRequest[];        // every series in use: keep these live
setRequestBars(symbol: string, timeframe: string, flat: Float64Array, lastForming: boolean): boolean;
updateRequestBar(symbol: string, timeframe: string, time: number, open: number, high: number,
                 low: number, close: number, volume: number, confirmed: boolean): boolean;
setRequestError(symbol: string, timeframe: string, message: string): boolean;   // e.g. unknown symbol
setRequestSymbolInfo(symbol: string, json: string): void;   // setScriptContext's JSON without timeframe
clearRequestData(): void;                // on symbol/timeframe change

// one-shot runs: ask first, then pass the data
pineRequests(source: string, inputsJson: string, scriptContextJson: string, lastBarTime?: number):
  { ok: true; requests: DataRequest[] } | { ok: false; diagnostics: PineDiagnostic[] };
// requestDataJson: { series?: { symbol, timeframe, bars?: number[] /* flat */, lastForming?: boolean,
//                               error?: string }[],
//                    symbols?: Record<string, ScriptContext> }   ("" = none)
runStrategy(source, inputsJson, flatBars, contextJson, propsJson?, requestDataJson?, replayTime?);
// replayTime: hides requested bars that had not closed by then (flatBars must end there already)
runPineAlerts(source, inputsJson, flatBars, scriptContextJson, nowMs?, requestDataJson?);
// a failed run that reached a series without data also returns missingRequests: DataRequest[]
```

Behaviour the host relies on:
- Poll `pendingRequests()` after `setBars`, `setScriptContext` and indicator changes. An indicator that needs data shows `loading` and draws nothing until every series it needs is set (or set as an error); requests found later (inside an `if`) show up in `pendingRequests()` again.
- History to load per series: the chart's span (from its first bar) plus 500 bars of warm-up for higher timeframes, only the span for lower ones, at most `calcBarsCount + 1`, at most 5000. `lastForming` = the last bar's time + timeframe is after now. Load more when the chart pages older history.
- Push a requested series' live bar before the chart's own `updateLastBar` of the same moment. Pass the WebSocket's `closed` flag as `confirmed`; reload after `lagged`.
- A permanent failure (unknown symbol, 4xx other than 429) is `setRequestError`; transient ones are retried.
- Reference host: `apps/web/src/chart/requests.ts` (`RequestFeed`) and `apps/web/src/strategy/requestData.ts`.

### TypeScript contract: Pine drawing objects

The chart draws the objects of every visible indicator itself (and shows label/table-cell tooltips on hover and tap), so hosts need nothing to see them. For listing or export (`src/api.rs`, unit-tested natively):

```ts
// CandelaChart
indicatorDrawings(id: number): PineDrawings | null;   // after the last update; null = unknown id
pineTooltipAt(x: number, y: number): string | undefined;   // CSS px; e.g. an accessible description
```

`PineDrawings` is the camelCase JSON of `candela_pine::drawing::Drawings`; full types in `apps/web/src/pine/types.ts`. Each list is in creation order; draw order back to front is linefills, boxes, lines, polylines, labels, tables. Colours are `"#RRGGBBAA"` or `null` (`na`, not drawn), `na` coordinates are `null`, x values are bar indices or UTC ms depending on `xloc`, and enum strings are the Pine constant values (`"bar_time"`, `"abovebar"`, `"triangleup"`, `"top_right"`).

```ts
interface PineDrawings { lines: PineLine[]; labels: PineLabel[]; boxes: PineBox[];
  polylines: PinePolyline[]; linefills: PineLinefill[]; tables: PineTable[] }
interface PineLine { id: number; x1: number | null; y1: number | null; x2: number | null; y2: number | null;
  xloc: "bar_index" | "bar_time"; extend: "none" | "left" | "right" | "both"; color: string | null;
  style: "solid" | "dotted" | "dashed" | "arrow_left" | "arrow_right" | "arrow_both"; width: number; forceOverlay: boolean }
interface PineLabel { id: number; x: number | null; y: number | null; xloc: ...; yloc: "price" | "abovebar" | "belowbar";
  style: PineLabelStyle; color: string | null; text: PineTextStyle; tooltip: string; forceOverlay: boolean }
interface PineTextStyle { text: string; color: string | null; size: "auto" | "tiny" | "small" | "normal" | "large" | "huge" | number;   // number: size = 14
  halign: "left" | "center" | "right"; valign: "top" | "center" | "bottom"; wrap: "none" | "auto";
  font: "default" | "monospace"; format: { bold: boolean; italic: boolean } }
// PineBox { left, top, right, bottom, xloc, extend, borderColor, borderWidth, borderStyle, bgcolor, text, forceOverlay }
// PinePolyline { points: { x, y }[], curved, closed, xloc, lineColor, fillColor, lineStyle, lineWidth, forceOverlay }
// PineLinefill { line1, line2, color }   (line ids)
// PineTable { position, columns, rows, bgcolor, frameColor, frameWidth, borderColor, borderWidth,
//             cells: { column, row, text, width, height, bgcolor, tooltip }[],   // width/height: % of the pane, 0 = fit
//             merges: { startColumn, startRow, endColumn, endRow }[], forceOverlay }
```

### TypeScript contract: drawings

Bindings in `src/drawings.rs` (JSON conversions unit-tested natively). Coordinates are CSS pixels, times UTC milliseconds, colours `"#RRGGBBAA"`. One drawing is one self-contained JSON object; store it as-is (localStorage now; a later server endpoint can keep it as an opaque JSON column keyed by user, symbol and `id`). Drawings belong to a **symbol**: call `setDrawings` with that symbol's list after switching symbols (timeframe changes keep them).

```ts
type DrawingKind = "trend_line" | "ray" | ...;              // all 54: docs/api-drawings.md "Drawing kinds"
type DrawingTool = DrawingKind | "measure" | "zoom";        // these two are transient, never saved
interface DrawingPoint { time: number; price: number }     // time: integer UTC ms (bar open time, or extrapolated)
interface FibLevel { value: number; color?: string; visible?: boolean }   // value 0 = 2nd point, 1 = 1st point
interface DrawingStyle {                                    // every field optional when writing
  color?: string;               // absent = theme accent (follows the theme)
  width?: number;               // logical px, default 1 (clamped 0.5..10)
  lineStyle?: "solid" | "dashed" | "dotted";
  extendLeft?: boolean;         // past the first point (fib/rectangle: to the left edge)
  extendRight?: boolean;        // past the second point (fib/rectangle: to the right edge)
  fillColor?: string;           // kinds with the "fill" option; absent = color at KindInfo.fillOpacity
  text?: string;                // kinds with the "text" option, lines separated by "\n"
  fontSize?: number;            // default 14 (clamped 6..72)
  levels?: FibLevel[];          // absent = KindInfo.levels; at most 40
  hideLabels?: boolean;         // kinds with the "labels" option
  closed?: boolean;             // polyline: joined to its first point and filled
}
interface DrawingJson {
  version: 1;                   // format version; absent on input = 1, newer = refused (skipped)
  id: string;                   // host-chosen, or generated "<prefix><n>" when empty/absent
  kind: DrawingKind;
  points: DrawingPoint[];       // 1 to 64, by kind
  style: DrawingStyle;
  locked: boolean;              // selectable, not movable or deletable with the keyboard
  visible: boolean;
  position?: { accountSize: number; risk: number; riskUnit: "percent" | "amount" };   // long/short; absent = 10 000, 1 %
}                               // fields this version does not know (also in style) are kept and written back
interface DrawingChanges { created: string[]; updated: string[]; removed: string[]; tool: boolean; selection: boolean; hidden: boolean;
                           progress: boolean }   // progress: re-read drawingProgress()
type DrawingOption = "color" | "line" | "fill" | "extend" | "levels" | "labels" | "text" | "closed" | "position";
interface KindInfo { kind: DrawingKind; minClicks: number; maxClicks: number;   // max > min: the user decides when it ends
  options: DrawingOption[];     // the settings that do something: build the style bar from them
  style: DrawingStyle;          // of a new drawing without setDrawingDefaults; no color = the theme's, no text
  levels: FibLevel[];           // the defaults
  defaultColor: "accent" | "up" | "down"; fillOpacity: number }
interface DrawingProgress { tool: DrawingTool; placed: number; min: number; max: number; canFinish: boolean }
interface Measurement {
  from: DrawingPoint; to: DrawingPoint; priceChange: number;
  percent: number | null; bars: number; durationMs: number; active: boolean;
}

// CandelaChart
setDrawingTool(tool: DrawingTool | null): void;   // throws for unknown names
drawingTool(): DrawingTool | undefined;           // undefined = cursor
setMagnet(mode: "off" | "weak" | "strong"): void; magnet(): string;
setStayInDrawingMode(stay: boolean): void;
setDrawingsHidden(hidden: boolean): void; drawingsHidden(): boolean;
setDrawingsLocked(locked: boolean): void; drawingsLocked(): boolean;
setDrawingIdPrefix(prefix: string): void;         // e.g. crypto.randomUUID().slice(0, 8) + "-"
setDrawingDefaults(json: string): void;           // { [kind]: { style?, position? } }: what new drawings start with
drawings(): DrawingJson[];
setDrawings(json: string): { loaded: number; skipped: { index: number; id?: string; error: string }[] };
addDrawing(json: string): string;                 // upsert by id; returns the id
updateDrawing(id: string, patchJson: string): boolean;   // JSON merge patch; false = unknown id
removeDrawing(id: string): boolean;
selectedDrawing(): string | undefined; selectDrawing(id: string | null): void;
deleteSelectedDrawing(): boolean;                 // toolbar trash button; false if none or locked
drawingAt(x: number, y: number): string | undefined;      // e.g. context menu on right click
takeDrawingChanges(): DrawingChanges | undefined; // take semantics, user changes only; poll per frame
drawingKinds(): KindInfo[];                       // never changes: read it once
drawingProgress(): DrawingProgress | undefined;   // from the first point until the drawing is done; not for freehand
finishDrawing(): boolean;                         // ends a path or polyline (a "Done" button, Enter)
canZoomBack(): boolean; zoomBack(): boolean;      // the views before the zoom tool's boxes; poll canZoomBack per frame
measurement(): Measurement | undefined;
cancelDrawing(): boolean;                         // what Esc does
// pointerDown/pointerMove/pointerUp take optional trailing (shiftKey, ctrlKey, altKey, metaKey):
// Shift constrains angles / moves, Mod (Ctrl, ⌘ with setAppleKeymap) toggles the magnet.
// key() also handles Delete/Backspace and the tool shortcuts (Alt+T/H/J/V/F, Alt+Shift+R, Mod+Alt+H).
```

Behaviour the host relies on:
- Only **user** actions are reported by `takeDrawingChanges` (created by a tool, moved/edited by dragging, deleted with the keyboard); `setDrawings`/`addDrawing`/`updateDrawing`/`removeDrawing` are not echoed back. Within one poll, created-then-updated is `created`, created-then-removed is nothing. `tool: true` means the chart switched the tool itself (back to the cursor after a drawing, `Esc`, or a shortcut such as `Alt+T`): re-read `drawingTool()` to update the toolbar. `hidden: true`: `Mod+Alt+H` toggled hide-all; re-read `drawingsHidden()`. `selection: true`: re-read `selectedDrawing()` (e.g. to show the floating style bar).
- `setDrawings` never throws for bad entries; keep the raw JSON of `skipped` ones (written by a newer app) so they are not lost on the next save.
- A new `text`, `callout` or `note` has the text `"Text"`; open an editor when it appears in `created` and write the text with `updateDrawing(id, JSON.stringify({ style: { text } }))`.
- `setDrawingDefaults` replaces the last set. Kinds that are absent, unknown or unreadable use their own default, and so does every absent style field; text and `closed` are ignored. The preview while drawing has the style already. Drawings that exist never change.
- Creating: one click per point (a drag gives the first two). A `path` or `polyline` ends with a click on its last point, at 64 points or with `finishDrawing()`; a click on the first point closes a `polyline`. `brush` and `highlighter` are one drag, smoothed and reduced to 64 points; the tool stays active after a stroke. `long_position` and `short_position` take one click (risk/reward 2) and are set by their handles.
- The `zoom` tool zooms to a dragged box in time and price (auto-scale goes off). `zoomBack()` undoes the last one; resetting or fitting the view, new bars and go to date forget them.
- `cursorAt` returns `"pointer"` over a drawing, `"move"` over a handle or while dragging, `"crosshair"` while a tool is active.

```ts
chart.setDrawingIdPrefix(crypto.randomUUID().slice(0, 8) + "-");
chart.setDrawings(localStorage.getItem(`candela.drawings.v1.${symbol}`) ?? "[]");
toolbar.onPick = tool => chart.setDrawingTool(tool);            // null = cursor
const frame = (t: number) => {
  chart.tick(t); chart.render();
  const ch = chart.takeDrawingChanges();
  if (ch) {
    if (ch.created.length || ch.updated.length || ch.removed.length)
      localStorage.setItem(`candela.drawings.v1.${symbol}`, JSON.stringify(chart.drawings()));
    if (ch.tool) toolbar.setActive(chart.drawingTool() ?? null);
    if (ch.selection) styleBar.show(chart.selectedDrawing());
  }
  requestAnimationFrame(frame);
};
styleBar.onColor = (id, color) => chart.updateDrawing(id, JSON.stringify({ style: { color } }));
```

### TypeScript contract: strategies

`src/strategy.rs` (JSON conversions unit-tested natively). A strategy also works with `addIndicator` (its plots are drawn); `runStrategy` returns the strategy tester report. Numbers are plain `number`s (money in the account currency), `null` = undefined (e.g. profit factor without losing trades).

```ts
interface StrategyProps {                // camelCase of the strategy() arguments; every field optional in propsJson
  initialCapital: number; currency: string;            // "NONE" = the symbol's currency (label only)
  defaultQtyType: "fixed" | "cash" | "percent_of_equity"; defaultQtyValue: number;
  pyramiding: number;
  commissionType: "percent" | "cash_per_contract" | "cash_per_order"; commissionValue: number;
  slippage: number;                                    // ticks
  marginLong: number; marginShort: number;             // percent, 100 = no leverage
  processOrdersOnClose: boolean; calcOnEveryTick: boolean; calcOnOrderFills: boolean;
  closeEntriesRule: "FIFO" | "ANY"; backtestFillLimitsAssumption: number; riskFreeRate: number;
  qtyStep: number | null;                              // null: 1 for stocks/funds/futures/indices, else 1e-8
}
interface StrategyTrade {
  tradeNum: number; direction: "long" | "short"; open: boolean;
  entryId: string; entryComment: string; entryBarIndex: number; entryTime: number; entryPrice: number;
  exitId: string | null; exitComment: string | null; exitBarIndex: number | null; exitTime: number | null;
  exitPrice: number | null;
  qty: number; profit: number; profitPercent: number; commission: number;
  cumulativeProfit: number | null;                     // closed trades only
  runUp: number; runUpPercent: number; drawdown: number; drawdownPercent: number; barsInTrade: number;
}
interface StrategyFill {                 // chart markers
  barIndex: number; time: number; price: number; side: "buy" | "sell";
  id: string; comment: string; qty: number; positionAfter: number;
}
interface StrategyEquityPoint {
  barIndex: number; time: number; equity: number; drawdown: number; drawdownPercent: number;
  buyHoldEquity: number;
}
interface StrategyPerf {                 // one column: all, long or short
  netProfit: number; netProfitPercent: number; grossProfit: number; grossProfitPercent: number;
  grossLoss: number; grossLossPercent: number;           // losses are positive
  profitFactor: number | null; commissionPaid: number; maxContractsHeld: number;
  openPl: number; openPlPercent: number;
  totalClosedTrades: number; totalOpenTrades: number;
  winningTrades: number; losingTrades: number; evenTrades: number; percentProfitable: number | null;
  avgTrade: number | null; avgTradePercent: number | null;
  avgWinningTrade: number | null; avgWinningTradePercent: number | null;
  avgLosingTrade: number | null; avgLosingTradePercent: number | null;
  ratioAvgWinLoss: number | null;
  largestWinningTrade: number | null; largestWinningTradePercent: number | null;
  largestLosingTrade: number | null; largestLosingTradePercent: number | null;
  avgBarsInTrades: number | null; avgBarsInWinningTrades: number | null; avgBarsInLosingTrades: number | null;
}
interface StrategyReport {
  currency: string; props: StrategyProps; initialCapital: number; finalEquity: number;
  performance: { all: StrategyPerf; long: StrategyPerf; short: StrategyPerf };
  maxDrawdown: number; maxDrawdownPercent: number; maxRunUp: number; maxRunUpPercent: number;
  sharpeRatio: number | null; sortinoRatio: number | null;   // monthly returns, see docs/pine.md
  buyHoldReturn: number; buyHoldReturnPercent: number;
  trades: StrategyTrade[]; fills: StrategyFill[]; equity: StrategyEquityPoint[];
}

// free function; contextJson as setScriptContext, inputsJson as addIndicator ("" = defaults),
// propsJson overrides strategy() properties ("" or omitted = the script's own)
runStrategy(source: string, inputsJson: string, flatBars: Float64Array, contextJson: string,
            propsJson?: string): { ok: true; report: StrategyReport } | { ok: false; diagnostics: PineDiagnostic[] };
```

Compile errors, a script that is not a `strategy()`, and runtime errors (with `barIndex`) come back as `ok: false`; only malformed JSON or a bar array whose length is not a multiple of 6 throws. Definitions of every metric: [docs/pine.md](../docs/pine.md#strategy-tester-report).

### TypeScript contract: price scale

Bindings in `src/scale.rs` (JSON conversions unit-tested natively). The mode and inversion apply to the main (price) pane; auto-scale exists per pane (`0` = price pane, then indicator panes top to bottom). Coordinates are CSS pixels.

```ts
type PriceScaleMode = "normal" | "log" | "percent";
interface PriceScaleState {
  mode: PriceScaleMode;
  inverted: boolean;
  autoScale: boolean;          // price pane
  paneAutoScale: boolean[];    // every pane, price pane first (paneAutoScale[0] === autoScale)
}
type ChartHit =
  | { area: "pane" | "priceAxis" | "separator"; pane: number }   // separator: the one above `pane`
  | { area: "timeAxis" | "none" };

// CandelaChart
setPriceScaleMode(mode: PriceScaleMode): void;   // throws for unknown names
priceScaleMode(): PriceScaleMode;
setAutoScale(auto: boolean): void;   autoScale(): boolean;      // price pane; off keeps the current range
setPaneAutoScale(pane: number, auto: boolean): void;            // unknown panes are ignored
setInverted(inverted: boolean): void; inverted(): boolean;
priceScaleState(): PriceScaleState;
takePriceScaleChange(): PriceScaleState | undefined;   // changed since the last call (first call: always); poll per frame
hitAt(x: number, y: number): ChartHit;                 // e.g. a price-axis context menu
```

Behaviour the host relies on:
- **The chart changes auto-scale itself.** Dragging a pane vertically (once the drag has moved 8 px with a mouse, 24 px with a finger), dragging its price axis or scrolling over it turns that pane's auto-scale off; a double click (double tap) on a price axis turns it back on; `Alt+R` / `resetView()`, `fit()`, `showSince()` (range buttons) and `setBars()` turn it on in every pane. `key()` handles `Alt+L` (log), `Alt+P` (percent) and `Alt+I` (invert) too. So poll `takePriceScaleChange()` each frame (it reports net changes from any source, the host's own calls included) and drive the `%` / `log` / `auto` buttons from it rather than from local state.
- `log` and `percent` are exclusive (a mode, not flags); toggling a button off means `"normal"`. A manual range is kept across mode switches (in prices); switching a manual range that reaches zero or below to `log` turns auto-scale on instead. With auto-scale on, a switch refits the visible bars.
- `percent` is relative to the first visible bar's close (it follows scrolling, as on the big platforms).
- Auto-scale is not meant to be persisted: new bars turn it on. Mode and inversion are layout settings the host stores and re-applies after `createChart`.

```ts
chart.setPriceScaleMode(saved.mode); chart.setInverted(saved.inverted);
const frame = (t: number) => {
  chart.tick(t); chart.render();
  const s = chart.takePriceScaleChange();
  if (s) { buttons.percent.active = s.mode === "percent"; buttons.log.active = s.mode === "log";
           buttons.auto.active = s.autoScale; save({ mode: s.mode, inverted: s.inverted }); }
  requestAnimationFrame(frame);
};
buttons.log.onclick = () => chart.setPriceScaleMode(chart.priceScaleMode() === "log" ? "normal" : "log");
buttons.auto.onclick = () => chart.setAutoScale(!chart.autoScale());
canvas.oncontextmenu = e => { if (chart.hitAt(e.offsetX, e.offsetY).area === "priceAxis") openScaleMenu(e); };
```

### TypeScript contract: view and status lines

Bindings in `src/view.rs` (JSON and preview unit-tested natively).

```ts
interface ViewEnd { time: number; live: boolean }   // last instant of the bar at the right edge; live = follows new bars
type StatusRow = { rect: { x; y; w; h: number }; visible: boolean }
  & ({ kind: "volume" } | { kind: "indicator"; id: number } | { kind: "compare"; id: number });
interface ViewSpan {   // the part of time on a chart, for charts that follow it
  from: number; to: number;   // ms; to = time of the latest bar while live
  bars: number;               // bars that fit on the chart
  space: number;              // empty bars after the latest one (negative: it is off screen)
  live: boolean;              // the latest bar is on screen
}

// CandelaChart
setNewerAvailable(newer: boolean): void;         // after setBars with bars that end before the present ("history window")
wantsHistoryAfter(): number | undefined;         // time of the last bar, once per request; poll per frame
appendBars(flat: Float64Array, reachedLatest: boolean): number;   // answers it; true ends the window
newerRequestFailed(): void;
takeLatestRequest(): boolean;                    // the user asked for the latest bar in a window: load it (take semantics)
viewEnd(): ViewEnd | undefined;                  // undefined without bars
scrollToViewEnd(time: number): void;             // counterpart of viewEnd, keeps the bar spacing
centerOnTime(time: number): void;                // go to date
setVolume(listed: boolean, visible: boolean): void;   // not listed = no status line either
statusRows(): StatusRow[];                       // CSS px, for buttons next to a line
priceAt(y: number): number;                      // price pane
redraw(): boolean;                               // draws a frame even if nothing changed, e.g. to copy the canvas right after
crosshairTime(): number | undefined;             // time of the bar under this chart's own crosshair
linkCrosshair(time?: number): void;              // marks the bar open at that time (another chart's crosshair); undefined removes it
viewSpan(): ViewSpan | undefined;                // undefined without bars
takeViewMove(): boolean;                         // the user moved the view in time (take semantics); poll per frame
followView(from: number, to: number, bars: number, space: number, live: boolean, sameInterval: boolean): void;   // goes to another chart's ViewSpan
titleRect(): { x; y; w; h: number } | undefined; // symbol, interval and exchange in the status line, CSS px
titleAt(x: number, y: number): boolean;          // a press there is for the title; ask before pointerDown

// module
previewTimeframe(flat, base, target, timezone, session): Float64Array | undefined;   // candela_model::preview_timeframe
```

In a history window `updateLastBar` is ignored (it would leave a gap), there is no last price marker, and the status line shows the last bar on screen. `setBars` ends the window.

A linked crosshair is a vertical line with its time label, and the status lines show that bar. It gives way to the chart's own crosshair and never comes back through `crosshairTime()`, so charts can be linked both ways. Nothing is drawn when the time is before the first bar or after the last one.

`takeViewMove` reports drags, wheel, pinch, keys, the zoom box, fit, ranges, go to date and back to latest, never new bars, a resize or `followView`, so charts can follow each other without a loop. `followView` with `sameInterval` shows the same stretch of time; otherwise, and on chart types without a time axis of their own (Renko and the like), the chart keeps its bar spacing and puts the same time at its right edge. The place is kept while bars are added on either side, until the user moves the chart, `setBars` or a replay starts or stops. `titleAt` is false while a tool is active, a drawing is unfinished or a replay start is being picked, and where a drawing or trading line crosses the title.

### TypeScript contract: chart type and appearance

Bindings in `src/look.rs` (JSON unit-tested natively).

```ts
type BoxSize = { kind: "atr"; length: number } | { kind: "fixed"; value: number };   // fixed: a price distance
type ChartTypeJson =                              // missing settings use the defaults shown
  | { type: "candles" | "hollowCandles" | "bars" | "line" | "lineMarkers" | "stepLine" | "area"
          | "highLow" | "columns" | "heikinAshi" }
  | { type: "baseline"; level?: number }          // % of the pane's height from the bottom, 50
  | { type: "renko"; size?: BoxSize; wicks?: boolean }          // ATR 14, true
  | { type: "lineBreak"; lines?: number }                       // 3
  | { type: "kagi"; reversal?: BoxSize }                        // ATR 14
  | { type: "pointFigure"; size?: BoxSize; reversal?: number }; // ATR 14, 3 boxes
interface AppearanceJson {                        // every field optional
  grid?: boolean; body?: boolean; wick?: boolean; border?: boolean;     // default true
  // "#RRGGBB" or "#RRGGBBAA"; absent = follows the theme
  background?; gridColor?; crosshairColor?; scaleTextColor?;
  bodyUp?; bodyDown?; wickUp?; wickDown?; borderUp?; borderDown?: string;
}

// CandelaChart
setChartType(json: string): void;                // throws for unknown types; settings outside their limits move inside
chartTypeError(): string | undefined;            // why the type cannot be shown (also in the status line)
setAppearance(json: string): void;               // replaces all changes; throws for invalid colours

// module
appearanceColors(json: string, theme: "dark" | "light"): Record<colour field, string>;   // "#RRGGBB" in effect, for swatches
```

Behaviour the host relies on:
- **Bars in are always the symbol's own bars.** `setBars`, `prependBars`, `appendBars`, `updateLastBar`, `wantsHistoryBefore/After` and the last price keep working with them whatever the type; the chart builds the displayed bars. Do not pass Heikin Ashi or brick prices to anything (paper orders, alerts, strategy tester).
- Indicators, volume and the status line use the displayed bars. `viewEnd`, `scrollToViewEnd`, `centerOnTime`, `showSince`, drawings and trade markers take times and find the brick that was forming then.
- Renko, line break, Kagi and point & figure do not follow time: a page of older bars can add few bricks or none, so the chart asks for up to 10 pages in a row to fill the view, then waits until the user moves it.
- A picked background brings the neutral colours (text, grid, axis lines) of the built-in theme that is readable on it. Volume columns, the last price line and the status line use the first of body, border and wick that is visible on the background.

### TypeScript contract: compared symbols

Bindings in `src/compare.rs` (JSON unit-tested natively). Other symbols drawn as lines over the same time. The host loads their bars in the chart's timeframe; the chart matches them by time (rules: `crates/chart/src/compare.rs`), so gaps never shift a line.

```ts
interface CompareStyleJson {
  title: string; color: string;                  // name in the status line, "#RRGGBB"
  scale?: "percent" | "price" | "pane";          // percent (default): change since the first visible bar;
                                                 // price: on the main price scale; pane: a pane of its own
  visible?: boolean; precision?: number;         // default true; decimals, by size when absent
}
// CandelaChart
addCompared(styleJson: string, contextJson: string): number;     // id; contextJson as setScriptContext, "" = not known yet
removeCompared(id: number): boolean;                             // all of these: false for an unknown id
setComparedStyle(id: number, styleJson: string): boolean;
setComparedInfo(id: number, contextJson: string): boolean;       // session and time zone, once known
mergeComparedBars(id: number, flat: Float64Array): boolean;      // any part of the history, new bars win
clearComparedBars(id: number): boolean;                          // another timeframe: "Loading…" again
updateComparedBar(id: number, time: number, open: number, high: number, low: number, close: number, volume: number): boolean;
setComparedError(id: number, message: string): boolean;          // shown in its status line
```

- Compared symbols stay across `setBars`; clear their bars when the timeframe changes, not when the symbol does.
- While the other market is closed its last close carries on, so load one bar before the range too.
- On chart types without time a bar shows the price at the moment it was finished.
- `statusRows()` lists them with `kind: "compare"`.

### TypeScript contract: bar replay

Bindings in `src/replay.rs` (JSON unit-tested natively); rules in `crates/chart/src/replay.rs`. The chart has a clock, and only bars that had **closed** by it exist: for indicators, last price, volume, scales, compared symbols and requested data alike.

```ts
// CandelaChart
startReplay(time: number): void;                 // start, or jump to another time; UTC ms
stopReplay(): void;                              // back to the present with everything that came in meanwhile
replay(): { time: number; canStep: boolean; waiting: boolean } | undefined;   // waiting: the next bars are not loaded
stepReplay(): boolean;                           // closes the next bar; false = none (yet)
followReplay(time: number): void;                // to a later time as steps would get there, for a chart beside the one that steps
replayTimeAt(x: number): number | undefined;     // the time that makes the bar at x (CSS px) the last one
setPickingReplay(picking: boolean): void;        // dims what comes after the bar under the pointer
sourceBars(): Float64Array;                      // the symbol's bars on the chart, for the strategy tester
```

- Keep pushing everything as usual, future included: `setBars`, `appendBars`, `updateLastBar`, `setRequestBars`, `updateRequestBar` and `mergeComparedBars` sort it out. Load bars around the replay time, not only up to it: the later ones are what a step shows. `wantsHistoryAfter()` asks for more before they run out.
- The clock belongs to the chart: it stays when another symbol or timeframe is set.
- Set the symbol's session and time zone (`setScriptContext`) **before** its bars, since they decide when a bar closed. For compared and requested symbols without them the chart waits until the bar has closed in any time zone, so a daily bar may appear late but never early.
- After `stopReplay()` in a history window `takeLatestRequest()` is true: load the latest bars.
- What the host shows itself (quotes, watchlist) is not covered; hide or mark it. Orders during a replay go to a practice account:

### TypeScript contract: practice account

Bindings in `src/practice.rs` (unit-tested natively, with a proof that nothing depends on prices after the replay time); rules in `crates/paper/src/practice.rs`. One `PracticeAccount` is one replay: no server, no storage. JSON shapes are those of the paper API ([docs/api-paper.md](../docs/api-paper.md)), amounts are decimal strings.

```ts
class PracticeAccount {
  constructor(configJson: string);               // PaperAccountConfig; throws when it is invalid
  setConfig(configJson: string): void;           // throws once an order was placed
  // Every call: the symbol's bars [time, o, h, l, c, v, ...], the setScriptContext JSON (timeframe, session,
  // time zone, mintick, pointValue) and the replay time. Bars open at `time` are ignored, bars seen before too.
  advance(symbol: string, contextJson: string, flat: Float64Array, time: number): void;
  state(): PracticeState;
  placeOrder(json: string): PaperOrder;          // PaperOrderRequest; throws the engine's reason
  modifyOrder(id: number, json: string): PaperOrder;
  cancelOrder(id: number): void;
  closePosition(symbol: string): PaperOrder | null;   // a market order: fills with the next bar
  flatten(): void;                               // cancels everything, closes at the last price at once
  fills(): PaperFill[];                          // oldest first
  takeEvents(): PaperEventRecord[];              // since the last call, for messages
  report(): PracticeReport;
  free(): void;
}
```

`PracticeState`, `PracticeTrade` and `PracticeReport` are typed in `apps/web/src/paper/practice.ts`.

- The account only goes forward: for an earlier time make a new one.
- Feed one symbol at a time. Before another symbol, `flatten()` or go back; bars of the new symbol cannot value the old position.
- All bars between the last call and `time` must be in `flat`, or orders miss the prices in the gap.

### TypeScript contract: trading overlays

Bindings in `src/trading.rs` (JSON conversions unit-tested natively). Coordinates are CSS pixels, times UTC milliseconds, prices and quantities plain `number`s (convert the paper API's decimal strings with `Number(...)`). The chart never talks to the server: it draws what the host sets and reports what the user did.

```ts
interface TradingLineJson {
  id: string;                         // unique, non-empty; echoed in events (order id, or e.g. "pos:BTCUSDT")
  kind: "position" | "order" | "takeProfit" | "stopLoss";
  side: "buy" | "sell";               // position: buy = long, sell = short
  price: number;                      // position: average price
  qty: number;
  label?: string;                     // replaces the type text: default LONG/SHORT, BUY/SELL, TP, SL (e.g. "BUY LMT")
  pnl?: number | null;                // unrealised P&L in the account currency, shown with 2 decimals
  draggable?: boolean;                // default false. Orders/legs: drag moves the line. Positions: drag creates TP/SL
  cancellable?: boolean;              // default false. Shows a "×" (cancel the order / close the position)
  preview?: boolean;                  // default false. Not placed yet (an order ticket's draft): drawn fainter, same interactions
  pnlFrom?: number;                   // entry price: the chart shows (price - pnlFrom) * qty (negated for buy lines) as the P&L,
                                      // following the drag; ignored when pnl is set
}
type TradingLineEvent =
  | { type: "move"; id: string; price: number }                 // snapped to the tick size
  | { type: "cancel"; id: string }
  | { type: "createBracket"; id: string; kind: "takeProfit" | "stopLoss"; price: number };
interface TradeMarkerJson {
  time: number;                       // bar time (integer UTC ms)
  price: number;                      // fill price (connecting lines)
  side: "buy" | "sell";               // buy: arrow below the bar, sell: above
  kind: "entry" | "exit";
  label?: string;                     // default ""
  qty?: number;                       // default 0 (hidden); shown as +qty / -qty
}

// CandelaChart
setTradingLines(json: string): void;          // TradingLineJson[] (or { lines }); throws for invalid entries, nothing changes
tradingLines(): TradingLineJson[];            // as last set; a moved line keeps its new price until the next set
takeTradingLineEvents(): TradingLineEvent[];  // take semantics, oldest first; [] when nothing happened. Poll per frame
setTickSize(tick?: number | null): void;      // snapping; unset = setScriptContext's mintick, else the price precision
tickSize(): number;
tradingLineAt(x: number, y: number): string | undefined;   // e.g. a context menu on right click
setTradeMarkers(json: string): void;          // TradeMarkerJson[] (or { markers }); throws for invalid entries
clearTradeMarkers(): void;
setTradeMarkerConnectors(on: boolean): void;  // thin lines entry -> exit (FIFO pairing), on by default
tradeMarkerConnectors(): boolean;

// free function: the strategy report's fills (or the whole report) -> TradeMarkerJson[]
// (entry if the fill grows or reverses the position, else exit; label = comment, else the order id)
tradeMarkersFromFills(json: string): TradeMarkerJson[];
```

Behaviour the host relies on:
- **Confirm by setting.** After an event, carry it out (PATCH/DELETE/POST on the paper API) and call `setTradingLines` with the account state. Whatever is set wins: a move the host does not confirm snaps back on the next set. A moved line stays at its new price locally until then, so a host that re-sets lines on every P&L tick should put the requested price into its own state (optimistically) to avoid a flicker while the request is in flight.
- Re-setting lines during a drag (P&L ticks) is fine: the drag continues on the line with the same id, and ends silently if the line is gone (e.g. it filled).
- Positions never move. Dragging a draggable position (line or label) previews a take profit or stop loss by direction (long: up = TP, down = SL; short: the reverse) and reports `createBracket` on release; the host creates or updates the bracket legs.
- `cancel` on a position means "close it"; on an order or leg, "cancel it".
- Routing: an active drawing tool, a drawing being created and `Shift` (measure) take a press first; otherwise a line, label or "×" under the pointer wins over drawings and panning. On touch the "×" and labels react directly (44 px targets); the bare line needs a long press, so swipes across it still pan. `Esc` ends a drag without an event. `cursorAt` returns `"ns-resize"` over draggable lines and labels and while dragging, `"pointer"` over a "×".
- Markers follow `setDrawingsHidden` (hide all); lines do not (send `[]` to hide them). Lines outside the visible price range are not drawn and do not extend the auto-scale.
- Price labels on the axis that would overlap (the lines' and the last price) are joined into one block with a row per price in its line's colour; equal prices share a row split in their colours.

```ts
chart.setTickSize(Number(instrument.tickSize));
const toLines = (acct: PaperAccount): TradingLineJson[] => [
  ...acct.positions.filter(p => p.symbol === symbol).map(p => ({
    id: `pos:${p.symbol}`, kind: "position", side: Number(p.quantity) > 0 ? "buy" : "sell",
    price: Number(p.avg_price), qty: Math.abs(Number(p.quantity)), pnl: Number(p.unrealized_pnl),
    draggable: true, cancellable: true })),
  ...acct.orders.filter(o => o.symbol === symbol && o.status === "open").map(o => ({
    id: o.id, kind: o.leg === "take_profit" ? "takeProfit" : o.leg === "stop_loss" ? "stopLoss" : "order",
    side: o.side, price: Number(o.kind.limit_price ?? o.kind.stop_price), qty: Number(o.quantity),
    label: o.leg ? undefined : `${o.side.toUpperCase()} ${o.kind.type === "limit" ? "LMT" : "STP"}`,
    draggable: true, cancellable: true })),
];
ws.onAccount = acct => chart.setTradingLines(JSON.stringify(toLines(acct)));
const frame = (t: number) => {
  chart.tick(t); chart.render();
  for (const e of chart.takeTradingLineEvents()) {
    if (e.type === "move") api.patchOrder(e.id, priceField(e.id, e.price));
    else if (e.type === "cancel") e.id.startsWith("pos:") ? api.closePosition(symbol) : api.cancelOrder(e.id);
    else api.setBracket(symbol, e.kind, e.price);
  }
  requestAnimationFrame(frame);
};
// Strategy Tester
const run = runStrategy(source, "", bars, context);
if (run.ok) chart.setTradeMarkers(JSON.stringify(tradeMarkersFromFills(JSON.stringify(run.report.fills))));
```

(Field names of `PaperAccount` above are illustrative; see [docs/api-paper.md](../docs/api-paper.md) for the real shapes.)
