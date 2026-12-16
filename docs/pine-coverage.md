# Pine Script v6 coverage

Every built-in variable, constant, function and keyword of the public Pine Script v6 reference, grouped by namespace, with its status in Candela. Behaviour follows the public reference and migration guides; known differences are in the notes column and in [pine.md](pine.md). The registry part of this list was generated from `candela_pine`'s built-in table; keep it in step when you add built-ins.

| Status | Meaning |
|---|---|
| done | Implemented before M3.5. |
| this PR | Added by the M3.5 built-in gaps work (`pine/builtins-upgrade`). |
| drawings | M3.5 drawing objects session: `line`, `label`, `box`, `table`, `polyline`, `linefill`, `chart.point`. |
| collections | M3.5 collections session: arrays, matrices, maps, user-defined types, methods, enums. |
| wave 2 | Pine compatibility wave 2: `request.security*`, `ticker.*`, libraries (`import`/`export`), realtime rollback of `varip`/`barstate` on the live server feed. |
| follow-up | Not owned by a session yet. |
| no data | Not possible: Candela has no data source for it (fundamentals, economic and alternative data). Variables are `na`; functions are a compile error that says so. |

Anything not done is a compile error that names the missing feature, at its location. Pine v4 and v5 scripts are upgraded to v6 automatically; see [pine.md](pine.md#v4-and-v5-scripts).

## Keywords and language

| Item | Status | Notes |
|---|---|---|
| `//@version=6` | done | no annotation also means v6 |
| `//@version=4`, `//@version=5` | this PR | upgraded to v6 on load; v3 and older are an error |
| `indicator()`, `strategy()` | done |  |
| `study()` (v4) | this PR | upgraded to `indicator()` |
| `library()`, `import`, `export` | wave 2 |  |
| `var`, `varip` | done |  |
| `if`/`else`, `switch`, `?:` | done |  |
| `for … to … by`, `while`, `break`, `continue` | done |  |
| `for … in` over tuples | done |  |
| `for … in` over arrays and maps | collections |  |
| `and`, `or`, `not` | done | numbers are not conditions in v6; upgraded v4/v5 code gets `bool()` |
| `const`, `input`, `simple`, `series` | done |  |
| `int`, `float`, `bool`, `color`, `string` and their casts | done |  |
| `line`, `label`, `box`, `table`, `polyline`, `linefill`, `chart.point` types | drawings |  |
| `array<T>`, `matrix<T>`, `map<K, V>`, `T[]` | collections |  |
| `type`, `method`, `enum` | collections |  |
| `na`, `true`, `false`, `#RRGGBB[AA]` | done |  |
| History `x[n]`, tuples, user functions | done |  |

## Global (no namespace)

| Name | Kind | Status | Notes |
|---|---|---|---|
| `alert` | function | done |  |
| `alertcondition` | function | done |  |
| `bar_index` | variable | done |  |
| `barcolor` | function | done |  |
| `bgcolor` | function | done |  |
| `bool` | function | done |  |
| `close` | variable | done |  |
| `color` | function | done |  |
| `dayofmonth` | function | this PR |  |
| `dayofmonth` | variable | this PR |  |
| `dayofweek` | function | this PR |  |
| `dayofweek` | variable | this PR |  |
| `fill` | function | done |  |
| `fixnan` | function | done |  |
| `float` | function | done |  |
| `high` | variable | done |  |
| `hl2` | variable | done |  |
| `hlc3` | variable | done |  |
| `hlcc4` | variable | done |  |
| `hline` | function | done |  |
| `hour` | function | this PR |  |
| `hour` | variable | this PR |  |
| `indicator` | function | done |  |
| `input` | function | done |  |
| `int` | function | done |  |
| `last_bar_index` | variable | this PR | from the chart (last loaded bar) |
| `last_bar_time` | variable | this PR | from the chart (last loaded bar) |
| `low` | variable | done |  |
| `max_bars_back` | function | this PR | accepted; no effect (history is not limited per series) |
| `minute` | function | this PR |  |
| `minute` | variable | this PR |  |
| `month` | function | this PR |  |
| `month` | variable | this PR |  |
| `na` | function | done |  |
| `nz` | function | done |  |
| `ohlc4` | variable | done |  |
| `open` | variable | done |  |
| `plot` | function | done |  |
| `plotarrow` | function | done |  |
| `plotbar` | function | done |  |
| `plotcandle` | function | done |  |
| `plotchar` | function | done |  |
| `plotshape` | function | done |  |
| `second` | function | this PR |  |
| `second` | variable | this PR |  |
| `strategy` | function | done |  |
| `string` | function | done |  |
| `time` | function | done | this PR adds `time(timeframe, session, timezone, bars_back)` |
| `time` | variable | done | this PR adds `time(timeframe, session, timezone, bars_back)` |
| `time_close` | function | this PR |  |
| `time_close` | variable | this PR |  |
| `time_tradingday` | variable | this PR |  |
| `timenow` | variable | this PR | host clock; the bar time when the host has none |
| `timestamp` | function | this PR |  |
| `volume` | variable | done |  |
| `weekofyear` | function | this PR |  |
| `weekofyear` | variable | this PR |  |
| `year` | function | this PR |  |
| `year` | variable | this PR |  |
| `fill(plot, plot, top_value, bottom_value, top_color, bottom_color)` | function | follow-up | gradient fill; needs renderer support. The plot/hline forms are done |

## `ta`

| Name | Kind | Status | Notes |
|---|---|---|---|
| `ta.accdist` | variable | this PR |  |
| `ta.alma` | function | done |  |
| `ta.atr` | function | done |  |
| `ta.barssince` | function | done |  |
| `ta.bb` | function | done |  |
| `ta.bbw` | function | done |  |
| `ta.cci` | function | done |  |
| `ta.change` | function | done |  |
| `ta.cmo` | function | this PR |  |
| `ta.cog` | function | done |  |
| `ta.correlation` | function | done |  |
| `ta.cross` | function | done |  |
| `ta.crossover` | function | done |  |
| `ta.crossunder` | function | done |  |
| `ta.cum` | function | done |  |
| `ta.dev` | function | done |  |
| `ta.dmi` | function | done |  |
| `ta.ema` | function | done |  |
| `ta.falling` | function | done |  |
| `ta.highest` | function | done |  |
| `ta.highestbars` | function | done |  |
| `ta.hma` | function | done |  |
| `ta.iii` | variable | this PR |  |
| `ta.kc` | function | done |  |
| `ta.kcw` | function | done |  |
| `ta.linreg` | function | done |  |
| `ta.lowest` | function | done |  |
| `ta.lowestbars` | function | done |  |
| `ta.macd` | function | done |  |
| `ta.max` | function | this PR |  |
| `ta.median` | function | done |  |
| `ta.mfi` | function | done |  |
| `ta.min` | function | this PR |  |
| `ta.mode` | function | this PR |  |
| `ta.mom` | function | done |  |
| `ta.nvi` | variable | this PR |  |
| `ta.obv` | variable | done |  |
| `ta.percentile_linear_interpolation` | function | this PR |  |
| `ta.percentile_nearest_rank` | function | this PR |  |
| `ta.percentrank` | function | done |  |
| `ta.pivothigh` | function | done |  |
| `ta.pivotlow` | function | done |  |
| `ta.pvi` | variable | this PR |  |
| `ta.pvt` | variable | this PR |  |
| `ta.range` | function | this PR |  |
| `ta.rci` | function | this PR |  |
| `ta.rising` | function | done |  |
| `ta.rma` | function | done |  |
| `ta.roc` | function | done |  |
| `ta.rsi` | function | done |  |
| `ta.sar` | function | done |  |
| `ta.sma` | function | done |  |
| `ta.stdev` | function | done |  |
| `ta.stoch` | function | done |  |
| `ta.supertrend` | function | done |  |
| `ta.swma` | function | done |  |
| `ta.tr` | function | done |  |
| `ta.tr` | variable | done |  |
| `ta.tsi` | function | done |  |
| `ta.valuewhen` | function | done |  |
| `ta.variance` | function | done |  |
| `ta.vwap` | function | done |  |
| `ta.vwap` | variable | done |  |
| `ta.vwma` | function | done |  |
| `ta.wad` | variable | this PR |  |
| `ta.wma` | function | done |  |
| `ta.wpr` | function | done |  |
| `ta.wvad` | variable | this PR |  |
| `ta.pivot_point_levels` | function | collections | returns an array |

## `math`

| Name | Kind | Status | Notes |
|---|---|---|---|
| `math.abs` | function | done |  |
| `math.acos` | function | done |  |
| `math.asin` | function | done |  |
| `math.atan` | function | done |  |
| `math.avg` | function | done |  |
| `math.ceil` | function | done |  |
| `math.cos` | function | done |  |
| `math.e` | constant | done |  |
| `math.exp` | function | done |  |
| `math.floor` | function | done |  |
| `math.log` | function | done |  |
| `math.log10` | function | done |  |
| `math.max` | function | done |  |
| `math.min` | function | done |  |
| `math.phi` | constant | done |  |
| `math.pi` | constant | done |  |
| `math.pow` | function | done |  |
| `math.random` | function | this PR | deterministic: seeded per call site |
| `math.round` | function | done |  |
| `math.round_to_mintick` | function | done |  |
| `math.rphi` | constant | done |  |
| `math.sign` | function | done |  |
| `math.sin` | function | done |  |
| `math.sqrt` | function | done |  |
| `math.sum` | function | done |  |
| `math.tan` | function | done |  |
| `math.todegrees` | function | done |  |
| `math.toradians` | function | done |  |

## `str`

| Name | Kind | Status | Notes |
|---|---|---|---|
| `str.contains` | function | done |  |
| `str.endswith` | function | done |  |
| `str.format` | function | done | this PR: `{0,number,#.##}`, `percent`, `integer`, `currency`, `date`/`time` subformats |
| `str.format_time` | function | this PR |  |
| `str.length` | function | done |  |
| `str.lower` | function | done |  |
| `str.match` | function | this PR |  |
| `str.pos` | function | done |  |
| `str.repeat` | function | done |  |
| `str.replace` | function | done |  |
| `str.replace_all` | function | done |  |
| `str.startswith` | function | done |  |
| `str.substring` | function | done |  |
| `str.tonumber` | function | done |  |
| `str.tostring` | function | done |  |
| `str.trim` | function | done |  |
| `str.upper` | function | done |  |
| `str.split` | function | collections | returns an array |

## `color`

| Name | Kind | Status | Notes |
|---|---|---|---|
| `color.aqua` | constant | done |  |
| `color.b` | function | done |  |
| `color.black` | constant | done |  |
| `color.blue` | constant | done |  |
| `color.from_gradient` | function | done |  |
| `color.fuchsia` | constant | done |  |
| `color.g` | function | done |  |
| `color.gray` | constant | done |  |
| `color.green` | constant | done |  |
| `color.lime` | constant | done |  |
| `color.maroon` | constant | done |  |
| `color.navy` | constant | done |  |
| `color.new` | function | done |  |
| `color.olive` | constant | done |  |
| `color.orange` | constant | done |  |
| `color.purple` | constant | done |  |
| `color.r` | function | done |  |
| `color.red` | constant | done |  |
| `color.rgb` | function | done |  |
| `color.silver` | constant | done |  |
| `color.t` | function | done |  |
| `color.teal` | constant | done |  |
| `color.white` | constant | done |  |
| `color.yellow` | constant | done |  |

## `input`

| Name | Kind | Status | Notes |
|---|---|---|---|
| `input.bool` | function | done |  |
| `input.color` | function | done |  |
| `input.float` | function | done |  |
| `input.int` | function | done |  |
| `input.price` | function | this PR |  |
| `input.session` | function | this PR |  |
| `input.source` | function | done |  |
| `input.string` | function | done |  |
| `input.symbol` | function | this PR | free text; other symbols are used by `request.security` (wave 2) |
| `input.text_area` | function | this PR | multi-line field |
| `input.time` | function | this PR | datetime field (UTC) |
| `input.timeframe` | function | done |  |
| `input.enum` | function | collections | needs enums |

## `timeframe`

| Name | Kind | Status | Notes |
|---|---|---|---|
| `timeframe.change` | function | this PR |  |
| `timeframe.from_seconds` | function | this PR |  |
| `timeframe.in_seconds` | function | this PR |  |
| `timeframe.isdaily` | variable | done |  |
| `timeframe.isdwm` | variable | done |  |
| `timeframe.isintraday` | variable | done |  |
| `timeframe.isminutes` | variable | done |  |
| `timeframe.ismonthly` | variable | done |  |
| `timeframe.isseconds` | variable | done |  |
| `timeframe.isticks` | variable | this PR |  |
| `timeframe.isweekly` | variable | done |  |
| `timeframe.main_period` | variable | this PR |  |
| `timeframe.multiplier` | variable | done |  |
| `timeframe.period` | variable | done | v6 notation (`"1D"`, not `"D"`) |

## `barstate`

| Name | Kind | Status | Notes |
|---|---|---|---|
| `barstate.isconfirmed` | variable | done |  |
| `barstate.isfirst` | variable | done |  |
| `barstate.ishistory` | variable | this PR |  |
| `barstate.islast` | variable | this PR |  |
| `barstate.islastconfirmedhistory` | variable | this PR |  |
| `barstate.isnew` | variable | this PR |  |
| `barstate.isrealtime` | variable | this PR | true on live ticks; realtime rollback of `varip` on the server feed is wave 2 |

## `session`

| Name | Kind | Status | Notes |
|---|---|---|---|
| `session.extended` | constant | this PR |  |
| `session.isfirstbar` | variable | this PR |  |
| `session.isfirstbar_regular` | variable | this PR |  |
| `session.islastbar` | variable | this PR |  |
| `session.islastbar_regular` | variable | this PR |  |
| `session.ismarket` | variable | this PR |  |
| `session.ispostmarket` | variable | this PR | always false (no extended-hours sessions yet) |
| `session.ispremarket` | variable | this PR | always false (no extended-hours sessions yet) |
| `session.regular` | constant | this PR |  |

## `syminfo`

| Name | Kind | Status | Notes |
|---|---|---|---|
| `syminfo.basecurrency` | variable | done |  |
| `syminfo.country` | variable | no data | returns `na` |
| `syminfo.currency` | variable | done |  |
| `syminfo.current_contract` | variable | no data | returns `na` |
| `syminfo.description` | variable | done |  |
| `syminfo.employees` | variable | no data | returns `na` |
| `syminfo.expiration_date` | variable | no data | returns `na` |
| `syminfo.industry` | variable | no data | returns `na` |
| `syminfo.isin` | variable | no data | returns `na` |
| `syminfo.main_tickerid` | variable | this PR |  |
| `syminfo.mincontract` | variable | this PR |  |
| `syminfo.minmove` | variable | this PR |  |
| `syminfo.mintick` | variable | done |  |
| `syminfo.pointvalue` | variable | done |  |
| `syminfo.prefix` | variable | done |  |
| `syminfo.pricescale` | variable | this PR |  |
| `syminfo.recommendations_buy` | variable | no data | returns `na` |
| `syminfo.recommendations_buy_strong` | variable | no data | returns `na` |
| `syminfo.recommendations_date` | variable | no data | returns `na` |
| `syminfo.recommendations_hold` | variable | no data | returns `na` |
| `syminfo.recommendations_sell` | variable | no data | returns `na` |
| `syminfo.recommendations_sell_strong` | variable | no data | returns `na` |
| `syminfo.recommendations_total` | variable | no data | returns `na` |
| `syminfo.root` | variable | this PR |  |
| `syminfo.sector` | variable | no data | returns `na` |
| `syminfo.session` | variable | done |  |
| `syminfo.shareholders` | variable | no data | returns `na` |
| `syminfo.shares_outstanding_float` | variable | no data | returns `na` |
| `syminfo.shares_outstanding_total` | variable | no data | returns `na` |
| `syminfo.target_price_average` | variable | no data | returns `na` |
| `syminfo.target_price_date` | variable | no data | returns `na` |
| `syminfo.target_price_estimates` | variable | no data | returns `na` |
| `syminfo.target_price_high` | variable | no data | returns `na` |
| `syminfo.target_price_low` | variable | no data | returns `na` |
| `syminfo.target_price_median` | variable | no data | returns `na` |
| `syminfo.ticker` | variable | done |  |
| `syminfo.tickerid` | variable | done |  |
| `syminfo.timezone` | variable | done |  |
| `syminfo.type` | variable | done |  |
| `syminfo.volumetype` | variable | this PR |  |

## `chart`

| Name | Kind | Status | Notes |
|---|---|---|---|
| `chart.bg_color` | variable | this PR | from the chart theme |
| `chart.fg_color` | variable | this PR | from the chart theme |
| `chart.is_heikinashi` | variable | this PR |  |
| `chart.is_kagi` | variable | this PR |  |
| `chart.is_linebreak` | variable | this PR |  |
| `chart.is_pnf` | variable | this PR |  |
| `chart.is_range` | variable | this PR |  |
| `chart.is_renko` | variable | this PR |  |
| `chart.is_standard` | variable | this PR |  |
| `chart.left_visible_bar_time` | variable | this PR | visible range at the last full recalculation |
| `chart.right_visible_bar_time` | variable | this PR | visible range at the last full recalculation |

## `dayofweek`

| Name | Kind | Status | Notes |
|---|---|---|---|
| `dayofweek.friday` | constant | this PR |  |
| `dayofweek.monday` | constant | this PR |  |
| `dayofweek.saturday` | constant | this PR |  |
| `dayofweek.sunday` | constant | this PR |  |
| `dayofweek.thursday` | constant | this PR |  |
| `dayofweek.tuesday` | constant | this PR |  |
| `dayofweek.wednesday` | constant | this PR |  |

## `display`

| Name | Kind | Status | Notes |
|---|---|---|---|
| `display.all` | constant | this PR | int bit flags now, so `display.all - display.status_line` works |
| `display.data_window` | constant | this PR | int bit flags |
| `display.none` | constant | this PR | int bit flags |
| `display.pane` | constant | this PR | int bit flags |
| `display.pine_screener` | constant | this PR | int bit flags |
| `display.price_scale` | constant | this PR | int bit flags |
| `display.status_line` | constant | this PR | int bit flags |

## `log`

| Name | Kind | Status | Notes |
|---|---|---|---|
| `log.error` | function | this PR | shown in the Pine editor console |
| `log.info` | function | this PR | shown in the Pine editor console |
| `log.warning` | function | this PR | shown in the Pine editor console |

## `runtime`

| Name | Kind | Status | Notes |
|---|---|---|---|
| `runtime.error` | function | this PR |  |

## `plot`

| Name | Kind | Status | Notes |
|---|---|---|---|
| `plot.linestyle_dashed` | constant | done |  |
| `plot.linestyle_dotted` | constant | done |  |
| `plot.linestyle_solid` | constant | done |  |
| `plot.style_area` | constant | done |  |
| `plot.style_areabr` | constant | done |  |
| `plot.style_circles` | constant | done |  |
| `plot.style_columns` | constant | done |  |
| `plot.style_cross` | constant | done |  |
| `plot.style_histogram` | constant | done |  |
| `plot.style_line` | constant | done |  |
| `plot.style_linebr` | constant | done |  |
| `plot.style_stepline` | constant | done |  |
| `plot.style_stepline_diamond` | constant | done |  |
| `plot.style_steplinebr` | constant | done |  |

## `hline`

| Name | Kind | Status | Notes |
|---|---|---|---|
| `hline.style_dashed` | constant | done |  |
| `hline.style_dotted` | constant | done |  |
| `hline.style_solid` | constant | done |  |

## `shape`

| Name | Kind | Status | Notes |
|---|---|---|---|
| `shape.arrowdown` | constant | done |  |
| `shape.arrowup` | constant | done |  |
| `shape.circle` | constant | done |  |
| `shape.cross` | constant | done |  |
| `shape.diamond` | constant | done |  |
| `shape.flag` | constant | done |  |
| `shape.labeldown` | constant | done |  |
| `shape.labelup` | constant | done |  |
| `shape.square` | constant | done |  |
| `shape.triangledown` | constant | done |  |
| `shape.triangleup` | constant | done |  |
| `shape.xcross` | constant | done |  |

## `location`

| Name | Kind | Status | Notes |
|---|---|---|---|
| `location.abovebar` | constant | done |  |
| `location.absolute` | constant | done |  |
| `location.belowbar` | constant | done |  |
| `location.bottom` | constant | done |  |
| `location.top` | constant | done |  |

## `size`

| Name | Kind | Status | Notes |
|---|---|---|---|
| `size.auto` | constant | done |  |
| `size.huge` | constant | done |  |
| `size.large` | constant | done |  |
| `size.normal` | constant | done |  |
| `size.small` | constant | done |  |
| `size.tiny` | constant | done |  |

## `format`

| Name | Kind | Status | Notes |
|---|---|---|---|
| `format.inherit` | constant | done |  |
| `format.mintick` | constant | done |  |
| `format.percent` | constant | done |  |
| `format.price` | constant | done |  |
| `format.volume` | constant | done |  |

## `scale`

| Name | Kind | Status | Notes |
|---|---|---|---|
| `scale.left` | constant | done |  |
| `scale.none` | constant | done |  |
| `scale.right` | constant | done |  |

## `currency`

| Name | Kind | Status | Notes |
|---|---|---|---|
| `currency.AUD` | constant | done |  |
| `currency.BRL` | constant | done |  |
| `currency.BTC` | constant | done |  |
| `currency.CAD` | constant | done |  |
| `currency.CHF` | constant | done |  |
| `currency.CNY` | constant | done |  |
| `currency.CZK` | constant | done |  |
| `currency.DKK` | constant | done |  |
| `currency.ETH` | constant | done |  |
| `currency.EUR` | constant | done |  |
| `currency.GBP` | constant | done |  |
| `currency.HKD` | constant | done |  |
| `currency.HUF` | constant | done |  |
| `currency.ILS` | constant | done |  |
| `currency.INR` | constant | done |  |
| `currency.JPY` | constant | done |  |
| `currency.KRW` | constant | done |  |
| `currency.MXN` | constant | done |  |
| `currency.NOK` | constant | done |  |
| `currency.NONE` | constant | done |  |
| `currency.NZD` | constant | done |  |
| `currency.PLN` | constant | done |  |
| `currency.RUB` | constant | done |  |
| `currency.SEK` | constant | done |  |
| `currency.SGD` | constant | done |  |
| `currency.TRY` | constant | done |  |
| `currency.USD` | constant | done |  |
| `currency.USDC` | constant | done |  |
| `currency.USDT` | constant | done |  |
| `currency.ZAR` | constant | done |  |

## `alert`

| Name | Kind | Status | Notes |
|---|---|---|---|
| `alert.freq_all` | constant | done |  |
| `alert.freq_once_per_bar` | constant | done |  |
| `alert.freq_once_per_bar_close` | constant | done |  |

## `strategy`

| Name | Kind | Status | Notes |
|---|---|---|---|
| `strategy.account_currency` | variable | done |  |
| `strategy.avg_losing_trade` | variable | done |  |
| `strategy.avg_losing_trade_percent` | variable | done |  |
| `strategy.avg_trade` | variable | done |  |
| `strategy.avg_trade_percent` | variable | done |  |
| `strategy.avg_winning_trade` | variable | done |  |
| `strategy.avg_winning_trade_percent` | variable | done |  |
| `strategy.cancel` | function | done |  |
| `strategy.cancel_all` | function | done |  |
| `strategy.cash` | constant | done |  |
| `strategy.close` | function | done |  |
| `strategy.close_all` | function | done |  |
| `strategy.closedtrades` | variable | done |  |
| `strategy.entry` | function | done |  |
| `strategy.equity` | variable | done |  |
| `strategy.eventrades` | variable | done |  |
| `strategy.exit` | function | done |  |
| `strategy.fixed` | constant | done |  |
| `strategy.grossloss` | variable | done |  |
| `strategy.grossloss_percent` | variable | done |  |
| `strategy.grossprofit` | variable | done |  |
| `strategy.grossprofit_percent` | variable | done |  |
| `strategy.initial_capital` | variable | done |  |
| `strategy.long` | constant | done |  |
| `strategy.losstrades` | variable | done |  |
| `strategy.margin_liquidation_price` | variable | done |  |
| `strategy.max_contracts_held_all` | variable | done |  |
| `strategy.max_contracts_held_long` | variable | done |  |
| `strategy.max_contracts_held_short` | variable | done |  |
| `strategy.max_drawdown` | variable | done |  |
| `strategy.max_drawdown_percent` | variable | done |  |
| `strategy.max_runup` | variable | done |  |
| `strategy.max_runup_percent` | variable | done |  |
| `strategy.netprofit` | variable | done |  |
| `strategy.netprofit_percent` | variable | done |  |
| `strategy.openprofit` | variable | done |  |
| `strategy.openprofit_percent` | variable | done |  |
| `strategy.opentrades` | variable | done |  |
| `strategy.order` | function | done |  |
| `strategy.percent_of_equity` | constant | done |  |
| `strategy.position_avg_price` | variable | done |  |
| `strategy.position_entry_name` | variable | done |  |
| `strategy.position_size` | variable | done |  |
| `strategy.short` | constant | done |  |
| `strategy.wintrades` | variable | done |  |
| `strategy.convert_to_account` | function | follow-up |  |
| `strategy.convert_to_symbol` | function | follow-up |  |
| `strategy.default_entry_qty` | function | follow-up |  |

## `strategy.closedtrades`

| Name | Kind | Status | Notes |
|---|---|---|---|
| `strategy.closedtrades.commission` | function | done |  |
| `strategy.closedtrades.entry_bar_index` | function | done |  |
| `strategy.closedtrades.entry_comment` | function | done |  |
| `strategy.closedtrades.entry_id` | function | done |  |
| `strategy.closedtrades.entry_price` | function | done |  |
| `strategy.closedtrades.entry_time` | function | done |  |
| `strategy.closedtrades.exit_bar_index` | function | done |  |
| `strategy.closedtrades.exit_comment` | function | done |  |
| `strategy.closedtrades.exit_id` | function | done |  |
| `strategy.closedtrades.exit_price` | function | done |  |
| `strategy.closedtrades.exit_time` | function | done |  |
| `strategy.closedtrades.first_index` | variable | done |  |
| `strategy.closedtrades.max_drawdown` | function | done |  |
| `strategy.closedtrades.max_drawdown_percent` | function | done |  |
| `strategy.closedtrades.max_runup` | function | done |  |
| `strategy.closedtrades.max_runup_percent` | function | done |  |
| `strategy.closedtrades.profit` | function | done |  |
| `strategy.closedtrades.profit_percent` | function | done |  |
| `strategy.closedtrades.size` | function | done |  |

## `strategy.opentrades`

| Name | Kind | Status | Notes |
|---|---|---|---|
| `strategy.opentrades.commission` | function | done |  |
| `strategy.opentrades.entry_bar_index` | function | done |  |
| `strategy.opentrades.entry_comment` | function | done |  |
| `strategy.opentrades.entry_id` | function | done |  |
| `strategy.opentrades.entry_price` | function | done |  |
| `strategy.opentrades.entry_time` | function | done |  |
| `strategy.opentrades.max_drawdown` | function | done |  |
| `strategy.opentrades.max_drawdown_percent` | function | done |  |
| `strategy.opentrades.max_runup` | function | done |  |
| `strategy.opentrades.max_runup_percent` | function | done |  |
| `strategy.opentrades.profit` | function | done |  |
| `strategy.opentrades.profit_percent` | function | done |  |
| `strategy.opentrades.size` | function | done |  |
| `strategy.opentrades.capital_held` | function | follow-up |  |

## `strategy.risk`

| Name | Kind | Status | Notes |
|---|---|---|---|
| `strategy.risk.allow_entry_in` | function | done |  |
| `strategy.risk.max_position_size` | function | done |  |
| `strategy.risk.max_cons_loss_days` | function | follow-up |  |
| `strategy.risk.max_drawdown` | function | follow-up |  |
| `strategy.risk.max_intraday_filled_orders` | function | follow-up |  |
| `strategy.risk.max_intraday_loss` | function | follow-up |  |

## `strategy.commission`

| Name | Kind | Status | Notes |
|---|---|---|---|
| `strategy.commission.cash_per_contract` | constant | done |  |
| `strategy.commission.cash_per_order` | constant | done |  |
| `strategy.commission.percent` | constant | done |  |

## `strategy.direction`

| Name | Kind | Status | Notes |
|---|---|---|---|
| `strategy.direction.all` | constant | done |  |
| `strategy.direction.long` | constant | done |  |
| `strategy.direction.short` | constant | done |  |

## `strategy.oca`

| Name | Kind | Status | Notes |
|---|---|---|---|
| `strategy.oca.cancel` | constant | done |  |
| `strategy.oca.none` | constant | done |  |
| `strategy.oca.reduce` | constant | done |  |

## `barmerge`

| Name | Kind | Status | Notes |
|---|---|---|---|
| `barmerge.gaps_off` | constant | this PR |  |
| `barmerge.gaps_on` | constant | this PR |  |
| `barmerge.lookahead_off` | constant | this PR |  |
| `barmerge.lookahead_on` | constant | this PR |  |

## `adjustment`

| Name | Kind | Status | Notes |
|---|---|---|---|
| `adjustment.dividends` | constant | this PR |  |
| `adjustment.none` | constant | this PR |  |
| `adjustment.splits` | constant | this PR |  |

## `backadjustment`

| Name | Kind | Status | Notes |
|---|---|---|---|
| `backadjustment.inherit` | constant | this PR |  |
| `backadjustment.off` | constant | this PR |  |
| `backadjustment.on` | constant | this PR |  |

## `settlement_as_close`

| Name | Kind | Status | Notes |
|---|---|---|---|
| `settlement_as_close.inherit` | constant | this PR |  |
| `settlement_as_close.off` | constant | this PR |  |
| `settlement_as_close.on` | constant | this PR |  |

## `earnings`

| Name | Kind | Status | Notes |
|---|---|---|---|
| `earnings.actual` | constant | this PR |  |
| `earnings.estimate` | constant | this PR |  |
| `earnings.standardized` | constant | this PR |  |
| `earnings.future_eps` | variable | no data |  |
| `earnings.future_period_end_time` | variable | no data |  |
| `earnings.future_revenue` | variable | no data |  |
| `earnings.future_time` | variable | no data |  |

## `dividends`

| Name | Kind | Status | Notes |
|---|---|---|---|
| `dividends.gross` | constant | this PR |  |
| `dividends.net` | constant | this PR |  |
| `dividends.future_amount` | variable | no data |  |
| `dividends.future_ex_date` | variable | no data |  |
| `dividends.future_pay_date` | variable | no data |  |

## `splits`

| Name | Kind | Status | Notes |
|---|---|---|---|
| `splits.denominator` | constant | this PR |  |
| `splits.numerator` | constant | this PR |  |

## `request` and `ticker`

| Name | Kind | Status | Notes |
|---|---|---|---|
| `request.security` | function | wave 2 | other symbols and timeframes |
| `request.security_lower_tf` | function | wave 2 | other symbols and timeframes |
| `request.currency_rate` | function | no data | compile error: no data source |
| `request.dividends` | function | no data | compile error: no data source |
| `request.earnings` | function | no data | compile error: no data source |
| `request.economic` | function | no data | compile error: no data source |
| `request.financial` | function | no data | compile error: no data source |
| `request.footprint` | function | no data | compile error: no data source |
| `request.quandl` | function | no data | compile error: no data source |
| `request.seed` | function | no data | compile error: no data source |
| `request.splits` | function | no data | compile error: no data source |
| `ticker.heikinashi` | function | wave 2 | tickers for `request.security` |
| `ticker.inherit` | function | wave 2 | tickers for `request.security` |
| `ticker.kagi` | function | wave 2 | tickers for `request.security` |
| `ticker.linebreak` | function | wave 2 | tickers for `request.security` |
| `ticker.modify` | function | wave 2 | tickers for `request.security` |
| `ticker.new` | function | wave 2 | tickers for `request.security` |
| `ticker.pointfigure` | function | wave 2 | tickers for `request.security` |
| `ticker.renko` | function | wave 2 | tickers for `request.security` |
| `ticker.standard` | function | wave 2 | tickers for `request.security` |

## Drawing objects

| Name | Kind | Status |
|---|---|---|
| `line.new` | function | drawings |
| `line.copy` | function | drawings |
| `line.delete` | function | drawings |
| `line.get_price` | function | drawings |
| `line.get_x1` | function | drawings |
| `line.get_x2` | function | drawings |
| `line.get_y1` | function | drawings |
| `line.get_y2` | function | drawings |
| `line.set_color` | function | drawings |
| `line.set_extend` | function | drawings |
| `line.set_first_point` | function | drawings |
| `line.set_second_point` | function | drawings |
| `line.set_style` | function | drawings |
| `line.set_width` | function | drawings |
| `line.set_x1` | function | drawings |
| `line.set_x2` | function | drawings |
| `line.set_xloc` | function | drawings |
| `line.set_xy1` | function | drawings |
| `line.set_xy2` | function | drawings |
| `line.set_y1` | function | drawings |
| `line.set_y2` | function | drawings |
| `label.new` | function | drawings |
| `label.copy` | function | drawings |
| `label.delete` | function | drawings |
| `label.get_text` | function | drawings |
| `label.get_x` | function | drawings |
| `label.get_y` | function | drawings |
| `label.set_color` | function | drawings |
| `label.set_point` | function | drawings |
| `label.set_size` | function | drawings |
| `label.set_style` | function | drawings |
| `label.set_text` | function | drawings |
| `label.set_text_font_family` | function | drawings |
| `label.set_text_formatting` | function | drawings |
| `label.set_textalign` | function | drawings |
| `label.set_textcolor` | function | drawings |
| `label.set_tooltip` | function | drawings |
| `label.set_x` | function | drawings |
| `label.set_xloc` | function | drawings |
| `label.set_xy` | function | drawings |
| `label.set_y` | function | drawings |
| `label.set_yloc` | function | drawings |
| `box.new` | function | drawings |
| `box.copy` | function | drawings |
| `box.delete` | function | drawings |
| `box.get_bottom` | function | drawings |
| `box.get_left` | function | drawings |
| `box.get_right` | function | drawings |
| `box.get_top` | function | drawings |
| `box.set_bgcolor` | function | drawings |
| `box.set_border_color` | function | drawings |
| `box.set_border_style` | function | drawings |
| `box.set_border_width` | function | drawings |
| `box.set_bottom` | function | drawings |
| `box.set_bottom_right_point` | function | drawings |
| `box.set_extend` | function | drawings |
| `box.set_left` | function | drawings |
| `box.set_lefttop` | function | drawings |
| `box.set_right` | function | drawings |
| `box.set_rightbottom` | function | drawings |
| `box.set_text` | function | drawings |
| `box.set_text_color` | function | drawings |
| `box.set_text_font_family` | function | drawings |
| `box.set_text_formatting` | function | drawings |
| `box.set_text_halign` | function | drawings |
| `box.set_text_size` | function | drawings |
| `box.set_text_valign` | function | drawings |
| `box.set_text_wrap` | function | drawings |
| `box.set_top` | function | drawings |
| `box.set_top_left_point` | function | drawings |
| `box.set_xloc` | function | drawings |
| `table.new` | function | drawings |
| `table.cell` | function | drawings |
| `table.cell_set_bgcolor` | function | drawings |
| `table.cell_set_height` | function | drawings |
| `table.cell_set_text` | function | drawings |
| `table.cell_set_text_color` | function | drawings |
| `table.cell_set_text_font_family` | function | drawings |
| `table.cell_set_text_formatting` | function | drawings |
| `table.cell_set_text_halign` | function | drawings |
| `table.cell_set_text_size` | function | drawings |
| `table.cell_set_text_valign` | function | drawings |
| `table.cell_set_tooltip` | function | drawings |
| `table.cell_set_width` | function | drawings |
| `table.clear` | function | drawings |
| `table.delete` | function | drawings |
| `table.merge_cells` | function | drawings |
| `table.set_bgcolor` | function | drawings |
| `table.set_border_color` | function | drawings |
| `table.set_border_width` | function | drawings |
| `table.set_frame_color` | function | drawings |
| `table.set_frame_width` | function | drawings |
| `table.set_position` | function | drawings |
| `polyline.new` | function | drawings |
| `polyline.delete` | function | drawings |
| `linefill.new` | function | drawings |
| `linefill.delete` | function | drawings |
| `linefill.get_line1` | function | drawings |
| `linefill.get_line2` | function | drawings |
| `linefill.set_color` | function | drawings |
| `chart.point.new` | function | drawings |
| `chart.point.from_index` | function | drawings |
| `chart.point.from_time` | function | drawings |
| `chart.point.now` | function | drawings |
| `chart.point.copy` | function | drawings |
| `line.all`, `label.all`, `box.all`, `table.all`, `polyline.all`, `linefill.all`, `line.style_*`, `label.style_*`, `extend.*`, `xloc.*`, `yloc.*`, `font.family_*`, `text.align_*`, `text.wrap_*`, `text.format_*`, `position.*` | constants | drawings |

## Collections

| Name | Kind | Status |
|---|---|---|
| `array.new<type>` | function | collections |
| `array.new_bool` | function | collections |
| `array.new_box` | function | collections |
| `array.new_color` | function | collections |
| `array.new_float` | function | collections |
| `array.new_int` | function | collections |
| `array.new_label` | function | collections |
| `array.new_line` | function | collections |
| `array.new_linefill` | function | collections |
| `array.new_string` | function | collections |
| `array.new_table` | function | collections |
| `array.from` | function | collections |
| `array.abs` | function | collections |
| `array.avg` | function | collections |
| `array.binary_search` | function | collections |
| `array.binary_search_leftmost` | function | collections |
| `array.binary_search_rightmost` | function | collections |
| `array.clear` | function | collections |
| `array.concat` | function | collections |
| `array.copy` | function | collections |
| `array.covariance` | function | collections |
| `array.every` | function | collections |
| `array.fill` | function | collections |
| `array.first` | function | collections |
| `array.get` | function | collections |
| `array.includes` | function | collections |
| `array.indexof` | function | collections |
| `array.insert` | function | collections |
| `array.join` | function | collections |
| `array.last` | function | collections |
| `array.lastindexof` | function | collections |
| `array.max` | function | collections |
| `array.median` | function | collections |
| `array.min` | function | collections |
| `array.mode` | function | collections |
| `array.percentile_linear_interpolation` | function | collections |
| `array.percentile_nearest_rank` | function | collections |
| `array.percentrank` | function | collections |
| `array.pop` | function | collections |
| `array.push` | function | collections |
| `array.range` | function | collections |
| `array.remove` | function | collections |
| `array.reverse` | function | collections |
| `array.set` | function | collections |
| `array.shift` | function | collections |
| `array.size` | function | collections |
| `array.slice` | function | collections |
| `array.some` | function | collections |
| `array.sort` | function | collections |
| `array.sort_indices` | function | collections |
| `array.standardize` | function | collections |
| `array.stdev` | function | collections |
| `array.sum` | function | collections |
| `array.unshift` | function | collections |
| `array.variance` | function | collections |
| `matrix.new<type>` | function | collections |
| `matrix.add_col` | function | collections |
| `matrix.add_row` | function | collections |
| `matrix.avg` | function | collections |
| `matrix.col` | function | collections |
| `matrix.columns` | function | collections |
| `matrix.concat` | function | collections |
| `matrix.copy` | function | collections |
| `matrix.det` | function | collections |
| `matrix.diff` | function | collections |
| `matrix.eigenvalues` | function | collections |
| `matrix.eigenvectors` | function | collections |
| `matrix.elements_count` | function | collections |
| `matrix.fill` | function | collections |
| `matrix.get` | function | collections |
| `matrix.inv` | function | collections |
| `matrix.is_antidiagonal` | function | collections |
| `matrix.is_antisymmetric` | function | collections |
| `matrix.is_binary` | function | collections |
| `matrix.is_diagonal` | function | collections |
| `matrix.is_identity` | function | collections |
| `matrix.is_square` | function | collections |
| `matrix.is_stochastic` | function | collections |
| `matrix.is_symmetric` | function | collections |
| `matrix.is_triangular` | function | collections |
| `matrix.is_zero` | function | collections |
| `matrix.kron` | function | collections |
| `matrix.max` | function | collections |
| `matrix.median` | function | collections |
| `matrix.min` | function | collections |
| `matrix.mode` | function | collections |
| `matrix.mult` | function | collections |
| `matrix.pinv` | function | collections |
| `matrix.pow` | function | collections |
| `matrix.rank` | function | collections |
| `matrix.remove_col` | function | collections |
| `matrix.remove_row` | function | collections |
| `matrix.reshape` | function | collections |
| `matrix.reverse` | function | collections |
| `matrix.row` | function | collections |
| `matrix.rows` | function | collections |
| `matrix.set` | function | collections |
| `matrix.sort` | function | collections |
| `matrix.submatrix` | function | collections |
| `matrix.sum` | function | collections |
| `matrix.swap_columns` | function | collections |
| `matrix.swap_rows` | function | collections |
| `matrix.trace` | function | collections |
| `matrix.transpose` | function | collections |
| `map.new<key, value>` | function | collections |
| `map.clear` | function | collections |
| `map.contains` | function | collections |
| `map.copy` | function | collections |
| `map.get` | function | collections |
| `map.keys` | function | collections |
| `map.put` | function | collections |
| `map.put_all` | function | collections |
| `map.remove` | function | collections |
| `map.size` | function | collections |
| `map.values` | function | collections |
| `order.ascending`, `order.descending` | constants | collections |
