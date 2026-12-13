//! `alert()` frequencies and realtime rollback, `alertcondition()` values and
//! placeholder formatting through the runtime. The golden run is
//! `tests/scripts/run_alerts.pine` (in `tests/runtime.rs`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeMap;

use candela_model::Bar;
use candela_pine::{
    AlertEvent, AlertFreq, HostContext, Limits, Lit, Runtime, ScriptOutput, compile,
    format_alert_message,
};

fn bar(i: i64, close: f64) -> Bar {
    Bar {
        time: 1_704_067_200_000 + i * 60_000,
        open: 100.0,
        high: close.max(100.0) + 1.0,
        low: close.min(100.0) - 1.0,
        close,
        volume: 10.0,
    }
}

fn runtime(src: &str) -> Runtime {
    Runtime::new(
        compile(src).unwrap_or_else(|d| panic!("{d:?}")),
        HostContext::default(),
        Limits::default(),
    )
}

fn messages(out: &ScriptOutput) -> Vec<&str> {
    out.alerts.iter().map(|e| e.message.as_str()).collect()
}

const HEADER: &str = "//@version=6\nindicator(\"a\")\n";

#[test]
fn once_per_bar_fires_on_the_first_update_only() {
    let src = format!("{HEADER}if close > 100\n    alert(\"up \" + str.tostring(close))\n");
    let mut rt = runtime(&src);
    // first tick below the threshold: nothing
    assert!(rt.update(&bar(0, 99.0), false).unwrap().alerts.is_empty());
    // the first tick above fires once...
    let out = rt.update(&bar(0, 101.0), false).unwrap();
    assert_eq!(
        out.alerts,
        vec![AlertEvent {
            message: "up 101".into(),
            freq: AlertFreq::OncePerBar,
            span: out.alerts[0].span,
        }]
    );
    // ...and never again on this bar, not even at the close
    assert!(rt.update(&bar(0, 102.0), false).unwrap().alerts.is_empty());
    assert!(rt.update(&bar(0, 103.0), true).unwrap().alerts.is_empty());
    // a new bar starts over
    assert_eq!(
        messages(&rt.update(&bar(1, 104.0), false).unwrap()),
        ["up 104"]
    );
    assert!(rt.update(&bar(1, 104.0), true).unwrap().alerts.is_empty());
    // history (confirmed only) fires on every qualifying bar
    assert_eq!(
        messages(&rt.update(&bar(2, 105.0), true).unwrap()),
        ["up 105"]
    );
}

#[test]
fn once_per_bar_close_waits_for_the_confirmed_update() {
    let src = format!(
        "{HEADER}if close > 100\n    alert(\"closed \" + str.tostring(close), alert.freq_once_per_bar_close)\n"
    );
    let mut rt = runtime(&src);
    assert!(rt.update(&bar(0, 101.0), false).unwrap().alerts.is_empty());
    assert!(rt.update(&bar(0, 102.0), false).unwrap().alerts.is_empty());
    let out = rt.update(&bar(0, 103.0), true).unwrap();
    assert_eq!(messages(&out), ["closed 103"]);
    assert_eq!(out.alerts[0].freq, AlertFreq::OncePerBarClose);
    // the condition is evaluated on the closing values
    assert!(rt.update(&bar(1, 101.0), false).unwrap().alerts.is_empty());
    assert!(rt.update(&bar(1, 99.0), true).unwrap().alerts.is_empty());
}

#[test]
fn freq_all_fires_on_every_update_and_call() {
    let src =
        format!("{HEADER}for i = 1 to 2\n    alert(\"call \" + str.tostring(i), alert.freq_all)\n");
    let mut rt = runtime(&src);
    for _ in 0..2 {
        let out = rt.update(&bar(0, 101.0), false).unwrap();
        assert_eq!(messages(&out), ["call 1", "call 2"]);
        assert_eq!(out.alerts[0].span, out.alerts[1].span);
    }
    assert_eq!(
        messages(&rt.update(&bar(0, 101.0), true).unwrap()),
        ["call 1", "call 2"]
    );
}

#[test]
fn once_per_bar_is_tracked_per_call_instance() {
    // one alert() in a helper, called from two places, and a loop calling the
    // same instance twice
    let src = format!(
        "{HEADER}warn(what) =>\n    alert(what)\nwarn(\"a\")\nwarn(\"b\")\nfor i = 1 to 3\n    alert(\"loop \" + str.tostring(i))\n"
    );
    let mut rt = runtime(&src);
    let out = rt.update(&bar(0, 101.0), false).unwrap();
    assert_eq!(messages(&out), ["a", "b", "loop 1"]);
    assert_eq!(out.alerts[0].span, out.alerts[1].span);
    assert!(rt.update(&bar(0, 101.0), true).unwrap().alerts.is_empty());
}

#[test]
fn unconfirmed_alerts_do_not_mutate_committed_state() {
    // the message reads var and ta.* state that an unconfirmed update must
    // not commit
    let src = format!(
        "{HEADER}var int n = 0\nn += 1\ns = ta.cum(close)\nalert(str.tostring(n) + \" \" + str.tostring(s), alert.freq_all)\nplot(n)\n"
    );
    let bars: Vec<Bar> = (0..4).map(|i| bar(i, 100.0 + i as f64)).collect();
    let history: Vec<String> = {
        let mut rt = runtime(&src);
        bars.iter()
            .map(|b| rt.update(b, true).unwrap().alerts[0].message.clone())
            .collect()
    };
    assert_eq!(history, ["1 100", "2 201", "3 303", "4 406"]);
    let mut rt = runtime(&src);
    for (i, b) in bars.iter().enumerate() {
        for close in [90.0, 95.0, b.close] {
            let out = rt.update(&Bar { close, ..*b }, false).unwrap();
            assert_eq!(out.alerts.len(), 1);
        }
        let tick = rt.update(b, false).unwrap();
        assert_eq!(tick.alerts[0].message, history[i], "tick {i}");
        let done = rt.update(b, true).unwrap();
        assert_eq!(done.alerts[0].message, history[i], "close {i}");
    }
}

#[test]
fn a_failed_update_does_not_mark_alerts_as_fired() {
    // the alert fires before the failing history reference (beyond max_bars_back)
    let src = format!("{HEADER}alert(\"x\")\nx = close < 50 ? close[10] : close\n");
    let mut rt = Runtime::new(
        compile(&src).unwrap(),
        HostContext::default(),
        Limits {
            max_bars_back: 5,
            ..Limits::default()
        },
    );
    assert!(rt.update(&bar(0, 40.0), false).is_err());
    assert_eq!(messages(&rt.update(&bar(0, 101.0), false).unwrap()), ["x"]);
}

#[test]
fn alert_conditions_are_raw_per_update() {
    let src = format!(
        "{HEADER}alertcondition(close > 100, \"Above\", \"{{{{ticker}}}} above 100\")\nalertcondition(na(close[1]), \"First\")\nalertcondition(close > 1000)\n"
    );
    let mut rt = runtime(&src);
    let info = rt.info().alert_conditions.clone();
    assert_eq!(info.len(), 3);
    assert_eq!((info[0].id, info[0].title.as_str()), (0, "Above"));
    assert_eq!(info[0].message, "{{ticker}} above 100");
    assert_eq!(
        (info[1].title.as_str(), info[1].message.as_str()),
        ("First", "")
    );
    assert_eq!(info[2].title, "");
    // ticks report the value of that tick; nothing is remembered between them
    assert_eq!(
        rt.update(&bar(0, 101.0), false).unwrap().alert_conditions,
        [true, true, false]
    );
    assert_eq!(
        rt.update(&bar(0, 99.0), false).unwrap().alert_conditions,
        [false, true, false]
    );
    assert_eq!(
        rt.update(&bar(0, 101.0), true).unwrap().alert_conditions,
        [true, true, false]
    );
    assert_eq!(
        rt.update(&bar(1, 101.0), true).unwrap().alert_conditions,
        [true, false, false]
    );
}

#[test]
fn invalid_freq_from_an_input_is_a_runtime_error() {
    let src = format!("{HEADER}f = input.string(\"often\", \"Freq\")\nalert(\"x\", f)\n");
    let mut rt = runtime(&src);
    let err = rt.update(&bar(0, 101.0), true).unwrap_err();
    assert!(err.message.contains("freq"), "{}", err.message);
    // a valid input value works
    let mut inputs = BTreeMap::new();
    inputs.insert(0, Lit::Str("all".into()));
    let mut rt = Runtime::new(
        compile(&src).unwrap(),
        HostContext {
            inputs,
            ..HostContext::default()
        },
        Limits::default(),
    );
    let out = rt.update(&bar(0, 101.0), true).unwrap();
    assert_eq!(out.alerts[0].freq, AlertFreq::All);
}

#[test]
fn alerts_work_in_strategies() {
    let src = "//@version=6\nstrategy(\"s\")\nif close > 100\n    strategy.entry(\"L\", strategy.long)\n    alert(\"entry\")\nalertcondition(strategy.position_size > 0, \"In position\")\n";
    let mut rt = runtime(src);
    let out = rt.update(&bar(0, 101.0), true).unwrap();
    assert_eq!(messages(&out), ["entry"]);
    assert_eq!(out.alert_conditions, [false]);
    let out = rt.update(&bar(1, 101.0), true).unwrap();
    assert_eq!(out.alert_conditions, [true]);
}

#[test]
fn placeholders_from_the_runtime() {
    let src = "//@version=6\nindicator(\"p\")\nplot(close * 2, \"Double\")\nhline(50, \"Level\")\nplotshape(close > 100, \"Up\")\nplotcandle(open, high, low, close, \"Candle\")\nalertcondition(close > 100, \"Up\", \"{{exchange}}:{{ticker}} {{interval}} {{plot_0}} {{plot_1}} {{plot_2}} {{plot_3}} {{plot(\\\"Double\\\")}} {{plot(\\\"Level\\\")}} {{time}} {{timenow}}\")\n";
    let mut host = HostContext {
        timeframe: "1".into(),
        ..HostContext::default()
    };
    host.syminfo.ticker = "ETHUSDT".into();
    host.syminfo.prefix = "BINANCE".into();
    let mut rt = Runtime::new(compile(src).unwrap(), host, Limits::default());
    let b = bar(0, 101.5);
    let out = rt.update(&b, true).unwrap();
    assert_eq!(out.alert_conditions, [true]);
    let p = rt.alert_placeholders(&b, &out, b.time + 61_000);
    let titles: Vec<&str> = p.plots.iter().map(|v| v.title.as_str()).collect();
    assert_eq!(titles, ["Double", "Up", "Candle"]);
    assert_eq!(
        format_alert_message(&rt.info().alert_conditions[0].message, &p),
        "BINANCE:ETHUSDT 1 203 1 101.5 {{plot_3}} 203 {{plot(\"Level\")}} \
         2024-01-01T00:00:00Z 2024-01-01T00:01:01Z"
    );
}
