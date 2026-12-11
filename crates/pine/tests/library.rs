//! Golden tests for the built-in indicator library: every script runs over
//! `tests/data/bars.csv` with default inputs and each plot must equal the
//! value computed directly with `candela-ta` (or a plain formula) on the same
//! bars. The JSON snapshots in `tests/expected/lib_*.json` (see
//! `tests/runtime.rs`) additionally freeze colours and metadata.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::path::Path;

use candela_model::Bar;
use candela_pine::{
    HostContext, Limits, OutputKind, Runtime, builtin_script, builtin_scripts, compile,
};
use candela_ta as ta;

fn bars() -> Vec<Bar> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/bars.csv");
    fs::read_to_string(path)
        .unwrap()
        .lines()
        .skip(1)
        .filter(|l| !l.trim().is_empty())
        .map(|l| {
            let f: Vec<f64> = l.split(',').map(|x| x.parse().unwrap()).collect();
            Bar {
                time: f[0] as i64,
                open: f[1],
                high: f[2],
                low: f[3],
                close: f[4],
                volume: f[5],
            }
        })
        .collect()
}

struct Series {
    open: Vec<f64>,
    high: Vec<f64>,
    low: Vec<f64>,
    close: Vec<f64>,
    volume: Vec<f64>,
    hlc3: Vec<f64>,
    time: Vec<i64>,
}

fn series(bars: &[Bar]) -> Series {
    Series {
        open: bars.iter().map(|b| b.open).collect(),
        high: bars.iter().map(|b| b.high).collect(),
        low: bars.iter().map(|b| b.low).collect(),
        close: bars.iter().map(|b| b.close).collect(),
        volume: bars.iter().map(|b| b.volume).collect(),
        hlc3: bars
            .iter()
            .map(|b| (b.high + b.low + b.close) / 3.0)
            .collect(),
        time: bars.iter().map(|b| b.time).collect(),
    }
}

/// Runs a built-in with default inputs; returns `(title, values)` per `plot()`.
fn run(id: &str) -> Vec<(String, Vec<f64>)> {
    let script = builtin_script(id).unwrap();
    let program = compile(script.source).unwrap();
    let mut rt = Runtime::new(program, HostContext::default(), Limits::default());
    let outs = rt.run_history(&bars()).unwrap();
    rt.info()
        .plots
        .iter()
        .filter(|p| p.kind == OutputKind::Plot)
        .map(|p| {
            let values = outs
                .iter()
                .map(|o| o.plots[p.id as usize].values[0])
                .collect();
            (p.title().to_owned(), values)
        })
        .collect()
}

fn plot<'a>(plots: &'a [(String, Vec<f64>)], title: &str) -> &'a [f64] {
    &plots
        .iter()
        .find(|(t, _)| t == title)
        .unwrap_or_else(|| panic!("no plot {title:?}"))
        .1
}

#[track_caller]
fn assert_same(actual: &[f64], expected: &[f64], what: &str) {
    assert!(
        compare(actual, expected, what) > 0,
        "{what}: no values to compare"
    );
}

/// Compares two series (na must match na); returns the number of non-na values.
#[track_caller]
fn compare(actual: &[f64], expected: &[f64], what: &str) -> usize {
    assert_eq!(actual.len(), expected.len(), "{what}: length");
    let mut valid = 0;
    for (i, (a, e)) in actual.iter().zip(expected).enumerate() {
        if e.is_nan() {
            assert!(a.is_nan(), "{what}[{i}]: expected na, got {a}");
            continue;
        }
        valid += 1;
        let tol = 1e-9 * e.abs().max(1.0);
        assert!((a - e).abs() <= tol, "{what}[{i}]: {a} != {e}");
    }
    valid
}

#[test]
fn moving_averages() {
    let s = series(&bars());
    assert_same(plot(&run("sma"), "SMA"), &ta::sma(&s.close, 9), "sma");
    assert_same(plot(&run("ema"), "EMA"), &ta::ema(&s.close, 9), "ema");
    assert_same(plot(&run("wma"), "WMA"), &ta::wma(&s.close, 9), "wma");
    let mut day = None;
    let new_session: Vec<bool> = s
        .time
        .iter()
        .map(|t| {
            let d = t.div_euclid(86_400_000);
            let new = day != Some(d);
            day = Some(d);
            new
        })
        .collect();
    assert!(
        new_session.iter().filter(|n| **n).count() > 1,
        "data spans days"
    );
    assert_same(
        plot(&run("vwap"), "VWAP"),
        &ta::vwap(&s.hlc3, &s.volume, &new_session),
        "vwap",
    );
}

#[test]
fn bands_and_channels() {
    let s = series(&bars());
    let p = run("bb");
    let (basis, upper, lower) = ta::bb(&s.close, 20, 2.0);
    assert_same(plot(&p, "Basis"), &basis, "bb basis");
    assert_same(plot(&p, "Upper"), &upper, "bb upper");
    assert_same(plot(&p, "Lower"), &lower, "bb lower");

    let p = run("donchian");
    let hi = ta::highest(&s.high, 20);
    let lo = ta::lowest(&s.low, 20);
    let mid: Vec<f64> = hi.iter().zip(&lo).map(|(h, l)| (h + l) / 2.0).collect();
    assert_same(plot(&p, "Upper"), &hi, "dc upper");
    assert_same(plot(&p, "Lower"), &lo, "dc lower");
    assert_same(plot(&p, "Basis"), &mid, "dc basis");

    let p = run("keltner");
    let (basis, upper, lower) = ta::kc(&s.close, &s.high, &s.low, &s.close, 20, 2.0, true);
    assert_same(plot(&p, "Basis"), &basis, "kc basis");
    assert_same(plot(&p, "Upper"), &upper, "kc upper");
    assert_same(plot(&p, "Lower"), &lower, "kc lower");
}

#[test]
fn oscillators() {
    let s = series(&bars());
    assert_same(plot(&run("rsi"), "RSI"), &ta::rsi(&s.close, 14), "rsi");

    let p = run("macd");
    let (m, sig, hist) = ta::macd(&s.close, 12, 26, 9);
    assert_same(plot(&p, "MACD"), &m, "macd");
    assert_same(plot(&p, "Signal"), &sig, "macd signal");
    assert_same(plot(&p, "Histogram"), &hist, "macd hist");

    let p = run("stoch");
    let k = ta::sma(&ta::stoch(&s.close, &s.high, &s.low, 14), 1);
    let d = ta::sma(&k, 3);
    assert_same(plot(&p, "%K"), &k, "stoch k");
    assert_same(plot(&p, "%D"), &d, "stoch d");

    assert_same(plot(&run("cci"), "CCI"), &ta::cci(&s.hlc3, 20), "cci");
}

#[test]
fn volume_and_volatility() {
    let s = series(&bars());
    let p = run("volume");
    assert_same(plot(&p, "Volume"), &s.volume, "volume");
    assert_same(plot(&p, "Volume MA"), &ta::sma(&s.volume, 20), "volume ma");
    assert_same(
        plot(&run("obv"), "OBV"),
        &ta::obv(&s.close, &s.volume),
        "obv",
    );
    assert_same(
        plot(&run("atr"), "ATR"),
        &ta::atr(&s.high, &s.low, &s.close, 14),
        "atr",
    );
}

#[test]
fn trend() {
    let s = series(&bars());
    let p = run("supertrend");
    let (st, dir) = ta::supertrend(&s.high, &s.low, &s.close, 3.0, 10);
    let up: Vec<f64> = st
        .iter()
        .zip(&dir)
        .map(|(v, d)| if *d < 0.0 { *v } else { f64::NAN })
        .collect();
    // `direction < 0 ? na : st`: na direction (warm-up) is not < 0, so st (also na) shows.
    let down: Vec<f64> = st
        .iter()
        .zip(&dir)
        .map(|(v, d)| if *d < 0.0 { f64::NAN } else { *v })
        .collect();
    // The sample data may trend one way only; both sides together must have values.
    let n = compare(plot(&p, "Up Trend"), &up, "supertrend up")
        + compare(plot(&p, "Down Trend"), &down, "supertrend down");
    assert!(n > 40, "supertrend: {n} values");
    let mid: Vec<f64> = s
        .open
        .iter()
        .zip(&s.close)
        .map(|(o, c)| (o + c) / 2.0)
        .collect();
    assert_same(plot(&p, "Body Middle"), &mid, "supertrend body");

    let p = run("dmi");
    let (plus, minus, adx) = ta::dmi(&s.high, &s.low, &s.close, 14, 14);
    assert_same(plot(&p, "+DI"), &plus, "+di");
    assert_same(plot(&p, "-DI"), &minus, "-di");
    assert_same(plot(&p, "ADX"), &adx, "adx");
}

/// Every built-in is covered by one of the tests above.
#[test]
fn library_is_covered() {
    let covered = [
        "sma",
        "ema",
        "wma",
        "vwap",
        "bb",
        "donchian",
        "keltner",
        "rsi",
        "macd",
        "stoch",
        "cci",
        "volume",
        "obv",
        "atr",
        "supertrend",
        "dmi",
        // Strategies: golden reports in tests/expected/lib_*.json, semantics in tests/strategy.rs.
        "ma_cross",
        "rsi_reversion",
        "breakout",
    ];
    for s in builtin_scripts() {
        assert!(covered.contains(&s.id), "{} has no golden test", s.id);
    }
}
