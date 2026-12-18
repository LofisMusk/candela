//! Target-independent part of the Pine/indicator bindings: conversions between the core
//! types and the JSON shapes of the TypeScript contract (documented in `crates/AGENTS.md`,
//! section candela-wasm). Kept out of `web.rs` so it is unit-tested natively.
//!
//! Text positions for editors are UTF-16 code units (what JavaScript strings, CodeMirror and
//! Monaco use); Pine spans are UTF-8 byte offsets, so every position is converted here.

use std::{
    cell::RefCell,
    collections::{BTreeMap, HashMap},
};

use candela_chart::{Chart, IndicatorError, Lit, SymInfo};
use candela_pine::{
    Diagnostic, InputInfo, InputKind, LibraryInfo, LibraryPath, OutputKind, Program, ScriptInfo,
    ScriptKind,
};
use serde_json::{Map, Value, json};

/// A position in `src` for editors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextPos {
    /// 1-based line.
    pub line: u32,
    /// 1-based column in UTF-16 code units.
    pub column: u32,
    /// Offset from the start in UTF-16 code units.
    pub offset: u32,
}

/// Converts a UTF-8 byte offset into a [`TextPos`]. Offsets inside a character or past the
/// end are clamped.
pub fn text_pos(src: &str, byte: u32) -> TextPos {
    let mut byte = (byte as usize).min(src.len());
    while !src.is_char_boundary(byte) {
        byte -= 1;
    }
    let before = &src[..byte];
    let line_start = before.rfind('\n').map_or(0, |i| i + 1);
    let utf16 = |s: &str| s.encode_utf16().count() as u32;
    TextPos {
        line: before.matches('\n').count() as u32 + 1,
        column: utf16(&before[line_start..]) + 1,
        offset: utf16(before),
    }
}

fn diagnostic_json(src: &str, message: &str, start: u32, end: u32) -> Value {
    let (s, e) = (text_pos(src, start), text_pos(src, end.max(start)));
    json!({
        "severity": "error",
        "message": message,
        "line": s.line,
        "column": s.column,
        "endLine": e.line,
        "endColumn": e.column,
        "from": s.offset,
        "to": e.offset,
        "byteStart": start,
        "byteEnd": end.max(start),
    })
}

/// A compile diagnostic as a `PineDiagnostic`.
pub fn diagnostic(src: &str, d: &Diagnostic) -> Value {
    diagnostic_json(src, &d.message, d.span.start, d.span.end)
}

/// A chart-side error (compile or runtime) as a `PineDiagnostic`, plus `barIndex` for
/// runtime errors.
pub fn indicator_error(src: &str, e: &IndicatorError) -> Value {
    let mut v = diagnostic_json(src, &e.message, e.start, e.end);
    if let (Some(bar), Value::Object(m)) = (e.bar_index, &mut v) {
        m.insert("barIndex".into(), json!(bar));
    }
    v
}

fn color_hex(c: u32) -> String {
    format!("#{c:08X}")
}

/// A Pine literal as JSON: `na` → `null`, colours → `"#RRGGBBAA"`.
pub fn lit_json(l: &Lit) -> Value {
    match l {
        Lit::Na => Value::Null,
        Lit::Bool(b) => json!(b),
        Lit::Int(i) => json!(i),
        Lit::Float(f) if f.is_finite() => json!(f),
        Lit::Float(_) => Value::Null,
        Lit::Str(s) => json!(s),
        Lit::Color(c) => json!(color_hex(*c)),
    }
}

fn parse_color(s: &str) -> Option<u32> {
    let hex = s.strip_prefix('#')?;
    let v = u32::from_str_radix(hex, 16).ok()?;
    match hex.len() {
        6 => Some(v << 8 | 0xFF),
        8 => Some(v),
        _ => None,
    }
}

/// Converts a JSON input value to the literal for an input of `kind`; `None` if it does not
/// fit (wrong type, non-integer for `int`, malformed colour).
pub fn input_lit(kind: InputKind, v: &Value) -> Option<Lit> {
    Some(match kind {
        InputKind::Int | InputKind::Time => {
            let f = v.as_f64()?;
            if f.fract() != 0.0 || !f.is_finite() {
                return None;
            }
            Lit::Int(f as i64)
        }
        InputKind::Float | InputKind::Price => Lit::Float(v.as_f64()?),
        InputKind::Bool => Lit::Bool(v.as_bool()?),
        InputKind::Str
        | InputKind::Source
        | InputKind::Timeframe
        | InputKind::Session
        | InputKind::Symbol
        | InputKind::TextArea => Lit::Str(v.as_str()?.to_owned()),
        InputKind::Color => Lit::Color(parse_color(v.as_str()?)?),
    })
}

/// Parses an inputs object (`{"0": 20, "1": "close"}`, keyed by input id) against the
/// script's inputs. Empty string = no overrides. Unknown ids and values of the wrong type
/// are errors (the host built them from `compilePine().inputs`).
pub fn parse_inputs(json: &str, inputs: &[InputInfo]) -> Result<BTreeMap<u32, Lit>, String> {
    let mut out = BTreeMap::new();
    if json.trim().is_empty() {
        return Ok(out);
    }
    let value: Value = serde_json::from_str(json).map_err(|e| format!("inputs: {e}"))?;
    let Value::Object(map) = value else {
        return Err("inputs: expected an object keyed by input id".into());
    };
    for (key, v) in map {
        let id: u32 = key
            .parse()
            .map_err(|_| format!("inputs: key {key:?} is not an input id"))?;
        let info = inputs
            .iter()
            .find(|i| i.id == id)
            .ok_or_else(|| format!("inputs: the script has no input {id}"))?;
        if v.is_null() {
            continue; // = default
        }
        let lit = input_lit(info.kind, &v)
            .ok_or_else(|| format!("inputs: {v} does not fit input {id} ({:?})", info.kind))?;
        out.insert(id, lit);
    }
    Ok(out)
}

fn kind_name(k: InputKind) -> &'static str {
    match k {
        InputKind::Int => "int",
        InputKind::Float => "float",
        InputKind::Bool => "bool",
        InputKind::Str => "string",
        InputKind::Color => "color",
        InputKind::Source => "source",
        InputKind::Timeframe => "timeframe",
        InputKind::Time => "time",
        InputKind::Price => "price",
        InputKind::Session => "session",
        InputKind::Symbol => "symbol",
        InputKind::TextArea => "text_area",
    }
}

fn output_name(k: OutputKind) -> &'static str {
    match k {
        OutputKind::Plot => "plot",
        OutputKind::Shape => "plotshape",
        OutputKind::Char => "plotchar",
        OutputKind::Arrow => "plotarrow",
        OutputKind::Candle => "plotcandle",
        OutputKind::Bar => "plotbar",
        OutputKind::Hline => "hline",
        OutputKind::Fill => "fill",
        OutputKind::Bgcolor => "bgcolor",
        OutputKind::Barcolor => "barcolor",
    }
}

/// One input as a `PineInput`. Props other than the well-known ones are dropped.
pub fn input_json(i: &InputInfo) -> Value {
    let mut m = Map::new();
    m.insert("id".into(), json!(i.id));
    m.insert("kind".into(), json!(kind_name(i.kind)));
    m.insert("title".into(), json!(i.title()));
    m.insert("defval".into(), lit_json(&i.defval));
    m.insert(
        "options".into(),
        Value::Array(i.options.iter().map(lit_json).collect()),
    );
    for p in &i.props {
        let key = match p.name.as_str() {
            "minval" => "min",
            "maxval" => "max",
            "step" => "step",
            "group" => "group",
            "tooltip" => "tooltip",
            "inline" => "inline",
            "confirm" => "confirm",
            "display" => "display",
            _ => continue,
        };
        m.insert(key.into(), lit_json(&p.value));
    }
    Value::Object(m)
}

/// Script metadata (title, overlay, inputs, outputs, alert conditions) as JSON.
pub fn script_json(info: &ScriptInfo) -> Map<String, Value> {
    let mut m = Map::new();
    m.insert("kind".into(), json!(info.kind().as_str()));
    m.insert("title".into(), json!(info.title));
    m.insert("shortTitle".into(), json!(info.shorttitle));
    m.insert("overlay".into(), json!(info.overlay));
    m.insert("precision".into(), json!(info.precision));
    m.insert("format".into(), json!(info.format));
    m.insert(
        "inputs".into(),
        Value::Array(info.inputs.iter().map(input_json).collect()),
    );
    m.insert(
        "outputs".into(),
        Value::Array(
            info.plots
                .iter()
                .map(|p| json!({ "id": p.id, "kind": output_name(p.kind), "title": p.title() }))
                .collect(),
        ),
    );
    m.insert(
        "alertConditions".into(),
        Value::Array(
            info.alert_conditions
                .iter()
                .map(|c| json!({ "id": c.id, "title": c.title, "message": c.message }))
                .collect(),
        ),
    );
    m
}

thread_local! {
    /// Library sources by import path (`setPineLibraries`); wasm is single-threaded.
    static LIBRARIES: RefCell<HashMap<LibraryPath, String>> = RefCell::new(HashMap::new());
}

/// `setPineLibraries(json)`: replaces the library sources imports resolve to,
/// `{ "owner/Name/version": source }` (as `POST /libraries/resolve` returns them).
/// Returns how many were loaded; malformed JSON or paths are an `Err`.
pub fn set_pine_libraries(json: &str) -> Result<usize, String> {
    let map: BTreeMap<String, String> =
        serde_json::from_str(json).map_err(|e| format!("libraries: {e}"))?;
    let mut libs = HashMap::with_capacity(map.len());
    for (path, source) in map {
        let p = LibraryPath::parse(&path)
            .ok_or_else(|| format!("libraries: '{path}' is not a path like 'user/Library/1'"))?;
        libs.insert(p, source);
    }
    let n = libs.len();
    LIBRARIES.with(|l| *l.borrow_mut() = libs);
    Ok(n)
}

/// Compiles `src` with the libraries from [`set_pine_libraries`].
pub fn compile(src: &str) -> Result<Program, Vec<Diagnostic>> {
    LIBRARIES.with(|l| candela_pine::compile_with(src, &*l.borrow()))
}

/// `pineImports(source)`: the `import` statements of a source (also of one that
/// does not compile), `{ path, owner, name, version, alias, line, column, from, to }[]`.
pub fn pine_imports(src: &str) -> Value {
    Value::Array(
        candela_pine::imports(src)
            .iter()
            .map(|i| {
                let (s, e) = (text_pos(src, i.span.start), text_pos(src, i.span.end));
                json!({
                    "path": i.path.to_string(),
                    "owner": i.path.owner,
                    "name": i.path.name,
                    "version": i.path.version,
                    "alias": i.alias,
                    "line": s.line,
                    "column": s.column,
                    "from": s.offset,
                    "to": e.offset,
                })
            })
            .collect(),
    )
}

/// A library's declaration and exports (`compilePine(...).library`).
pub fn library_json(lib: &LibraryInfo) -> Value {
    json!({
        "title": lib.title,
        "overlay": lib.overlay,
        "dynamicRequests": lib.dynamic_requests,
        "exports": lib.exports.iter().map(|e| json!({
            "kind": e.kind.as_str(),
            "name": e.name,
            "signature": e.signature,
            "doc": e.doc,
        })).collect::<Vec<_>>(),
    })
}

/// `compilePine(source)`: `{ ok, kind, diagnostics, title?, ... }`. On errors
/// `kind` still comes from the declaration statement (`null` if none parsed).
pub fn compile_pine(src: &str) -> Value {
    match compile(src) {
        Ok(program) => {
            let mut m = script_json(program.info());
            if let Some(lib) = &program.info().library {
                m.insert("library".into(), library_json(lib));
            }
            m.insert("ok".into(), json!(true));
            m.insert("upgraded".into(), json!(program.upgraded()));
            m.insert("diagnostics".into(), json!([]));
            Value::Object(m)
        }
        Err(diags) => json!({
            "ok": false,
            "kind": candela_pine::script_kind(src).map(ScriptKind::as_str),
            "diagnostics": diags.iter().map(|d| diagnostic(src, d)).collect::<Vec<_>>(),
        }),
    }
}

/// `upgradePine(source)`: `{ ok: true, fromVersion, changed, source, changes }` (v6 and
/// unversioned sources come back unchanged) or `{ ok: false, diagnostics }` for versions
/// below 4 and constructs that cannot be converted. `changes[i]` positions refer to the
/// original source.
pub fn upgrade_pine(src: &str) -> Value {
    match candela_pine::upgrade(src) {
        Ok(up) => json!({
            "ok": true,
            "fromVersion": up.from_version,
            "changed": up.changed(),
            "source": up.source,
            "changes": up
                .changes
                .iter()
                .map(|c| {
                    let (s, e) = (text_pos(src, c.span.start), text_pos(src, c.span.end));
                    json!({
                        "message": c.message,
                        "line": s.line,
                        "column": s.column,
                        "from": s.offset,
                        "to": e.offset,
                    })
                })
                .collect::<Vec<_>>(),
        }),
        Err(diags) => json!({
            "ok": false,
            "diagnostics": diags.iter().map(|d| diagnostic(src, d)).collect::<Vec<_>>(),
        }),
    }
}

/// `chart.indicatorLogs(id)`: `PineLog[]` (oldest first), `null` for an unknown id.
pub fn indicator_logs(chart: &Chart, id: u32) -> Value {
    let Some(ind) = chart.indicator(candela_chart::IndicatorId(id)) else {
        return Value::Null;
    };
    let src = ind.source();
    Value::Array(
        ind.logs()
            .map(|l| {
                let (s, e) = (text_pos(src, l.span.start), text_pos(src, l.span.end));
                json!({
                    "level": l.level.name(),
                    "message": l.message,
                    "barIndex": l.bar_index,
                    "time": l.time,
                    "confirmed": l.confirmed,
                    "line": s.line,
                    "column": s.column,
                    "from": s.offset,
                    "to": e.offset,
                })
            })
            .collect(),
    )
}

/// `listBuiltinIndicators()`.
pub fn builtin_list() -> Value {
    Value::Array(
        candela_pine::builtin_scripts()
            .iter()
            .map(|s| {
                json!({
                    "id": s.id,
                    "title": s.title,
                    "shortTitle": s.short_title,
                    "category": s.category,
                })
            })
            .collect(),
    )
}

/// `chart.addIndicator(source, inputs)`: `{ ok: true, id }` or `{ ok: false, diagnostics }`.
/// Malformed `inputs` is an `Err` (thrown in JS: it is a host bug, not a script error).
pub fn add_indicator(chart: &mut Chart, src: &str, inputs: &str) -> Result<Value, String> {
    let program = match compile(src) {
        Ok(p) => p,
        Err(diags) => {
            return Ok(json!({
                "ok": false,
                "diagnostics": diags.iter().map(|d| diagnostic(src, d)).collect::<Vec<_>>(),
            }));
        }
    };
    let inputs = parse_inputs(inputs, &program.info().inputs)?;
    let id = chart.add_indicator_program(src, program, inputs);
    Ok(json!({ "ok": true, "id": id.0 }))
}

/// `chart.setIndicatorInputs(id, inputs)`: `false` if there is no such indicator.
pub fn set_indicator_inputs(chart: &mut Chart, id: u32, inputs: &str) -> Result<bool, String> {
    let id = candela_chart::IndicatorId(id);
    let Some(ind) = chart.indicator(id) else {
        return Ok(false);
    };
    let inputs = parse_inputs(inputs, &ind.info().inputs)?;
    Ok(chart.set_indicator_inputs(id, inputs))
}

/// `chart.indicators()`: the state of every indicator, in the order they were added.
pub fn indicators(chart: &Chart) -> Value {
    Value::Array(
        chart
            .indicators()
            .iter()
            .map(|ind| {
                let mut m = script_json(ind.info());
                m.insert("id".into(), json!(ind.id().0));
                m.insert("pane".into(), json!(chart.indicator_pane(ind.id())));
                m.insert("visible".into(), json!(ind.visible()));
                let values: Map<String, Value> = ind
                    .info()
                    .inputs
                    .iter()
                    .zip(ind.input_values())
                    .map(|(i, v)| (i.id.to_string(), lit_json(v)))
                    .collect();
                m.insert("inputValues".into(), Value::Object(values));
                m.insert("inputsSummary".into(), json!(ind.inputs_summary()));
                m.insert("logCount".into(), json!(ind.logs().count()));
                m.insert(
                    "requests".into(),
                    Value::Array(
                        ind.requests()
                            .iter()
                            .map(crate::requests::request_json)
                            .collect(),
                    ),
                );
                m.insert("loading".into(), json!(ind.loading()));
                m.insert(
                    "error".into(),
                    ind.error()
                        .map_or(Value::Null, |e| indicator_error(ind.source(), e)),
                );
                Value::Object(m)
            })
            .collect(),
    )
}

/// `chart.indicatorDrawings(id)`: the Pine drawing objects (`line`, `label`, `box`,
/// `table`, `polyline`, `linefill`) that exist after the indicator's last update, as the
/// camelCase JSON of `candela_pine::drawing::Drawings`; `null` for an unknown id. The chart
/// draws them itself; this is for hosts that list or export them.
pub fn indicator_drawings(chart: &Chart, id: u32) -> Value {
    chart
        .indicator(candela_chart::IndicatorId(id))
        .and_then(|ind| serde_json::to_value(ind.drawings()).ok())
        .unwrap_or(Value::Null)
}

/// Parses `setScriptContext` JSON: `SymInfo` fields in camelCase (all optional) plus
/// `timeframe`. Returns the context and the timeframe string.
pub fn script_context(json: &str) -> Result<(SymInfo, String), String> {
    let v: Value = serde_json::from_str(json).map_err(|e| format!("script context: {e}"))?;
    let Value::Object(m) = v else {
        return Err("script context: expected an object".into());
    };
    let mut s = SymInfo::default();
    let text = |k: &str, dst: &mut String| {
        if let Some(x) = m.get(k).and_then(Value::as_str) {
            *dst = x.to_owned();
        }
    };
    text("ticker", &mut s.ticker);
    text("prefix", &mut s.prefix);
    text("description", &mut s.description);
    text("currency", &mut s.currency);
    text("baseCurrency", &mut s.basecurrency);
    text("type", &mut s.kind);
    text("timezone", &mut s.timezone);
    text("session", &mut s.session);
    if let Some(x) = m.get("mintick").and_then(Value::as_f64) {
        s.mintick = x;
    }
    if let Some(x) = m.get("pointValue").and_then(Value::as_f64) {
        s.pointvalue = x;
    }
    let timeframe = m
        .get("timeframe")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    Ok((s, timeframe))
}

#[cfg(test)]
mod tests {
    use super::*;
    use candela_chart::Bar;

    #[test]
    fn utf16_positions() {
        let src = "a\n// żółw 🐢\nx";
        assert_eq!(
            text_pos(src, 0),
            TextPos {
                line: 1,
                column: 1,
                offset: 0
            }
        );
        let x = src.rfind('x').unwrap() as u32;
        // "// żółw 🐢\n" = 10 UTF-16 units + newline; the turtle is a surrogate pair.
        assert_eq!(
            text_pos(src, x),
            TextPos {
                line: 3,
                column: 1,
                offset: 13
            }
        );
        let turtle = src.find('🐢').unwrap() as u32;
        assert_eq!(text_pos(src, turtle).column, 9);
        assert_eq!(text_pos(src, turtle + 1), text_pos(src, turtle), "clamped");
        assert_eq!(text_pos(src, 9999).offset, 14);
    }

    #[test]
    fn compile_reports_metadata_and_errors() {
        let src = "//@version=6\nindicator(\"Mine\", \"M\", overlay = true)\nlen = input.int(14, \"Length\", minval = 1, group = \"G\")\nsrc = input.source(close)\ncol = input.color(#FF0000)\nplot(ta.sma(src, len), \"S\", color = col)\n";
        let v = compile_pine(src);
        assert_eq!(v["ok"], true);
        assert_eq!(v["title"], "Mine");
        assert_eq!(v["shortTitle"], "M");
        assert_eq!(v["overlay"], true);
        let inputs = v["inputs"].as_array().unwrap();
        assert_eq!(inputs[0]["kind"], "int");
        assert_eq!(inputs[0]["title"], "Length");
        assert_eq!(inputs[0]["defval"], 14);
        assert_eq!(inputs[0]["min"], 1);
        assert_eq!(inputs[0]["group"], "G");
        assert_eq!(inputs[1]["kind"], "source");
        assert_eq!(inputs[1]["defval"], "close");
        assert_eq!(inputs[2]["defval"], "#FF0000FF");
        assert_eq!(v["outputs"][0]["kind"], "plot");
        assert_eq!(v["outputs"][0]["title"], "S");
        assert_eq!(v["alertConditions"], json!([]));

        let alerts = "//@version=6\nindicator(\"A\")\nalertcondition(close > open, \"Up\", \"{{ticker}} up\")\nalertcondition(close < open)\n";
        assert_eq!(
            compile_pine(alerts)["alertConditions"],
            json!([
                { "id": 0, "title": "Up", "message": "{{ticker}} up" },
                { "id": 1, "title": "", "message": "" },
            ])
        );

        let bad = "//@version=6\nindicator(\"ä\")\nplot(nope)\n";
        let v = compile_pine(bad);
        assert_eq!(v["ok"], false);
        let d = &v["diagnostics"][0];
        assert_eq!(d["severity"], "error");
        assert_eq!(d["line"], 3);
        assert_eq!(d["column"], 6);
        // "ä" is two UTF-8 bytes but one UTF-16 unit.
        assert_eq!(
            d["from"].as_u64().unwrap() + 1,
            d["byteStart"].as_u64().unwrap()
        );
        assert!(d["to"].as_u64() > d["from"].as_u64());
    }

    #[test]
    fn compile_reports_the_declaration_kind() {
        let cases = [
            (
                "//@version=6\nindicator(\"i\")\nplot(close)\n",
                true,
                json!("indicator"),
            ),
            (
                "// header comment\n//@version=6\n// strategy(\"not this\")\n\nstrategy(\"s\", overlay = true)\nif close > open\n    strategy.entry(\"L\", strategy.long)\n",
                true,
                json!("strategy"),
            ),
            // Errors keep the kind: libraries do not compile yet, typos still parse.
            (
                "//@version=6\nlibrary(\"L\")\nexport f() => 1\n",
                true,
                json!("library"),
            ),
            (
                "//@version=6\nstrategy(\"s\")\nplot(nope)\n",
                false,
                json!("strategy"),
            ),
            (
                "//@version=6\nindicator(\"y\")\nstrategy.entry(\"L\", strategy.long)\n",
                false,
                json!("indicator"),
            ),
            ("//@version=6\nplot(close)\n", false, Value::Null),
            ("", false, Value::Null),
        ];
        for (src, ok, kind) in cases {
            let v = compile_pine(src);
            assert_eq!(v["ok"], ok, "{src}");
            assert_eq!(v["kind"], kind, "{src}");
        }
    }

    #[test]
    fn inputs_are_typed_by_the_script() {
        let src = "//@version=6\nindicator(\"x\")\na = input.int(1)\nb = input.float(1.0)\nc = input.color(#000000)\nd = input.bool(true)\nplot(a + b)\n";
        let program = candela_pine::compile(src).unwrap();
        let inputs = &program.info().inputs;
        let got = parse_inputs(
            r##"{"0": 5, "1": 2, "2": "#11223344", "3": false}"##,
            inputs,
        )
        .unwrap();
        assert_eq!(got[&0], Lit::Int(5));
        assert_eq!(got[&1], Lit::Float(2.0));
        assert_eq!(got[&2], Lit::Color(0x1122_3344));
        assert_eq!(got[&3], Lit::Bool(false));
        assert!(parse_inputs("", inputs).unwrap().is_empty());
        assert!(parse_inputs(r#"{"0": null}"#, inputs).unwrap().is_empty());
        assert!(parse_inputs(r#"{"0": 1.5}"#, inputs).is_err());
        assert!(parse_inputs(r#"{"9": 1}"#, inputs).is_err());
        assert!(parse_inputs(r#"{"2": "red"}"#, inputs).is_err());
        assert!(parse_inputs("[1]", inputs).is_err());
        assert!(parse_inputs("{", inputs).is_err());
    }

    #[test]
    fn upgrade_json() {
        let src = "//@version=4\nstudy(\"é\")\nplot(sma(close, 3))\n";
        let r = upgrade_pine(src);
        assert_eq!(r["ok"], true);
        assert_eq!(r["fromVersion"], 4);
        assert_eq!(r["changed"], true);
        assert_eq!(
            r["source"],
            "//@version=6\nindicator(\"é\")\nplot(ta.sma(close, 3))\n"
        );
        let sma = r["changes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["message"] == "`sma` → `ta.sma`")
            .unwrap();
        // UTF-16 offsets: "é" is one unit, two bytes
        assert_eq!(sma["line"], 3);
        assert_eq!(sma["from"], 29);
        assert_eq!(compile_pine(src)["upgraded"], true);
        let bad = upgrade_pine("//@version=3\nstudy(\"x\")\n");
        assert_eq!(bad["ok"], false);
        assert_eq!(bad["diagnostics"][0]["line"], 1);
    }

    #[test]
    fn logs_json() {
        let mut chart = Chart::new(800.0, 600.0, 1.0);
        chart.set_bars(
            (0..5)
                .map(|i| Bar {
                    time: i * 60_000,
                    open: 1.0,
                    high: 1.0,
                    low: 1.0,
                    close: 1.0,
                    volume: 1.0,
                })
                .collect(),
        );
        let src = "//@version=6\nindicator(\"l\")\nif bar_index == 2\n    log.warning(\"two\")\nplot(close)\n";
        let id = add_indicator(&mut chart, src, "").unwrap()["id"]
            .as_u64()
            .unwrap() as u32;
        let logs = indicator_logs(&chart, id);
        assert_eq!(logs[0]["level"], "warning");
        assert_eq!(logs[0]["message"], "two");
        assert_eq!(logs[0]["barIndex"], 2);
        assert_eq!(logs[0]["line"], 4);
        assert_eq!(indicators(&chart)[0]["logCount"], 1);
        assert_eq!(indicator_logs(&chart, 99), Value::Null);
    }

    #[test]
    fn chart_round_trip() {
        let mut chart = Chart::new(800.0, 600.0, 1.0);
        chart.set_bars(
            (0..100)
                .map(|i| Bar {
                    time: i * 60_000,
                    open: 10.0,
                    high: 11.0,
                    low: 9.0,
                    close: 10.0 + (i % 7) as f64,
                    volume: 1.0,
                })
                .collect(),
        );
        let rsi = candela_pine::builtin_script("rsi").unwrap().source;
        let r = add_indicator(&mut chart, rsi, r#"{"0": 7}"#).unwrap();
        assert_eq!(r["ok"], true);
        let id = r["id"].as_u64().unwrap() as u32;
        let list = indicators(&chart);
        assert_eq!(list[0]["id"], id);
        assert_eq!(list[0]["pane"], 1);
        assert_eq!(list[0]["visible"], true);
        assert_eq!(list[0]["inputValues"]["0"], 7);
        assert!(list[0]["error"].is_null());
        assert!(set_indicator_inputs(&mut chart, id, r#"{"0": 9}"#).unwrap());
        assert_eq!(indicators(&chart)[0]["inputValues"]["0"], 9);
        assert!(!set_indicator_inputs(&mut chart, 999, "{}").unwrap());
        assert!(set_indicator_inputs(&mut chart, id, r#"{"0": "x"}"#).is_err());

        let r = add_indicator(&mut chart, "plot(", "").unwrap();
        assert_eq!(r["ok"], false);
        assert!(!r["diagnostics"].as_array().unwrap().is_empty());

        // History beyond `max_bars_back` stops the script on bar 5.
        let boom =
            "//@version=6\nindicator(\"e\")\nn = bar_index == 5 ? 1000000 : 0\nplot(close[n])\n";
        let r = add_indicator(&mut chart, boom, "").unwrap();
        assert_eq!(r["ok"], true);
        let e = &indicators(&chart)[1]["error"];
        assert!(!e["message"].as_str().unwrap().is_empty());
        assert_eq!(e["barIndex"], 5);
        assert_eq!(e["line"], 4);
    }

    #[test]
    fn indicator_drawings_json() {
        let mut chart = Chart::new(800.0, 600.0, 1.0);
        chart.set_bars(
            (0..50)
                .map(|i| Bar {
                    time: i * 60_000,
                    open: 10.0,
                    high: 11.0,
                    low: 9.0,
                    close: 10.0,
                    volume: 1.0,
                })
                .collect(),
        );
        let src = "//@version=6\nindicator(\"d\", overlay = true)\nif bar_index == 49\n    line.new(bar_index - 5, low, bar_index, high, color = #FF000080, extend = extend.right)\n    label.new(bar_index, high, \"hi\", yloc = yloc.abovebar, tooltip = \"tip\")\n    t = table.new(position.bottom_left, 1, 1)\n    table.cell(t, 0, 0, \"c\")\n";
        let r = add_indicator(&mut chart, src, "").unwrap();
        let id = r["id"].as_u64().unwrap() as u32;
        let d = indicator_drawings(&chart, id);
        let line = &d["lines"][0];
        assert_eq!(line["x1"], 44);
        assert_eq!(line["y2"], 11.0);
        assert_eq!(line["color"], "#FF000080");
        assert_eq!(line["extend"], "right");
        assert_eq!(line["xloc"], "bar_index");
        let label = &d["labels"][0];
        assert_eq!(label["yloc"], "abovebar");
        assert_eq!(label["style"], "label_down");
        assert_eq!(label["text"]["text"], "hi");
        assert_eq!(label["tooltip"], "tip");
        assert_eq!(d["tables"][0]["position"], "bottom_left");
        assert_eq!(d["tables"][0]["cells"][0]["text"]["text"], "c");
        assert_eq!(d["boxes"], json!([]));
        assert!(indicator_drawings(&chart, 999).is_null());
    }

    #[test]
    fn builtins_and_context() {
        let list = builtin_list();
        assert!(list.as_array().unwrap().iter().any(|b| b["id"] == "macd"));
        let (s, tf) = script_context(
            r#"{"ticker": "BTCUSDT", "prefix": "BINANCE", "type": "crypto", "mintick": 0.01, "timeframe": "60"}"#,
        )
        .unwrap();
        assert_eq!(s.ticker, "BTCUSDT");
        assert_eq!(s.kind, "crypto");
        assert_eq!(s.mintick, 0.01);
        assert_eq!(tf, "60");
        assert!(script_context("1").is_err());
    }

    const GEO: &str = "//@version=6\nlibrary(\"Geo\")\n//@function Midpoint.\nexport mid(float a, float b) => (a + b) / 2\n";
    const USES: &str =
        "//@version=6\nindicator(\"Uses\")\nimport alice/Geo/1 as g\nplot(g.mid(high, low))\n";

    #[test]
    fn libraries_resolve_from_the_host_set() {
        set_pine_libraries("{}").unwrap();
        let r = compile_pine(USES);
        assert_eq!(r["ok"], false);
        assert_eq!(
            r["diagnostics"][0]["message"],
            "Cannot import 'alice/Geo/1': library not found"
        );
        assert_eq!(r["diagnostics"][0]["line"], 3);

        let n = set_pine_libraries(&json!({ "alice/Geo/1": GEO }).to_string()).unwrap();
        assert_eq!(n, 1);
        let r = compile_pine(USES);
        assert_eq!(r["ok"], true, "{r}");
        assert_eq!(r["kind"], "indicator");
        assert!(r.get("library").is_none());

        let r = compile_pine(GEO);
        assert_eq!(r["kind"], "library");
        assert_eq!(
            r["library"],
            json!({ "title": "Geo", "overlay": false, "dynamicRequests": true,
                    "exports": [{ "kind": "function", "name": "mid", "signature": "mid(float a, float b)", "doc": "Midpoint." }] })
        );

        assert!(set_pine_libraries("[]").is_err());
        assert!(set_pine_libraries(r#"{ "alice/Geo": "" }"#).is_err());
        set_pine_libraries("{}").unwrap();
    }

    #[test]
    fn imports_with_editor_positions() {
        let src =
            "//@version=6\n// ż\nindicator(\"x\")\nimport bob/Bands/12\nimport alice/Geo/1 as g\n";
        let v = pine_imports(src);
        assert_eq!(v[0]["path"], "bob/Bands/12");
        assert_eq!(v[0]["alias"], "Bands");
        assert_eq!(v[0]["version"], 12);
        assert_eq!(v[0]["line"], 4);
        assert_eq!(v[1]["alias"], "g");
        assert_eq!(v[1]["owner"], "alice");
        let from = v[1]["from"].as_u64().unwrap() as usize;
        let utf16: Vec<u16> = src.encode_utf16().collect();
        assert_eq!(String::from_utf16_lossy(&utf16[from..from + 6]), "import");
    }
}
