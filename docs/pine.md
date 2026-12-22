# Pine Script support scope

Candela implements a **Pine Script v6 compatible** interpreter from scratch (`crates/pine`). The aim is that typical open-source community indicators and strategies run unmodified. Behaviour is based on the public Pine Script v6 language reference and user manual; no TradingView code is used.

## How scripts get in

1. Paste the source into the Pine editor.
2. Upload a `.pine` / `.txt` file.
3. Import from a URL: GitHub file, raw URL or Gist. In M1 the web app fetches it in the browser (`raw.githubusercontent.com` and the Gist API allow CORS); a server-side fetch can come later for hosts without CORS.
4. Built-in library: popular indicators reimplemented in Pine and shipped with Candela.

**Not supported:** fetching scripts from tradingview.com (no public API; automated access breaks their terms) and protected or invite-only scripts (their source is not available).

Older versions: `//@version=4` and `//@version=5` scripts are upgraded to v6 automatically when they are loaded (see [v4 and v5 scripts](#v4-and-v5-scripts)). v3 and older get an error asking to convert the script to v4 or newer. A script without `//@version` is v6.

Per-built-in status: [pine-coverage.md](pine-coverage.md). Anything not supported yet is a compile error that names the missing feature (for example "no data source" for fundamental and economic data), at its location in the script.

## v4 and v5 scripts

`compile()` runs a source-to-source upgrade (`candela_pine::upgrade`) before checking a v4 or v5 script, the way the public migration guides describe the changes. The script on disk is never changed; the web Pine editor's **Show upgraded code** button shows the v6 text with a list of changes and can replace the editor contents with it. Errors in the upgraded script are reported at the matching position of the original source.

| From | Change |
|---|---|
| v4 | `study()` → `indicator()` (`resolution` → `timeframe`, `resolution_gaps` → `timeframe_gaps`) |
| v4 | Functions and variables without a namespace get one: `sma` → `ta.sma`, `abs` → `math.abs`, `security` → `request.security`, `tostring` → `str.tostring`, `tickerid()` → `ticker.new()`, `tr` → `ta.tr`, `vwap` → `ta.vwap`, `period` → `timeframe.period`, `isintraday` → `timeframe.isintraday`, `n` → `bar_index`, `label.style_labelup` / `labeldown` → `label.style_label_up` / `_down`, … A user function or variable with the same name is left alone |
| v4 | `input(defval, type = input.integer, …)` and the positional form → `input.int(…)` (also `float`, `bool`, `string`, `source`, `resolution` → `timeframe`, `session`, `symbol`, `color`, `time`); without `type`, the type of the default value decides. Positional arguments after the type get their names |
| v4 | `iff(c, a, b)` → `(c ? a : b)`; `offset(x, n)` → `(x)[n]` |
| v4 | `transp = T` → `color = color.new(color, T)` on `plot`, `plotshape`, `plotchar`, `plotarrow` (`colorup`/`colordown`), `bgcolor`, `fill`; a missing colour gets the function's default |
| v4 | `strategy.entry(id, true/false, …)` (`long`) → `direction = strategy.long/short` |
| v4, v5 | `when = cond` on `strategy.*` calls → `if cond` around the call (only when the call is a statement of its own; otherwise an error asks to rewrite it). `when = true` is dropped |
| v4, v5 | Integer division of two literals (`10 / 4`) → `int(10 / 4)`, keeping the old integer result |
| v4, v5 | An `int`/`float` used as a condition (`if x`, `x ? a : b`, `x and y`, `not x`) or passed as a `bool` argument (`ta.valuewhen(ph, …)`) → `bool(x)` (found by type-checking the upgraded script, so it only touches real conditions) |
| v4, v5 | `strategy()` without `margin_long`/`margin_short`: listed as a note, since v6 defaults to 100 % margin and can liquidate where v5 did not |

Not converted: `when` inside a larger expression (an error at its position asks to rewrite it as an `if`), and other v6 changes that need the script's intent, such as `na` used as a `bool`. Those show up as ordinary compile errors in the upgraded script, mapped back to the original lines.

## Built-in gaps closed in M3.5

- **Time and dates:** `year`, `month`, `weekofyear`, `dayofmonth`, `dayofweek`, `hour`, `minute`, `second` (variables, and functions with a time zone argument), `timestamp` (all overloads, date strings), `time`/`time_close` with timeframe, session, time zone and `bars_back`, `time_tradingday`, `timenow`, `timeframe.change`, `timeframe.in_seconds`, `timeframe.from_seconds`, `str.format_time`. Time zones are IANA names or `UTC±H[:MM]`/`GMT±H`.
- **Strings:** `str.format` with `number` (`#.##`, `0.00`), `integer`, `percent`, `currency`, `date`, `time` subformats; `str.match` (regular expressions).
- **Chart and session:** `last_bar_index`, `last_bar_time`, `chart.bg_color`, `chart.fg_color` (from the theme), `chart.left/right_visible_bar_time`, `chart.is_*`, `session.is*`, `barstate.isnew/islast/ishistory/isrealtime/islastconfirmedhistory`, more `syminfo.*` (fundamentals are `na`).
- **`display.*`** are integer bit flags (`display.all - display.status_line` works).
- **More `ta.*`:** `cmo`, `max`, `min`, `mode`, `range`, `rci`, `percentile_*`, and `ta.accdist`, `iii`, `nvi`, `pvi`, `pvt`, `wad`, `wvad`.
- **Inputs:** `input.time`, `input.price`, `input.session`, `input.symbol`, `input.text_area`.
- **Logging:** `log.info/warning/error` (shown in the web editor's console, per bar, with the source line), `runtime.error`, `math.random`, `max_bars_back`.

## Language rules worth knowing

Tests: `crates/pine/tests/v6_gaps.rs`.

- **Series lengths.** Windowed `ta.*` functions take a `series int` length that may change on every bar (`ta.sma`, `wma`, `vwma`, `alma`, `linreg`, `stdev`, `variance`, `bb`, `bbw`, `dev`, `median`, `highest`/`lowest`(`bars`), `stoch`, `wpr`, `cci`, `mfi`, `cog`, `correlation`, `mom`, `roc`, `change`, `rising`, `falling`, `percentrank`, …), and `ta.supertrend` a `series` factor. An `na` length gives `na`; a length below 1 is a runtime error. The recursive ones need a `simple int`: `ema`, `rma`, `hma`, `rsi`, `macd`, `atr`, `kc`, `kcw`, `dmi`, `tsi`, `rci` and the ATR length of `supertrend`.
- **`na` in a window.** `sma`, `wma`, `hma`, `vwma`, `variance`, `stdev`, `bb`, `dev`, `median`, `correlation`, `cog`, `cci` and `mfi` use the last `length` values that are not `na`. `highest`/`lowest`, `stoch`, `wpr`, `rising` and `falling` ignore `na` values in the window. `alma`, `linreg`, `swma`, `change`, `mom`, `roc` and `percentrank` are `na` while the window holds one. (Provisional: the reference only says that `na` values are ignored.)
- **Integer quotients as lengths.** `len / 2` is a `float` in v6. When both operands are whole numbers, built-ins accept it for an `int` parameter and truncate it (`ta.wma(x, len / 2)`), also through a variable or a user function's parameter; the value itself stays fractional. Any other `float` is a type error. (Provisional: more lenient than the reference, because many published Hull averages are written this way.)
- **`var` that never changes.** A `var` / `varip` variable that is never reassigned keeps the qualifier of its initial value, so `var MODE = "SMA"` can be an input's default. (Provisional.)
- **Names of namespaces.** A variable or parameter may be called `color`, `line`, `size`, `str`, `array`, …: `color.new(color, 50)` still finds the built-in namespace. A field or method of the variable's own type wins.
- **Values of `if` / `switch` / loops** at the end of a function may have branches of different types when the value is not used. The qualifier of the result is the strongest of its conditions and branches, at least `simple`.
- **`x[na]`** is `na`.

## Phases

**Phase 1: indicators** (M1)
- Lexer with Pine's indentation, line-wrapping and comment rules; parser to AST; source spans for errors.
- Types: `int`, `float`, `bool`, `string`, `color`, `na`; qualifiers `const`/`input`/`simple`/`series`; type inference and qualifier checking with readable errors.
- Execution model: run once per bar, series history (`x[n]`), `var` / `varip`, `na` propagation, `nz`, `fixnan`.
- Control flow: `if`, `switch`, `for`, `for…in`, `while`, `break`, `continue`, ternaries, user functions (with per-call-site series state), tuples, `=>` lambdas in functions.
- Namespaces: `math.*`, `ta.*` (backed by `candela-ta`), `str.*`, `color.*`, `input.*`, `timeframe.*`, `syminfo.*`, `bar_index`, `time`, `open/high/low/close/volume/hl2/hlc3/ohlc4/hlcc4`.
- Output: `indicator()`, `plot`, `plotshape`, `plotchar`, `plotarrow`, `plotcandle`, `plotbar`, `hline`, `fill`, `bgcolor`, `barcolor`.

**Phase 2: drawings and strategies** (M2)
- **Done:** drawing objects `line.*`, `label.*`, `box.*`, `table.*`, `linefill.*`, `chart.point.*` and `polyline.delete`, with `max_*_count` limits, rendered by the chart. `polyline.new` and `*.all` wait for arrays. See [Drawing objects](#drawing-objects).
- **Done:** `strategy()` and `strategy.*` (entries, exits, orders, `strategy.position_*`, `strategy.opentrades.*`, commission and slippage settings) executed through `candela-paper`'s simulator; strategy tester report (performance summary, list of trades, equity curve). See [Strategies](#strategies).
- **Done:** `alert()` and `alertcondition()` in the runtime (delivery is the server's alerts engine, M3). See [Alerts](#alerts).

**Phase 3: compatibility** (M3.5, see the [roadmap](roadmap.md))
- **Done:** built-in gaps (above), v4/v5 auto-upgrade, the compatibility corpus in `crates/pine/tests/compat/`.
- **Done:** collections and types: `array.*`, `matrix.*`, `map.*`, user-defined types (`type`), methods, enums, `str.split`, `export` inside `library()` declarations. See [Collections, types, methods and enums](#collections-types-methods-and-enums).
- Drawing objects: their own M3.5 session.
- **Done (wave 2):** libraries: `library()`, `export`, `import <user>/<Library>/<version> [as alias]`, on the chart and in server alerts. See [Libraries](#libraries).
- **Done:** `request.security`, `request.security_lower_tf` and `ticker.*`: see [Other symbols and timeframes](#other-symbols-and-timeframes).
- `request.financial/economic/earnings/dividends/splits/quandl` stay a "no data source" error.

## Other symbols and timeframes

`request.security(symbol, timeframe, expression, gaps, lookahead, ignore_invalid_symbol, currency, calc_bars_count)` and `request.security_lower_tf(symbol, timeframe, expression, ignore_invalid_symbol, currency, ignore_invalid_timeframe, calc_bars_count)`, following the "Other timeframes and data" page of the Pine v6 manual. Code: `crates/pine/src/request/` (`ticker.rs` ticker ids, `align.rs` which requested bar a chart bar sees, `vm.rs` contexts and the host API), type checking in `crates/pine/src/check/request.rs`, chart types in `candela_ta::charttypes`, which the chart uses too. Tests: `crates/pine/tests/request.rs` (synthetic hourly, 4-hour and daily bars, exact values) and the compat corpus (`mtf_trend`, `mtf_dashboard`, `mtf_dashboard_dynamic`, `htf_candles`, `renko_trend`, `ltf_volume_delta`, `nonrepaint_htf`).

### Evaluation

- Each distinct (symbol, timeframe) is a **context**: a second runtime of the same script over that series' bars, with its own `ta.*` state, `var` variables, user-function state and history. The requested expression (any expression: `ta.*` calls, user functions, tuples, `var` values, collections returned as values) runs bar by bar in the context; the chart reads the value the alignment rules below pick. Plots, drawings, logs and alerts of a context are discarded.
- In the context `timeframe.period`, `syminfo.*` (`ticker`, `tickerid`, `prefix`, `currency`, `mintick`, `timezone`, `session`, …), `bar_index`, `time`, `close` and so on are those of the requested series.
- A request of the chart's own symbol and timeframe needs no data and returns the expression's value on the chart's bar.
- At most **40** unique requests per script, counted as (call, symbol, timeframe): a compile error when the source alone exceeds it, else a runtime error on the bar that asks for the 41st.
- **Dynamic requests.** Symbol and timeframe may be `series` and requests may stand in loops, conditions and functions (v6's default). The other settings (`gaps`, `lookahead`, …) must be `simple`. The expression is evaluated once per bar of each context, so in a loop it must not depend on the loop variables (the first iteration's values are used).
- **Nested requests.** A `request.*` inside another's expression runs in the outer context: an empty symbol or timeframe means the outer request's, and the alignment rules apply between the two requested series.

### Alignment (higher timeframes)

For a chart bar with open time `o` and close time `c` (session-aware: daily and weekly bars close at the end of the instrument's session):

| `lookahead` | chart bar | requested bar used |
|---|---|---|
| `barmerge.lookahead_off` (default) | historical | the last requested bar that has closed by `c` |
| `barmerge.lookahead_off` | realtime | the requested bar that is forming at `c` (its value changes with every update: it repaints) |
| `barmerge.lookahead_on` | any | the requested bar that opened at or before `o` (on history this looks into the future unless the expression is offset with `[1]`) |

- `gaps = barmerge.gaps_off` (default) repeats the value on every chart bar; `gaps_on` returns it only on the chart bar where a new requested bar was selected, `na` on the others.
- The non-repainting idiom `request.security(sym, tf, expr[1], lookahead = barmerge.lookahead_on)` gives the same values on history and in realtime.
- "Realtime" is the same rule as `barstate.isrealtime` ([Realtime](#realtime)): every update of a bar at or after the first live bar, its close included. On a live feed the closing value of such a bar is therefore the developing requested value, which differs from what a reload shows (TradingView's documented repainting).
- Ticks of a requested bar never commit its context's state (rollback, like the chart's own ticks).

### Lower timeframes

`request.security_lower_tf` returns an `array<T>` (one array per tuple element) with the values of every requested bar that opened in `[o, c)` of the chart bar, oldest first. On a realtime chart bar the forming requested bar is included. `request.security` with a lower timeframe returns the value of the last of those bars.

### Ticker ids

- `syminfo.tickerid` is `PREFIX:TICKER`; with modifiers it becomes `={"symbol":"PREFIX:TICKER",...}`. `ticker.new`, `ticker.modify`, `ticker.standard` (drops modifiers), `ticker.inherit` and `ticker.heikinashi` build these ids. They accept `series` strings (v6); the id is `simple` when every argument is, so only such ids can be requested. `timeframe.in_seconds` and `timeframe.change` accept `series` timeframes too. A plain `"TICKER"` uses the chart's prefix.
- `ticker.heikinashi` is computed from the requested bars on our side (the data comes from the provider as plain candles).
- `session`, `adjustment`, `backadjustment` and `settlement_as_close` are kept in the id but do not change the data yet (the gateway has one series per symbol).
- `ticker.renko`, `ticker.linebreak`, `ticker.kagi` and `ticker.pointfigure` build ids whose bars are computed on our side too, see below. The host is only asked for the plain symbol.
- `syminfo.prefix(symbol)` and `syminfo.ticker(symbol)` return the parts of any ticker id.
- `currency`: a request whose `currency` equals the requested symbol's currency (or `na`) works; any other value is a runtime error (no conversion rates yet).

### Renko, line break, Kagi and point & figure

The reference does not define how these bars are built from time bars, so every rule here is **provisional** (`crates/ta/src/charttypes.rs`, exact-value unit tests). The chart draws its own Renko, line break, Kagi and point & figure types with the same code:

- They are built from the **confirmed** bars of the requested timeframe. The forming bar never makes a brick, so nothing repaints.
- One source bar can finish several bars or none. They get the source bar's time plus 0, 1, 2, … ms, and all of them are visible once the source bar has closed.
- **Sizes:** `"ATR"` (length `param`, at each source bar, rounded to the tick size), `"Traditional"` (a price distance), `"PercentageLTP"` (percent of the source bar's close). Whole-number settings must be between 1 and 5000. With an ATR size there are no bricks until the first ATR value (after `param` bars). A source bar that would make more than 2000 boxes stops the script and asks for a larger box size.
- **Renko:** the grid starts at the first close rounded to a multiple of the box. A brick against the trend needs the price one box beyond the far side of the last brick. `source = "OHLC"` follows open, the nearer extreme, the other extreme and the close; `"Close"` only closes. `request_wicks` adds a wick on the side against the brick. The volume since the last brick goes to the first new one.
- **Line break:** the first close only sets the start. A new line needs a close beyond the last line, or beyond the extreme of the last `number_of_lines` lines to reverse.
- **Kagi** lines and **point & figure** columns appear when a reversal finishes them. In point & figure an extension of the column wins over a reversal in the same source bar; with a reversal of 1 the new column starts at the edge of the finished one.

### Data supply (hosts)

The runtime does no I/O. Hosts ask for the series a script needs and push them in:

- `Runtime::requests()` lists them (`DataRequest { symbol, timeframe, lower, calc_bars_count }`); it dry-runs the script on one bar, so requests that bar does not reach (for example inside an `if` whose condition depends on prices) are found later: an update that reaches such a request without data fails with "data for X (tf) is not loaded" and `Runtime::missing_requests()` names them. Load them and run again.
- `set_request_bars(symbol, timeframe, bars, last_forming)`, `update_request_bar(symbol, timeframe, bar, confirmed)`, `set_request_symbol_info(symbol, SymInfo)`, `set_request_error(symbol, timeframe, message)` (unknown symbol: the script stops with the message, or gets `na` with `ignore_invalid_symbol = true`). `candela_pine::request_key` normalises symbol and timeframe as the runtime does.
- History to load: for higher timeframes the chart's span plus 500 bars of warm-up (each context computes its `ta.*` from its own first bar), for lower ones the chart's span; at most `calc_bars_count` + 1 bars when given.
- Chart (`candela-chart`, web): an indicator waits for its series (status line "Loading X (1D)…"), runs when they are pushed and follows their live updates. Server alerts load them for the alert's owner and follow them live (`server/AGENTS.md`, "Alerts notes").

### Known gaps

- A request inside a local block (an `if`, a loop, a function called conditionally) runs in its context only on the context's bars where that block runs there, with the context's own values deciding the condition.
- A dynamic or conditional request that resolves to the chart's own symbol and timeframe is evaluated in place, so its `ta.*` states only advance on the bars where it runs.
- `dynamic_requests = false` is accepted but does not forbid dynamic requests.
- Currency conversion, extended sessions and dividend adjustments.

## Realtime

How a script behaves on live data, following the "Execution model" and "Bar states" pages of the Pine v6 manual. Implemented in `Runtime::update(bar, confirmed)` (`crates/pine/src/runtime.rs`); tests in `crates/pine/tests/realtime.rs` (a reference model of the rules below compared with the runtime on every kind of update, and every runtime/library/drawing golden replayed with half of its bars arriving as ticks).

### Updates

- A host feeds each bar as zero or more **unconfirmed** updates (ticks: the bar so far) and one **confirmed** update (its close). History is a run of confirmed updates.
- **Rollback.** Every unconfirmed update starts from the state of the last confirmed bar: plain and `var` variables, history (`x[1]`), `ta.*` states, collections and objects, drawing objects and plots are recomputed and nothing is committed. The confirmed update commits. So after the close, plots, objects and the strategy report equal a historical run over the same bars.
- **`varip`** values are committed after every update, confirmed or not: scalars, collections and UDT objects held by a `varip` variable, `varip` fields of objects, `varip` variables inside user functions (per call site, like every function state) and drawing objects held by `varip` (directly, in a `varip` collection or field; an object created or moved by a tick then survives the next tick). On history, where each bar runs once, `varip` behaves like `var`.
- Also kept across ticks: `alert()` events and the "already fired on this bar" set (see [Alerts](#alerts)) and `log.*` messages already reported. A runtime error stops the script.
- **A bar that never gets its final update** is confirmed with its last values when the next bar arrives (the "elapsed realtime bar"). That closing execution runs (it counts for `varip`), but its output is discarded, so hosts that want closing values or `alert.freq_once_per_bar_close` events send every close explicitly.
- **A bar that only gets its close** (a bar backfilled after a gap) runs once, as a confirmed realtime bar.
- Bars older than the latest are an error; a host drops them.

### `barstate.*` and chart values

The start of **realtime** is the first bar that gets an unconfirmed update, or the bar after `Runtime::mark_realtime()` (for feeds that only send closes). Every update of that bar and of every later one is realtime, its closing update included.

| Flag | History | First tick | Further ticks | Close |
|---|---|---|---|---|
| `isrealtime` | false | true | true | true |
| `ishistory` | true | false | false | false |
| `isnew` | true | true | false | false (true if the close is the bar's only update) |
| `isconfirmed` | true | false | false | true |
| `islast` | the dataset's last bar | true | true | true (also on the implicit close of an elapsed bar) |
| `islastconfirmedhistory` | the dataset's last bar if it is closed (`ChartContext::last_bar_realtime = false`), else the bar before the forming one | false | false | false |
| `isfirst` | `bar_index == 0` | | | |

- `last_bar_index` / `last_bar_time`: the host's dataset (`ChartContext`), never before the bar being updated, so they follow the live bar as it advances; on the implicit close of an elapsed bar, that bar.
- `time` and `time_close`: the bar's open and its expected close (time-based charts only, so `time_close` is known on the open bar).
- `timenow`: the host clock (`ChartContext::now`), updated by the host on every update (the web chart passes its clock, the alerts runner the wall time of the update); without one, the bar's open time.

### Strategies on realtime bars

- `calc_on_every_tick = false` (default): unconfirmed updates do not run the script (their output has `na` plots and no events) and do not touch the broker; the close runs the bar once, exactly like history.
- `calc_on_every_tick = true`: every tick runs the script on the **committed** broker: orders placed on a tick and fills are final (never rolled back), while script variables still roll back. Each update walks the price path since the previous update: from the previous close through any new high or low (the nearer first) to the new close, so an order placed on one tick fills on a later tick. The first update of a bar walks the usual open/high/low/close path from the open. Ticks add no equity point; the close does.
- `calc_on_order_fills` is **not supported**: the setting is stored and the script runs once per update; no extra execution follows a fill (on history it would need a re-run after each fill along the intrabar path with the bar's final OHLC; on realtime, after each tick that fills). Scripts that read `strategy.position_size` right after an entry see it on the next bar (history) or the next tick (`calc_on_every_tick`).

### Hosts

- **Web chart** (`candela-chart`, `candela-wasm`, `apps/web`): history bars run confirmed and the last loaded bar runs unconfirmed (realtime starts there). Each WebSocket bar update is one engine call: `updateLastBar(…, closed)`, a tick runs the last bar unconfirmed (no recompute), `closed` runs its close, a newer bar confirms the previous one if its close never came. A `lagged` message, or a reconnect after the socket dropped (tab asleep, network down), reloads history and recomputes every indicator from scratch. Prepending older history also recomputes from scratch.
- **Server alerts** (`server/src/alerts`): the warm-up runs history confirmed and the latest bar as the forming one, with `last_bar_*`, `last_bar_realtime` and `timenow` set like on a chart; then every live update is fed with its `closed` flag. When the alert falls behind, intermediate ticks of a bar are coalesced (`varip` then counts fewer ticks). When updates were lost (the alert's receiver lagged, or the upstream provider reconnected) a Pine alert warms up again from history.
- **Recompute = reload.** A full recompute (chart reload, history paging, a lag or reconnect, a server restart) makes every bar historical again, like reloading a chart in Pine: `varip` values and anything that depended on the ticks seen so far start over from the history count, and elapsed realtime bars become history. **What survives a server restart:** the alert itself, its trigger log and its frequency state (the latest trigger's bar time and wall time, so it does not fire twice on a bar or within a minute); not the script's state, which is rebuilt by the warm-up.

## Drawing objects

Scripts create objects with `line.new`, `label.new`, `box.new`, `table.new`, `linefill.new` (and `chart.point.*` for coordinates); the chart draws the objects that exist after the latest update. Runtime: `crates/pine/src/drawing/`; rendering: `crates/chart/src/pine_objects/`.

### Supported

- **Types and calls:** `line`, `label`, `box`, `table`, `linefill`, `polyline` and `chart.point` as types (`var line l = na`, `line(na)`); every `*.new`, `*.set_*`, `*.get_*`, `*.copy` and `*.delete`; `table.cell`, `table.cell_set_*`, `table.clear`, `table.merge_cells`, `table.set_*`; `linefill.get_line1/2`; `polyline.new(points)` from an `array<chart.point>` (`na` elements are skipped); `chart.point.new/from_index/from_time/now/copy` and the fields `p.index`, `p.time`, `p.price`, which can also be assigned (`p.price := 1`). A `chart.point` is a value here: assigning a field changes that variable only, not other variables or array elements that got the same point (provisional). Method syntax works too (`l.set_x2(bar_index)` is `line.set_x2(l, bar_index)`).
- **Arrays of objects:** `line.all`, `label.all`, `box.all`, `table.all`, `linefill.all` and `polyline.all` return a new array of the objects that exist now, oldest first (changing that array does not create or delete objects). `array.new_line()`, `array.new_box()`, `array.new<chart.point>()` and the like hold handles like any other value.
- **Constants:** `xloc.*`, `yloc.*`, `extend.*`, `line.style_*` (solid, dotted, dashed, arrow_left/right/both), all 21 `label.style_*`, `size.*`, `text.align_*`, `text.wrap_*`, `text.format_*`, `font.family_*`, `position.*`.
- **Handles:** every object gets an id that is never reused. An `na` handle is a valid argument: setters do nothing, getters return `na`. A deleted object behaves the same way (it is not `na`, but it is gone).
- **Limits and garbage collection:** `max_lines_count`, `max_labels_count`, `max_boxes_count` (default 50, at most 500) and `max_polylines_count` (default 50, at most 100) from `indicator()`/`strategy()`. When a script creates one object too many, the oldest of that kind is deleted. Deleting a line also deletes its linefills; `linefill.new` on a pair that already has one replaces its colour.
- **Realtime bars:** objects follow the same rollback as `var` state. On an unconfirmed (tick) update the script works on a copy, so objects created or moved by a tick are dropped or moved back at the next tick, and only a confirmed bar keeps them. `var` objects persist and are usually moved with `set_*`.
- **x coordinates:** `xloc.bar_index` values are bar indices (the chart runs scripts from the first loaded bar, so `bar_index` is the chart's bar index) and may be at most 500 bars past the current bar (runtime error otherwise, as in Pine). `xloc.bar_time` values are UTC ms mapped onto the time axis; times between bars are interpolated and times past either end extrapolate with the bar interval.
- **Panes:** objects go to their indicator's pane, or to the price pane with `force_overlay = true`; everything is clipped to its pane. Tables are anchored to the pane by `position.*` (8 px from the edges), cell `width`/`height` are percent of the pane (0 = fit the text).
- **Tooltips:** `label.new(tooltip = ...)` and `table.cell(tooltip = ...)` show on mouse hover and after a tap on touch screens.
- **Output for hosts:** `Runtime::drawings()` returns a `Drawings` snapshot (serde, camelCase JSON, colours `"#RRGGBBAA"`, enum strings are the Pine constant values such as `"bar_time"` or `"triangleup"`), `Runtime::drawings_revision()` changes only when the objects changed. Web: `chart.indicatorDrawings(id)`, `chart.pineTooltipAt(x, y)` (contract in `crates/AGENTS.md`).

### Differences from TradingView (known)

- One font: `font.family_monospace` and `text.format_bold/italic` are accepted and kept in the output, but text is drawn in the chart's regular font. `label.style_text_outline` draws plain text.
- Objects do not extend the price scale's auto-scale; an object far outside the visible prices is simply clipped.
- Objects of all indicators are drawn above all plots (z-order between two indicators' plots and objects is not interleaved). Within one indicator: linefills, boxes, lines, polylines, labels, then tables on top.
- Text sizes are fixed pixel sizes (`size.tiny` 8, `small` 10, `normal` 12, `large` 16, `huge` 22), a number (`size = 14`) is used as it is; `size.auto` fits the text into a box and is `normal` elsewhere.

## Gradient fills (output contract)

`fill(plot1, plot2, top_value, bottom_value, top_color, bottom_color, title, display, fillgaps, editable)` and the same form with two hlines. The chart draws it (`crates/chart/src/plots.rs`, exact colours at every bar).

- `PlotInfo`: `kind` is `Fill` and the props have `gradient = true` (`PlotInfo::is_gradient()`), next to the usual `plot1`/`plot2` or `hline1`/`hline2`, `title`, `display`, `fillgaps`.
- `PlotPoint` per bar: `values = [top_value, bottom_value]` (prices, `NaN` for `na`) and `colors = [top_color, bottom_color]` (`None` for `na`).
- To draw: the filled area is still the one between the two plots. Its colour at price `p` is `top_color` at `top_value`, `bottom_color` at `bottom_value` and the linear mix (alpha included) in between; beyond the two values the nearer colour continues. `top_value` may be below `bottom_value`. Between two bars the chart mixes linearly along the area; between two hlines the gradient runs across the pane with the last bar's values. A bar with an `na` value or colour draws nothing.
- The one-colour form is unchanged: no values, `colors = [color]`, no `gradient` prop.

## Strategies

A script declared with `strategy()` runs like an indicator and additionally drives a simulated account. Fills are executed by `candela-paper` (exact `Decimal` money, margin and liquidation); the order semantics below live in `crates/pine/src/strategy/broker.rs`. Using any `strategy.*` function or variable in an `indicator()` is a compile error.

### Supported

- **Declaration:** every `strategy()` argument of v6 is accepted. Used: `initial_capital`, `currency` (a label only, no FX conversion), `default_qty_type` / `default_qty_value`, `pyramiding`, `commission_type` / `commission_value`, `slippage`, `margin_long` / `margin_short`, `process_orders_on_close`, `close_entries_rule`, `backtest_fill_limits_assumption`, `risk_free_rate`. `calc_on_every_tick` (see [Realtime](#realtime)). Stored but without effect: `calc_on_order_fills` (see [Realtime](#realtime)), `max_bars_back`, `use_bar_magnifier`, `fill_orders_on_standard_ohlc`, display arguments. The host can override the properties before the first bar (`Runtime::set_strategy_props`, `runStrategy(..., propsJson)`), like a "Properties" tab.
- **Orders:** `strategy.entry`, `strategy.order`, `strategy.exit`, `strategy.close`, `strategy.close_all`, `strategy.cancel`, `strategy.cancel_all`, with `limit`, `stop`, `oca_name` / `oca_type`, `comment*`, `alert_message` (ignored), `immediately`, `disable_alert` (ignored).
- **Risk:** every `strategy.risk.*` function; see [Risk rules](#risk-rules).
- **Helpers:** `strategy.default_entry_qty(fill_price)` (the default order size at that price, rounded down to the quantity step), `strategy.convert_to_account` / `convert_to_symbol` (return their argument: the account is in the symbol's currency), `strategy.opentrades.capital_held` (value of the open trades at the current price × their margin percent; `na` when both margins are 0).
- **Variables:** `strategy.position_size`, `position_avg_price`, `position_entry_name`, `equity`, `netprofit(_percent)`, `openprofit(_percent)`, `grossprofit(_percent)`, `grossloss(_percent)`, `max_drawdown(_percent)`, `max_runup(_percent)`, `closedtrades`, `opentrades`, `wintrades`, `losstrades`, `eventrades`, `initial_capital`, `avg_trade(_percent)`, `avg_winning_trade(_percent)`, `avg_losing_trade(_percent)`, `max_contracts_held_all/long/short`, `margin_liquidation_price`, and the constants `strategy.long/short`, `strategy.fixed/cash/percent_of_equity`, `strategy.commission.*`, `strategy.oca.*`, `strategy.direction.*`, `currency.*`.
- **Trade accessors:** every `strategy.closedtrades.*(trade_num)` and `strategy.opentrades.*(trade_num)` function (entry/exit id, price, time, bar index, comment, size, profit(_percent), commission, max run-up/drawdown(_percent)). An out-of-range `trade_num` gives `na`.

### Execution model

- **When orders fill.** Orders placed on a bar are processed from the next bar: market orders fill at its open. With `process_orders_on_close = true` they are also tried at the close of the bar that placed them, right after the script ran. `strategy.close(..., immediately = true)` / `close_all(immediately = true)` fill at the current close at once.
- **Intrabar path.** Like `candela-paper`: `open → nearer extreme → other extreme → close` (ties: high first). An order whose price is already crossed at the open fills at the open (gap); otherwise it fills at its own price when the path reaches it. Orders reached at the same point fill in the order they were created. `backtest_fill_limits_assumption = n` requires the price to move `n` ticks past a limit before it fills (still at the limit price).
- **Stop-limit** orders become limit orders once the stop is touched, and can fill later on the same path.
- **Exits** (`strategy.exit`) attach to each open trade of `from_entry` (all trades when empty), including trades opened earlier on the same bar, so an entry and its exit can fill in one bar. `profit`, `loss` and `trail_points` are ticks (`syminfo.mintick`) from the trade's entry price; `limit`, `stop` and `trail_price` are prices. A trailing stop activates when the price reaches the activation level and then trails `trail_offset` ticks behind the best price seen on the path. Each exit id closes a given trade at most once; `qty` / `qty_percent` take a part of the trade (rounded down to the quantity step), several exits on one trade reserve quantity in creation order. Calling `strategy.exit` again with the same id updates it.
- **Entries.** `strategy.entry` opposite to the position reverses it in one fill (its quantity plus the open position). `pyramiding` limits entries in the same direction (`0` and `1` both mean one); it is checked when the order is placed and again when it would fill. `strategy.order` ignores pyramiding and nets against the position, closing trades oldest first (FIFO); quantity beyond the position opens a new trade in the other direction.
- **Closing.** `strategy.close(id)` closes the open trades of entry `id`, oldest first (`qty` / `qty_percent` close part of them); its exit id is `"Close <id>"`. `close_all` uses `"Close all"`. `close_entries_rule` is stored; both `"FIFO"` and `"ANY"` close by entry id as described.
- **Sizing.** Without `qty`, `default_qty_type` decides: `strategy.fixed` (contracts), `strategy.cash` (money / close) or `strategy.percent_of_equity` (percent of the current equity / close), computed with the close of the bar that places the order. Computed sizes are rounded down to the quantity step: `1` for `syminfo.type` `stock`, `fund`, `dr`, `index` and `futures`, `0.00000001` otherwise (`StrategyProps.qtyStep` overrides it).
- **Costs.** `strategy.commission.percent` (of the fill value), `cash_per_contract`, `cash_per_order`. `slippage` (ticks) worsens market and stop fills, never limit fills.
- **Margin.** Leverage is `100 / margin_long` (or `margin_short`). An order the account cannot afford is dropped. When equity falls to half of the margin used (`candela-paper`'s maintenance level), the whole position is closed at that point of the path with exit id `"Margin call"`.
- **OCA groups.** `strategy.oca.cancel` cancels the other orders of the group when one fills; `strategy.oca.reduce` reduces them by the filled quantity; `strategy.oca.none` ignores the group.
- **Realtime.** By default (`calc_on_every_tick = false`) a strategy does not run on unconfirmed updates at all: it waits for the close, so a realtime run ends with the same report as a historical one. With `calc_on_every_tick = true` it runs on every tick and its orders are final; see [Realtime](#realtime).

### Risk rules

`allow_entry_in` and `max_position_size` limit entries. The other four stop trading: the broker cancels every order, closes the position and ignores all order calls while the block lasts. The closing fill has the rule's name as its id and comment.

| Rule | Broken when | Blocks | Fill id |
|---|---|---|---|
| `max_drawdown(value, type)` | equity falls by `value` (money, or percent) from its highest point of the run | for the rest of the run | `Max drawdown` |
| `max_intraday_loss(value, type)` | the same, from the highest equity of the trading day | until the next trading day | `Max intraday loss` |
| `max_intraday_filled_orders(count)` | `count` orders filled in the trading day | until the next trading day | `Max intraday filled orders` |
| `max_cons_loss_days(count)` | `count` trading days in a row ended with less equity than they started with | for the rest of the run | `Max consecutive loss days` |

Provisional details: the loss rules are checked along the intrabar path, and the position closes at the price where the limit is reached (at the open after a gap); a day without a change in equity ends a losing streak; a trading day is the calendar date of the bar's open in the exchange time zone (so an overnight futures session counts as two days).

### Differences from TradingView (known)

- No bar magnifier; the intrabar path is the fixed OHLC rule above.
- A margin call closes the whole position (TradingView closes only enough to restore margin).
- `close_entries_rule = "ANY"` behaves like `"FIFO"` for `strategy.close` (both by id); `strategy.order` and reversals always reduce FIFO.
- Exits stay attached while their entry order is pending and are removed at the end of a bar when they match neither an open trade nor a pending entry.
- The default quantity step comes from `syminfo.type`, not `syminfo.mincontract`.
- `currency` does not convert anything: the account is in the symbol's currency.

### Strategy tester report

`Runtime::strategy_report()` (and `runStrategy` in the web build) returns a `StrategyReport`: the effective properties, the performance summary in three columns (all, long, short), the list of trades (closed, then open), every fill (for chart markers: bar index, time, price, side, order id, qty, position after) and the equity curve with drawdown and buy & hold per bar. Definitions:

- A trade's profit includes the commission of its entry and exit; profit percent is relative to the entry value (`price × qty × point value`).
- A trade's run-up / drawdown is the best / worst price excursion along the intrabar path between its entry and exit fills, times qty and point value, without commission.
- Max drawdown / run-up are measured on the equity at each bar close, starting from the initial capital. Their percentages are the largest `drawdown / running peak` and `run-up / running trough`, measured independently of the money values.
- Sharpe and Sortino ratios use calendar-month (UTC) returns of that equity curve and a monthly risk-free rate of `risk_free_rate / 12`: Sharpe = `(mean − rf) / stdev` (population), Sortino = `(mean − rf) / sqrt(Σ min(0, r − rf)² / n)`. They need at least two months, else `null`.
- Buy & hold invests the initial capital at the first bar's close and holds it to the last close (no commission).
- Losses (`grossLoss`, `avgLosingTrade`, `largestLosingTrade`) are positive numbers. A value that is undefined (profit factor without losing trades, averages without trades) is `null`.

### Built-in strategies

The library ships three example strategies written by us (category `"Strategies"`): `ma_cross` (SMA 9/21 crossover, always in the market), `rsi_reversion` (long when RSI 14 comes back above 30, out above 70, 5 % stop) and `breakout` (stop orders at the 20-bar high/low, reversing).

## Alerts

The runtime only **reports** alerts; delivering them (ntfy, Web Push, UnifiedPush, email) and the frequency the user picks for an alert is the server's job. Code: `crates/pine/src/alert.rs` (types and placeholder formatting) and `src/runtime.rs`.

### `alertcondition(condition, title, message)`

- Allowed in the **global scope only** (a compile error in `if` blocks, loops and functions), like `plot()`. `condition` is a `series bool`; `title` and `message` are `const string` (default `""`).
- Metadata: `ScriptInfo::alert_conditions` (`AlertConditionInfo { id, title, message, span }`), numbered in source order, so an id is stable as long as the source does not change. In the web build: `compilePine(...).alertConditions`.
- Values: `ScriptOutput::alert_conditions[id]` on **every** update, confirmed or not (`na` is `false`). They are raw: nothing is remembered between updates, so "only once / once per bar / once per bar close / at most once per minute" is applied by the host.
- Also accepted in strategies.

### `alert(message, freq)`

- Allowed anywhere (`if` blocks, loops, functions). `message` is a `series string` (`na` gives `""`); it is always evaluated, so stateful calls inside it (`str.tostring(ta.rsi(close, 14))`) advance normally. `freq` is an `input string`: `alert.freq_once_per_bar` (default), `alert.freq_once_per_bar_close` or `alert.freq_all` (string values `"once_per_bar"`, `"once_per_bar_close"`, `"all"`). A literal that is not one of them is a compile error; an invalid input value is a runtime error.
- Triggered calls are reported in `ScriptOutput::alerts` (`AlertEvent { message, freq, span }`), in call order:
  - `freq_all`: every call on every update, confirmed or not (a loop can report several events per update).
  - `freq_once_per_bar`: the first call during a bar, on whichever update it happens (a realtime tick or the close). Later updates of the same bar don't report it again. It is tracked **per call instance**: an `alert()` inside a user function counts separately for each place the function is called from. (Candela's choice: the Pine reference doesn't say how calls share the limit.)
  - `freq_once_per_bar_close`: only calls made on the confirmed (closing) update of the bar, evaluated with the closing values.
- **Realtime rollback.** An event from an unconfirmed update is reported for that update and is final (it was sent). Its message is computed from that update's provisional state, and nothing it read is committed: `var`, history and `ta.*` states still roll back. Only the "already fired on this bar" set survives between updates of a bar, like `varip`. An update that fails with a runtime error reports and marks nothing.
- **Bar confirmation.** `Runtime::update` confirms a pending bar implicitly when a newer bar arrives, but that implicit run's output, alerts included, is discarded. A host that needs `freq_once_per_bar_close` events or the closing values of `alertcondition()` must feed every bar with `confirmed = true` once it closes.
- `alert()` messages are delivered as they are; placeholders are not expanded in them.

### Message placeholders

`format_alert_message(template, &AlertPlaceholders)` is a pure function the server calls with values from `Runtime::alert_placeholders(bar, output, timenow_ms)` (or its own). The web build exposes it as `formatAlertMessage`.

| Placeholder | Value |
|---|---|
| `{{ticker}}`, `{{exchange}}` | `syminfo.ticker`, `syminfo.prefix` |
| `{{interval}}` | the chart timeframe in Pine notation (`1`, `60`, `D`, `W`, …) |
| `{{open}}`, `{{high}}`, `{{low}}`, `{{close}}`, `{{volume}}` | the bar's values |
| `{{time}}` | bar open time, ISO 8601 UTC (`2024-01-01T00:00:00Z`) |
| `{{timenow}}` | the time the host passes in (when the alert fired), same format |
| `{{plot_N}}` | value of the N-th plot (from 0): outputs with values in source order (`plot`, `plotshape`, `plotchar`, `plotarrow`; `plotcandle`/`plotbar` give their close). `hline`, `fill`, `bgcolor`, `barcolor` are not counted |
| `{{plot("title")}}` | the first such plot with that title (single quotes work too) |

Numbers use the shortest form that reads back exactly (`100.7`, `1961`, `0.3333333333333333`), `na` is `NaN`. Placeholder names are case-sensitive, and spaces inside the braces are ignored. Anything else is left in the message unchanged, for example `{{strategy.order.action}}`, `{{strategy.order.contracts}}`, `{{strategy.position_size}}`, `{{syminfo.currency}}`, a `{{plot_N}}` past the last plot or an unknown plot title.

### Not supported yet

- **Strategy order-fill alerts.** `strategy.*` fills produce no alert events. `alert_message` and `disable_alert` are accepted and ignored, and the `{{strategy.order.*}}` / `{{strategy.position_size}}` placeholders stay verbatim. This needs fill events from the broker with per-order messages.
- `alert()` and `alertcondition()` calls inside a `request.security` expression: the requested context runs them, but its alerts are discarded (only the chart's own calls fire).

## Collections, types, methods and enums

Implemented in `crates/pine/src/collections/` (heap, operation table, execution, linear algebra) and `crates/pine/src/check/coll.rs` (type checking). Tests: `tests/collections.rs` (exact values) and the runtime goldens `run_arrays`, `run_matrix`, `run_maps`, `run_udt`, `run_enums_methods`, `run_pivot_array`, `run_rolling_window`, `run_zone_tracker`, `run_udt_series_defaults`, `type_error_collections`; field defaults in `tests/udt_defaults.rs`.

### Supported

- **`array.*`:** every function of the v6 reference, including `new<T>()`, `new_*`, `from`, the statistics (`avg`, `median`, `mode`, `stdev`, `variance`, `covariance`, `percentile_*`, `percentrank`, `standardize`, …), search (`indexof`, `binary_search*`, …), `sort`/`sort_indices` with `order.ascending`/`order.descending`, `slice`, `every`/`some`. Elements may be any type, including UDTs and other collections.
- **`matrix.*`:** the whole namespace, including `mult` (by a matrix, an array or a scalar), `inv`, `pinv`, `det`, `rank`, `eigenvalues`, `eigenvectors`, `transpose`, `kron`, `pow`, `trace` and the `is_*` predicates.
- **`map.*`:** `new<K, V>`, `put`, `get`, `contains`, `remove`, `keys`, `values`, `size`, `clear`, `copy`, `put_all`. Keys are `int`, `float`, `bool`, `string`, `color` or an enum.
- **`str.split(string, separator)`** returns an `array<string>`; an empty separator splits into characters, and an `na` string gives an `na` array.
- **Method syntax** for every collection function (`a.push(x)`), for built-in namespaces with a receiver type (`s.length()` on strings), and on built-in variables (`close.f()`).
- **`for x in arr`**, **`for [i, x] in arr`**, **`for [k, v] in m`** (maps) and **`for row in mat`** (rows as new arrays). The loop walks a snapshot taken when it starts.
- **User-defined types:** `type` with field types and default values (a literal, a constant, or a built-in variable such as `bar_index`, `time` or `close`; see [Semantics](#semantics)), `T.new(...)` (positional or named arguments; missing fields take their default or `na`), field access and assignment (`p.x := 1`, `p.x += 1`), nested and self-referential types, `na` objects, `obj.copy()` / `T.copy(obj)` (shallow), objects in collections, `varip` fields.
- **Methods:** `method` on user and built-in types, overloads selected by the parameter types (exact match first, then `int`→`float` promotion), user methods that override a built-in method name. User functions can be overloaded the same way.
- **Enums:** `enum` with optional titles, `Enum.member`, comparison, `switch`, enum map keys, `str.tostring(member)` (the title, or the member name if none), `input.enum(Enum.member, ...)` (shown to hosts as a string input whose options are the member titles).
- **`export`** of types, enums, functions and methods from libraries (see [Libraries](#libraries)).

### Semantics

- **Field defaults.** As in the v6 manual, a field's default is "only a literal value or a compatible built-in variable". A literal or constant expression is folded once. A built-in variable (`int loc = bar_index`, `int t = time`, `float c = close`, `string s = syminfo.ticker`) is read each time `T.new()` leaves that field out, in the bar and context that create the object: inside functions, methods and loops, inside `request.security` (the requested bar), and on realtime ticks (rolled back with the object). An explicit argument replaces the default, which is then not read. `copy()` copies the stored values, so a copy keeps the creating bar's `loc`. Stateful variables such as `ta.obv` get one state per `T.new` call site, like a `ta.*` call written there. An `int` variable may fill a `float` field. Function calls (`ta.sma(close, 10)`, user functions, `input.*`), user variables and other expressions (`close[1]`, `high - low`) are compile errors that say what is allowed.
- **Reference semantics.** Collections and objects are references: assigning one to another variable or passing it to a function shares it. `a[1]` on a collection variable is the reference the variable held on the previous bar, so for a `var` collection it is the same object.
- **Rollback.** Collections and objects created or changed during an unconfirmed (realtime) update are discarded when the next tick arrives, like `var` variables. `varip` collections, and `varip` fields of objects, keep their tick updates.
- **Indices.** Negative indices count from the end (`a.get(-1)` is the last element). Out-of-range access is a runtime error: `Index 5 is out of bounds. Array size is 3`. Using an `na` collection is a runtime error (`Cannot call array methods when the ID of array is 'na'`), and so is reading a field of an `na` object.
- **Limits.** 100 000 elements per array or matrix and 50 000 pairs per map, with Pine's error messages.
- **`slice`** returns a view: writes to it change the original array, and `to` is exclusive (as in `fill`, `submatrix` and `remove` ranges).
- **Statistics** skip `na` elements. `median`, `avg`, `stdev`, `variance` and `percentile_linear_interpolation` return `float`. `mode` returns the smallest of equally frequent values. `percentile_nearest_rank` uses rank `ceil(p/100·n)`; `percentile_linear_interpolation` interpolates at position `p/100·(n−1)`. `percentrank(id, i)` is the share of the other elements that are less than or equal to element `i`, in percent.
- **Sorting** puts `na` last when ascending and first when descending. `binary_search_leftmost` returns the index of the last element below the value when it is not found (−1 if none); `binary_search_rightmost` returns the index of the first element above it.
- **Maps** keep insertion order; `put` on an existing key keeps its position and returns the previous value (`na` for a new key); `remove` returns the removed value or `na`.
- **Linear algebra.** `inv` of a singular matrix returns a matrix of `na`. `eigenvalues` are sorted in descending order and `eigenvectors` are unit-length columns in the same order, each with its largest component positive. Symmetric matrices use the Jacobi method; other matrices use shifted QR, and only real eigenvalues are reported exactly (a complex pair gives its real part).
- **Memory.** Unreachable collections and objects are freed after confirmed bars, so per-bar allocations do not grow memory.

### Not supported yet

| Feature | Error |
|---|---|
| Sorting arrays of objects (no sort field in v6 either) | `'array.sort' needs elements of type int, float or string, but the array holds 'P'` |
| Complex eigenvalues | none: the real part is returned |

## Libraries

A library is a script declared with `library(title, overlay, dynamic_requests)` that exports functions, methods, types, enums and constants. Other scripts use it with `import <user>/<Title>/<version> [as alias]`. Libraries are stored and versioned on the server ([api-scripts.md](api-scripts.md)): publishing a library script makes `<user>/<Title>/<n+1>`, every version stays importable and never changes, and other users may import it only while its owner has it **published**.

### Language rules (from the Pine v6 manual)

- `title` is required: ASCII letters, digits and `_`, not starting with a digit. It is the library's name in import paths and the default alias. `overlay` (default `false`) and `dynamic_requests` (default `true`) are accepted; `dynamic_requests` has no effect (requests with `series` arguments always work).
- A library must export at least one item. `export f(...) =>`, `export method m(...) =>`, `export type T`, `export enum E` and `export const int N = 14` (constants of type `int`, `float`, `bool`, `color` or `string` only).
- Every parameter of an exported function must declare its type; qualifiers may be `simple` or `series` (not `const`). An unqualified parameter is checked as `series`, else as `simple`. Exported functions cannot call `input.*`.
- Code outside exported items (inputs, plots, helpers) runs only when the library itself is on the chart (its demo); importing scripts get the exported items and the global variables they use.
- `import user/Name/3` makes the namespace `Name`; `as alias` picks another. Use it as `alias.f()`, `alias.Type.new()`, `alias.Enum.member`, `alias.CONSTANT` and `obj.method()` for exported methods. Two imports with the same namespace, or an alias that is a built-in namespace (`ta`, `math`, …), are errors.
- Libraries can import other libraries, including older versions of themselves; circular imports are an error (`Circular import: a/A/1 -> b/B/1 -> a/A/1`). At most 64 libraries per script.
- v4/v5 libraries are upgraded like any other script before they are imported.

### Engine

- `candela_pine::compile_with(src, &resolver)` compiles with a host-provided `LibraryResolver` (`source(&LibraryPath) -> Result<String, String>`); the crate does no I/O. `compile(src)` uses `NoLibraries`, so imports fail with `Cannot import 'a/B/1': libraries are not available here`. `imports(src)` lists the import statements (for hosts that fetch sources first), `ScriptInfo::library` the declaration and exports (signature and `//@function` docs) of a compiled library.
- Each library is checked once per compile in its own module: its names are prefixed internally, so its helpers never clash with the importing script or other libraries.
- **Errors point into the importing script.** A problem inside a library is reported on its `import` statement as `In library 'alice/Geo/1', line 12:5: …`; runtime errors in library code (e.g. an index out of bounds) also point at the import. Unknown paths: `Cannot import 'alice/Geo/9': library not found` (the web app shows the server's reason, e.g. `not found, or not published by its owner`). Using something that is not exported: `'helper' is not exported by the library 'alice/Geo/1'`.
- **Hosts:** the web app resolves imports through `POST /api/v1/libraries/resolve` and passes the sources to candela-wasm (`setPineLibraries`); the server's alerts resolve them when an alert is saved and keep those sources, so an alert keeps working when a library is unpublished.

## Non-goals

- Bit-exact reproduction of TradingView rendering. Numerical results must match the documented semantics, and visuals must match the chart's own style.
- Pine's runtime limits are kept as safety limits (loop iteration caps, max bars back, execution time budget per bar) so scripts can't hang the server.

## Built-in `ta.*` priority list (for `candela-ta`)

`sma, ema, rma, wma, vwma, swma, hma, alma, linreg, rsi, macd, stoch, cci, mfi, mom, roc, tr, atr, bb, bbw, kc, kcw, dmi, adx (via dmi), supertrend, sar, vwap, obv (via cum), cum, change, highest, lowest, highestbars, lowestbars, crossover, crossunder, cross, rising, falling, pivothigh, pivotlow, valuewhen, barssince, stdev, variance, dev, median, percentrank, correlation, cog, wpr, tsi`.
