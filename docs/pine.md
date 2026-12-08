# Pine Script support scope

Candela implements a **Pine Script v6 compatible** interpreter from scratch (`crates/pine`). The aim is that typical open-source community indicators and strategies run unmodified. Behaviour is based on the public Pine Script v6 language reference and user manual; no TradingView code is used.

## How scripts get in

1. Paste the source into the Pine editor.
2. Upload a `.pine` / `.txt` file.
3. Import from a URL: GitHub file, raw URL or Gist. In M1 the web app fetches it in the browser (`raw.githubusercontent.com` and the Gist API allow CORS); a server-side fetch can come later for hosts without CORS.
4. Built-in library: popular indicators reimplemented in Pine and shipped with Candela.

**Not supported:** fetching scripts from tradingview.com (no public API; automated access breaks their terms) and protected or invite-only scripts (their source is not available).

Older versions: `//@version=5` scripts are accepted where semantics match v6. v4 and earlier get a clear error with a "convert" hint (a converter may come later).

## Phases

**Phase 1: indicators** (M1)
- Lexer with Pine's indentation, line-wrapping and comment rules; parser to AST; source spans for errors.
- Types: `int`, `float`, `bool`, `string`, `color`, `na`; qualifiers `const`/`input`/`simple`/`series`; type inference and qualifier checking with readable errors.
- Execution model: run once per bar, series history (`x[n]`), `var` / `varip`, `na` propagation, `nz`, `fixnan`.
- Control flow: `if`, `switch`, `for`, `for…in`, `while`, `break`, `continue`, ternaries, user functions (with per-call-site series state), tuples, `=>` lambdas in functions.
- Namespaces: `math.*`, `ta.*` (backed by `candela-ta`), `str.*`, `color.*`, `input.*`, `timeframe.*`, `syminfo.*`, `bar_index`, `time`, `open/high/low/close/volume/hl2/hlc3/ohlc4/hlcc4`.
- Output: `indicator()`, `plot`, `plotshape`, `plotchar`, `plotarrow`, `plotcandle`, `plotbar`, `hline`, `fill`, `bgcolor`, `barcolor`.

**Phase 2: drawings and strategies** (M2)
- `line.*`, `label.*`, `box.*`, `table.*`, `polyline.*`, `linefill.*`, with `max_*_count` limits.
- `strategy()` and `strategy.*` (entries, exits, orders, `strategy.position_*`, `strategy.opentrades.*`, commission and slippage settings) executed through `candela-paper`'s simulator; strategy tester report (overview, performance summary, list of trades).
- `alert()` and `alertcondition()`.

**Phase 3: advanced** (M5)
- `request.security` (multi-timeframe and other symbols), `request.security_lower_tf`, `timeframe.change`, `session.*`.
- `array.*`, `matrix.*`, `map.*`, user-defined types (`type`), methods, enums, `import` of libraries (from the user's script library).
- `barstate.*` real-time semantics (`isrealtime`, `isconfirmed`, rollback of `var` on unconfirmed bars, `varip`).

## Non-goals

- Bit-exact reproduction of TradingView rendering. Numerical results must match the documented semantics, and visuals must match the chart's own style.
- Pine's runtime limits are kept as safety limits (loop iteration caps, max bars back, execution time budget per bar) so scripts can't hang the server.

## Built-in `ta.*` priority list (for `candela-ta`)

`sma, ema, rma, wma, vwma, swma, hma, alma, linreg, rsi, macd, stoch, cci, mfi, mom, roc, tr, atr, bb, bbw, kc, kcw, dmi, adx (via dmi), supertrend, sar, vwap, obv (via cum), cum, change, highest, lowest, highestbars, lowestbars, crossover, crossunder, cross, rising, falling, pivothigh, pivotlow, valuewhen, barssince, stdev, variance, dev, median, percentrank, correlation, cog, wpr, tsi`.
