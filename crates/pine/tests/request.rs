//! Exact-value tests for `request.security`, `request.security_lower_tf` and
//! `ticker.*` over synthetic multi-timeframe data.
//!
//! The chart symbol is `X:TEST` with hourly bars from 2024-01-01 00:00 UTC
//! where `close = bar_index + 1`, `open = close - 0.5`, `high = close + 1`,
//! `low = close - 1`. Higher timeframes are resampled from it, so a 4-hour bar
//! `k` covers hours `4k … 4k+3`: open `4k + 0.5`, close `4k + 4`. `X:OTHER`
//! is the same series with every price times 10.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use candela_model::Bar;
use candela_pine::{
    ChartContext, HostContext, LibraryPath, Limits, Runtime, ScriptOutput, SymInfo, compile,
    compile_with,
};

const T0: i64 = 1_704_067_200_000;
const H: i64 = 3_600_000;
const NA: f64 = f64::NAN;

fn hourly(n: usize, scale: f64) -> Vec<Bar> {
    (0..n)
        .map(|i| {
            let c = (i + 1) as f64;
            Bar {
                time: T0 + i as i64 * H,
                open: (c - 0.5) * scale,
                high: (c + 1.0) * scale,
                low: (c - 1.0) * scale,
                close: c * scale,
                volume: 100.0,
            }
        })
        .collect()
}

fn tf_ms(tf: &str) -> i64 {
    match tf {
        "1D" => 24 * H,
        t => t.parse::<i64>().unwrap() * 60_000,
    }
}

/// Merges consecutive bars into bars of `ms` (aligned on the epoch).
fn resample(bars: &[Bar], ms: i64) -> Vec<Bar> {
    let mut out: Vec<Bar> = Vec::new();
    for b in bars {
        let t = b.time.div_euclid(ms) * ms;
        match out.last_mut() {
            Some(last) if last.time == t => {
                last.high = last.high.max(b.high);
                last.low = last.low.min(b.low);
                last.close = b.close;
                last.volume += b.volume;
            }
            _ => out.push(Bar { time: t, ..*b }),
        }
    }
    out
}

/// Hourly source bars of a symbol.
fn source(symbol: &str, n: usize) -> Vec<Bar> {
    match symbol {
        "X:TEST" => hourly(n, 1.0),
        "X:OTHER" => hourly(n, 10.0),
        s => panic!("unexpected symbol {s}"),
    }
}

fn host(tf: &str) -> HostContext {
    HostContext {
        syminfo: SymInfo {
            ticker: "TEST".into(),
            prefix: "X".into(),
            timezone: "Etc/UTC".into(),
            session: "24x7".into(),
            ..SymInfo::default()
        },
        timeframe: tf.into(),
        ..HostContext::default()
    }
}

fn script(body: &str) -> String {
    format!("//@version=6\nindicator(\"t\")\n{body}\n")
}

fn runtime(body: &str, chart_tf: &str) -> Runtime {
    let src = script(body);
    let prog = compile(&src).unwrap_or_else(|d| panic!("compile failed: {d:#?}\n{src}"));
    Runtime::new(prog, host(chart_tf), Limits::default())
}

/// Loads every requested series from `n` hourly source bars.
fn load(rt: &mut Runtime, n: usize) {
    for r in rt.requests() {
        let bars = resample(&source(&r.symbol, n), tf_ms(&r.timeframe));
        assert!(rt.set_request_bars(&r.symbol, &r.timeframe, &bars, false));
    }
}

fn plots(outs: &[ScriptOutput]) -> Vec<Vec<f64>> {
    let n = outs[0].plots.len();
    (0..n)
        .map(|p| outs.iter().map(|o| o.plots[p].values[0]).collect())
        .collect()
}

/// Runs `body` on an hourly chart of `n` bars (or the chart timeframe
/// `chart_tf`, resampled) with all requested data loaded.
fn run_tf(body: &str, chart_tf: &str, n: usize) -> Vec<Vec<f64>> {
    let mut rt = runtime(body, chart_tf);
    load(&mut rt, n);
    let chart = resample(&hourly(n, 1.0), tf_ms(chart_tf));
    let outs = rt
        .run_history(&chart)
        .unwrap_or_else(|e| panic!("runtime error: {e:?}\n{body}"));
    plots(&outs)
}

fn run(body: &str, n: usize) -> Vec<Vec<f64>> {
    run_tf(body, "60", n)
}

fn assert_series(got: &[f64], want: &[f64]) {
    assert_eq!(got.len(), want.len(), "{got:?} vs {want:?}");
    for (i, (g, w)) in got.iter().zip(want).enumerate() {
        let ok = (g.is_nan() && w.is_nan()) || (g - w).abs() < 1e-9;
        assert!(
            ok,
            "bar {i}: got {g}, want {w}\n got: {got:?}\nwant: {want:?}"
        );
    }
}

#[test]
fn higher_timeframe_lookahead_off_shows_the_bar_when_it_closes() {
    let p = run(
        "plot(request.security(syminfo.tickerid, \"240\", close))",
        12,
    );
    assert_series(&p[0], &[NA, NA, NA, 4., 4., 4., 4., 8., 8., 8., 8., 12.]);
}

#[test]
fn higher_timeframe_lookahead_on_sees_the_whole_bar() {
    let p = run(
        "plot(request.security(syminfo.tickerid, \"240\", close, lookahead = barmerge.lookahead_on))\n\
         plot(request.security(syminfo.tickerid, \"240\", close[1], lookahead = barmerge.lookahead_on))",
        12,
    );
    assert_series(&p[0], &[4., 4., 4., 4., 8., 8., 8., 8., 12., 12., 12., 12.]);
    // The common non-repainting idiom: the previous higher-timeframe bar.
    assert_series(&p[1], &[NA, NA, NA, NA, 4., 4., 4., 4., 8., 8., 8., 8.]);
}

#[test]
fn gaps_on_returns_values_only_when_a_new_bar_arrives() {
    let p = run(
        "plot(request.security(syminfo.tickerid, \"240\", close, barmerge.gaps_on))\n\
         plot(request.security(syminfo.tickerid, \"240\", close, barmerge.gaps_on, barmerge.lookahead_on))",
        12,
    );
    assert_series(&p[0], &[NA, NA, NA, 4., NA, NA, NA, 8., NA, NA, NA, 12.]);
    assert_series(&p[1], &[4., NA, NA, NA, 8., NA, NA, NA, 12., NA, NA, NA]);
}

#[test]
fn the_expression_keeps_its_own_series_state() {
    let p = run(
        "count() =>\n    var int c = 0\n    c += 1\n    c\n\
         plot(request.security(syminfo.tickerid, \"240\", ta.sma(close, 2)))\n\
         plot(request.security(syminfo.tickerid, \"240\", count()))\n\
         plot(request.security(syminfo.tickerid, \"240\", bar_index))\n\
         plot(request.security(syminfo.tickerid, \"240\", timeframe.period == \"240\" ? 1 : 0))\n\
         plot(ta.sma(close, 2))",
        12,
    );
    assert_series(&p[0], &[NA, NA, NA, NA, NA, NA, NA, 6., 6., 6., 6., 10.]);
    assert_series(&p[1], &[NA, NA, NA, 1., 1., 1., 1., 2., 2., 2., 2., 3.]);
    assert_series(&p[2], &[NA, NA, NA, 0., 0., 0., 0., 1., 1., 1., 1., 2.]);
    assert_series(&p[3], &[NA, NA, NA, 1., 1., 1., 1., 1., 1., 1., 1., 1.]);
    // The chart's own `ta.sma` is unaffected.
    assert_eq!(p[4][11], 11.5);
}

#[test]
fn chart_variables_are_computed_in_the_requested_context() {
    // `rng` is defined on the chart, but its whole computation runs on the
    // 4-hour bars inside the request.
    let p = run(
        "rng = high - low\nema = ta.ema(close, 2)\n\
         plot(request.security(syminfo.tickerid, \"240\", rng))\n\
         plot(request.security(syminfo.tickerid, \"240\", ema))",
        8,
    );
    // 4-hour bar: high 4k+5, low 4k => range 5.
    assert_series(&p[0], &[NA, NA, NA, 5., 5., 5., 5., 5.]);
    // EMA(2) of 4h closes 4, 8: seed SMA = 6.
    assert_series(&p[1], &[NA, NA, NA, NA, NA, NA, NA, 6.]);
}

#[test]
fn tuples_and_nested_ta() {
    let p = run(
        "[o, c, s] = request.security(syminfo.tickerid, \"240\", [open, close, ta.change(close)])\n\
         plot(o)\nplot(c)\nplot(s)",
        8,
    );
    assert_series(&p[0], &[NA, NA, NA, 0.5, 0.5, 0.5, 0.5, 4.5]);
    assert_series(&p[1], &[NA, NA, NA, 4., 4., 4., 4., 8.]);
    assert_series(&p[2], &[NA, NA, NA, NA, NA, NA, NA, 4.]);
}

#[test]
fn other_symbols_and_the_same_timeframe() {
    let p = run(
        "plot(request.security(\"X:OTHER\", timeframe.period, close))\n\
         plot(request.security(\"OTHER\", \"60\", close))\n\
         plot(request.security(ticker.new(\"X\", \"OTHER\"), \"\", syminfo.ticker == \"OTHER\" ? 1 : 0))",
        4,
    );
    assert_series(&p[0], &[10., 20., 30., 40.]);
    // A bare ticker gets the chart's prefix.
    assert_series(&p[1], &[10., 20., 30., 40.]);
    assert_series(&p[2], &[1., 1., 1., 1.]);
}

#[test]
fn the_charts_own_context_needs_no_data() {
    let mut rt = runtime(
        "plot(request.security(syminfo.tickerid, timeframe.period, close * 2))",
        "60",
    );
    assert!(rt.requests().is_empty());
    let outs = rt.run_history(&hourly(3, 1.0)).unwrap();
    assert_series(&plots(&outs)[0], &[2., 4., 6.]);
}

#[test]
fn lower_timeframes() {
    // A 4-hour chart requesting hourly bars.
    let p = run_tf(
        "arr = request.security_lower_tf(syminfo.tickerid, \"60\", close)\n\
         plot(arr.size())\nplot(arr.sum())\n\
         plot(request.security(syminfo.tickerid, \"60\", close))\n\
         plot(request.security(syminfo.tickerid, \"60\", close, lookahead = barmerge.lookahead_on))\n\
         [hs, ls] = request.security_lower_tf(syminfo.tickerid, \"60\", [high, low])\n\
         plot(hs.max() - ls.min())",
        "240",
        8,
    );
    assert_series(&p[0], &[4., 4.]);
    assert_series(&p[1], &[10., 26.]);
    // Last intrabar, or the first one with lookahead.
    assert_series(&p[2], &[4., 8.]);
    assert_series(&p[3], &[1., 5.]);
    assert_series(&p[4], &[5., 5.]);
}

#[test]
fn lower_tf_rejects_higher_timeframes() {
    let mut rt = runtime(
        "plot(request.security_lower_tf(syminfo.tickerid, \"240\", close).size())",
        "60",
    );
    let e = rt.run_history(&hourly(2, 1.0)).unwrap_err();
    assert!(e.message.contains("higher than the chart"), "{e}");
    let mut rt = runtime(
        "plot(request.security_lower_tf(syminfo.tickerid, \"240\", close, \
         ignore_invalid_timeframe = true).size())",
        "60",
    );
    let outs = rt.run_history(&hourly(2, 1.0)).unwrap();
    assert_series(&plots(&outs)[0], &[0., 0.]);
}

#[test]
fn heikin_ashi_is_computed_locally() {
    let p = run(
        "ha = ticker.heikinashi(syminfo.tickerid)\n\
         [o, c] = request.security(ha, timeframe.period, [open, close])\n\
         plot(o)\nplot(c)",
        3,
    );
    // HA close = (o + h + l + c) / 4 = c - 0.125; HA open = avg of the
    // previous HA open and close, the first one (o + c) / 2.
    assert_series(&p[1], &[0.875, 1.875, 2.875]);
    assert_series(&p[0], &[0.75, 0.8125, 1.34375]);
}

#[test]
fn missing_data_is_reported() {
    let mut rt = runtime("plot(request.security(\"X:OTHER\", \"1D\", close))", "60");
    let reqs = rt.requests();
    assert_eq!(reqs.len(), 1);
    assert_eq!(reqs[0].symbol, "X:OTHER");
    assert_eq!(reqs[0].timeframe, "1D");
    assert!(!reqs[0].lower);
    let e = rt.run_history(&hourly(2, 1.0)).unwrap_err();
    assert!(
        e.message.contains("data for X:OTHER (1D) is not loaded"),
        "{e}"
    );
    assert_eq!(rt.missing_requests().len(), 1);
    assert!(rt.set_request_bars("x:OTHER", "D", &[], false));
    assert!(rt.missing_requests().is_empty());
}

#[test]
fn invalid_symbols() {
    let mut rt = runtime("plot(request.security(\"X:NOPE\", \"60\", close))", "60");
    rt.requests();
    rt.set_request_error("X:NOPE", "60", "Unknown symbol");
    let e = rt.run_history(&hourly(1, 1.0)).unwrap_err();
    assert!(e.message.contains("X:NOPE: Unknown symbol"), "{e}");
    let mut rt = runtime(
        "plot(request.security(\"X:NOPE\", \"60\", close, ignore_invalid_symbol = true))",
        "60",
    );
    rt.requests();
    rt.set_request_error("X:NOPE", "60", "Unknown symbol");
    let outs = rt.run_history(&hourly(1, 1.0)).unwrap();
    assert!(plots(&outs)[0][0].is_nan());
}

#[test]
fn compile_errors() {
    let cases = [
        (
            "s = close > open ? \"A:B\" : \"A:C\"\nplot(request.security(s, \"60\", close))",
            "dynamic requests",
        ),
        (
            "plot(request.security(syminfo.tickerid, \"60\", request.security(syminfo.tickerid, \"D\", close)))",
            "nested requests",
        ),
        (
            "plot(request.security(syminfo.tickerid, \"60\"))",
            "Missing argument 'expression'",
        ),
        (
            "l = request.security(syminfo.tickerid, \"60\", line.new(0, 0, 1, 1))",
            "drawing objects",
        ),
        (
            "plot(request.security(ticker.renko(syminfo.tickerid, \"ATR\", 10), \"60\", close))",
            "not supported yet",
        ),
        (
            "plot(request.financial(syminfo.tickerid, \"EBITDA\", \"FQ\"))",
            "no data source",
        ),
        // `ticker.*` accept series strings (v6), but a series id is still a
        // dynamic request.
        (
            "t = ticker.new(\"X\", close > open ? \"TEST\" : \"OTHER\")\nplot(request.security(t, \"60\", close))",
            "dynamic requests",
        ),
    ];
    for (body, want) in cases {
        let d = compile(&script(body)).unwrap_err();
        assert!(d.iter().any(|d| d.message.contains(want)), "{body}: {d:#?}");
    }
    let many: String = (0..41)
        .map(|i| format!("plot(request.security(\"X:S{i}\", \"60\", close))\n"))
        .collect();
    let d = compile(&script(&many)).unwrap_err();
    assert!(d.iter().any(|d| d.message.contains("at most 40")), "{d:#?}");
}

#[test]
fn currency_conversion_is_refused() {
    let mut rt = runtime(
        "plot(request.security(\"X:OTHER\", \"60\", close, currency = currency.EUR))",
        "60",
    );
    load(&mut rt, 2);
    let e = rt.run_history(&hourly(2, 1.0)).unwrap_err();
    assert!(e.message.contains("currency conversion"), "{e}");
    // The symbol's own currency is fine.
    let mut rt = runtime(
        "plot(request.security(\"X:OTHER\", \"60\", close, currency = currency.USD))",
        "60",
    );
    load(&mut rt, 2);
    assert!(rt.run_history(&hourly(2, 1.0)).is_ok());
}

#[test]
fn calc_bars_count_limits_the_context() {
    let p = run(
        "plot(request.security(syminfo.tickerid, \"240\", bar_index, calc_bars_count = 2))",
        16,
    );
    // Only the last two 4-hour bars (k = 2, 3) are computed.
    assert_series(
        &p[0],
        &[
            NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, 0., 0., 0., 0., 1.,
        ],
    );
}

/// Feeds the chart bar by bar as a live feed would: the 4-hour series is
/// updated with every hourly tick and close before the chart sees them.
fn run_live(body: &str, n: usize, last_bar_realtime: bool) -> (Vec<Vec<f64>>, Vec<Vec<f64>>) {
    let mut rt = runtime(body, "60");
    let reqs = rt.requests();
    let src = hourly(n, 1.0);
    let mut ticks = Vec::new();
    let mut closes = Vec::new();
    for (i, b) in src.iter().enumerate() {
        rt.set_chart_context(ChartContext {
            last_bar_index: Some(i as i64),
            last_bar_time: Some(b.time),
            last_bar_realtime,
            ..ChartContext::default()
        });
        // A tick halfway through the bar: open .. close so far.
        let tick = Bar {
            close: b.open + 0.25,
            high: b.open + 0.25,
            low: b.open,
            ..*b
        };
        for (bar, confirmed) in [(tick, false), (*b, true)] {
            for r in &reqs {
                let ms = tf_ms(&r.timeframe);
                let mut upto: Vec<Bar> = src[..i].to_vec();
                upto.push(bar);
                let htf = resample(&upto, ms);
                let last = *htf.last().unwrap();
                let closes_now = confirmed && (b.time + H) % ms == 0;
                rt.update_request_bar(&r.symbol, &r.timeframe, &last, closes_now);
            }
            let out = rt.update(&bar, confirmed).unwrap();
            let vals = out.plots.iter().map(|p| p.values[0]).collect::<Vec<_>>();
            if confirmed {
                closes.push(vals);
            } else {
                ticks.push(vals);
            }
        }
    }
    let t = |v: Vec<Vec<f64>>| -> Vec<Vec<f64>> {
        let n = v[0].len();
        (0..n).map(|p| v.iter().map(|x| x[p]).collect()).collect()
    };
    (t(ticks), t(closes))
}

#[test]
fn realtime_repaints_only_without_the_idiom() {
    let body = "plot(request.security(syminfo.tickerid, \"240\", close))\n\
                plot(request.security(syminfo.tickerid, \"240\", close[1], lookahead = barmerge.lookahead_on))";
    let hist = run(body, 8);
    let (ticks, closes) = run_live(body, 8, false);
    // Every bar of a live feed is realtime, its close included, so
    // lookahead_off shows the developing 4-hour close there too (history
    // shows it only once the 4-hour bar closed: the repaint after a reload).
    assert_series(
        &hist[0],
        &[f64::NAN, f64::NAN, f64::NAN, 4., 4., 4., 4., 8.],
    );
    assert_series(&closes[0], &[1., 2., 3., 4., 5., 6., 7., 8.]);
    // The idiom's closes equal the history.
    assert_series(&closes[1], &hist[1]);
    // On ticks, lookahead_off shows the forming 4-hour bar (repainting): its
    // close is the tick's price.
    assert_series(&ticks[0], &[0.75, 1.75, 2.75, 3.75, 4.75, 5.75, 6.75, 7.75]);
    // The idiom does not repaint.
    assert_series(&ticks[1], &hist[1]);
}

#[test]
fn realtime_bars_that_close_keep_the_developing_value() {
    // With `last_bar_realtime`, a closing realtime bar is still a realtime
    // bar: lookahead_off returns the developing 4-hour close.
    let body = "plot(request.security(syminfo.tickerid, \"240\", close))";
    let (_, closes) = run_live(body, 6, true);
    assert_series(&closes[0], &[1., 2., 3., 4., 5., 6.]);
}

#[test]
fn ticks_never_commit_requested_state() {
    // `var` counting inside the request: ticks of the forming 4-hour bar
    // must not count.
    let body = "plot(request.security(syminfo.tickerid, \"240\", ta.cum(1), lookahead = barmerge.lookahead_on))";
    let hist = run(body, 8);
    let (ticks, closes) = run_live(body, 8, false);
    assert_series(&hist[0], &[1., 1., 1., 1., 2., 2., 2., 2.]);
    assert_series(&ticks[0], &hist[0]);
    assert_series(&closes[0], &hist[0]);
}

#[test]
fn a_helper_function_is_one_request_per_call_site() {
    let p = run(
        "secure(tf, src) =>\n    request.security(syminfo.tickerid, tf, src[1], lookahead = barmerge.lookahead_on)\n\
         plot(secure(\"240\", close))\nplot(secure(\"240\", high))\nplot(secure(\"120\", close))",
        8,
    );
    assert_series(&p[0], &[NA, NA, NA, NA, 4., 4., 4., 4.]);
    assert_series(&p[1], &[NA, NA, NA, NA, 5., 5., 5., 5.]);
    assert_series(&p[2], &[NA, NA, 2., 2., 4., 4., 6., 6.]);
}

#[test]
fn requests_work_with_libraries() {
    // A library function that requests, and a requested expression that
    // calls a library function.
    let lib = "//@version=6\nlibrary(\"Mtf\")\n\
               export htf(simple string tf, float src) => request.security(syminfo.tickerid, tf, src)\n\
               export double(float x) => x * 2\n";
    let libs =
        std::collections::HashMap::from([(LibraryPath::new("me", "Mtf", 1), lib.to_owned())]);
    let src = script(
        "import me/Mtf/1 as m\n\
         plot(m.htf(\"240\", close))\n\
         plot(request.security(syminfo.tickerid, \"240\", m.double(close)))",
    );
    let prog = compile_with(&src, &libs).unwrap_or_else(|d| panic!("compile failed: {d:#?}"));
    let mut rt = Runtime::new(prog, host("60"), Limits::default());
    let reqs = rt.requests();
    assert_eq!(reqs.len(), 1, "one series for both calls: {reqs:?}");
    load(&mut rt, 8);
    let p = plots(&rt.run_history(&hourly(8, 1.0)).unwrap());
    assert_series(&p[0], &[NA, NA, NA, 4., 4., 4., 4., 8.]);
    assert_series(&p[1], &[NA, NA, NA, 8., 8., 8., 8., 16.]);
}

#[test]
fn udt_field_defaults_are_read_in_the_requested_context() {
    // `loc = bar_index` and `c = close` read the 4-hour bar when the object
    // is created inside the request.
    let p = run(
        "type Blk\n    int loc = bar_index\n    float c = close\n\
         mk() => Blk.new()\n\
         plot(request.security(syminfo.tickerid, \"240\", Blk.new().loc))\n\
         plot(request.security(syminfo.tickerid, \"240\", mk().c))\n\
         plot(Blk.new().loc)",
        8,
    );
    assert_series(&p[0], &[NA, NA, NA, 0., 0., 0., 0., 1.]);
    assert_series(&p[1], &[NA, NA, NA, 4., 4., 4., 4., 8.]);
    assert_series(&p[2], &[0., 1., 2., 3., 4., 5., 6., 7.]);
}

#[test]
fn ticker_and_timeframe_helpers_accept_series_strings() {
    let p = run(
        "t = ticker.new(\"X\", bar_index % 2 == 0 ? \"TEST\" : \"OTHER\")\n\
         plot(t == \"X:TEST\" ? 1 : 0)\n\
         plot(ticker.standard(ticker.heikinashi(t)) == t ? 1 : 0)\n\
         plot(timeframe.in_seconds(bar_index % 2 == 0 ? \"60\" : \"1D\"))\n\
         plot(timeframe.change(bar_index < 4 ? \"1D\" : \"240\") ? 1 : 0)\n\
         plot(request.security(ticker.new(\"X\", \"OTHER\"), \"240\", close))",
        8,
    );
    assert_series(&p[0], &[1., 0., 1., 0., 1., 0., 1., 0.]);
    assert_series(&p[1], &[1.; 8]);
    let d = 86_400.;
    assert_series(&p[2], &[3600., d, 3600., d, 3600., d, 3600., d]);
    assert_series(&p[3], &[1., 0., 0., 0., 1., 0., 0., 0.]);
    assert_series(&p[4], &[NA, NA, NA, 40., 40., 40., 40., 80.]);
}
