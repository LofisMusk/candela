//! Drawing tools for the web app: the JSON conversions (target-independent, unit-tested
//! natively) and, on `wasm32`, the `CandelaChart` methods built on them. The TypeScript
//! contract is in `crates/AGENTS.md` (section "TypeScript contract: drawings").
//!
//! A drawing's JSON is the stable format of [`candela_chart::drawings::model`]; hosts store
//! it as-is (localStorage now, a server endpoint later).

use candela_chart::{
    Chart, Drawing, DrawingChanges, DrawingKind, DrawingPoint, DrawingProgress, Measurement,
    ToolKind,
};
use serde_json::{Map, Value, json};

/// All drawings as `DrawingJson[]`, bottom to top.
pub fn drawings_json(chart: &Chart) -> Value {
    Value::Array(
        chart
            .drawings()
            .iter()
            .map(Drawing::to_json_value)
            .collect(),
    )
}

/// Drawings read by [`parse_drawings`], plus the ones that could not be read.
#[derive(Debug)]
pub struct ParsedDrawings {
    /// Valid drawings, in input order.
    pub drawings: Vec<Drawing>,
    /// `{ index, id?, error }` for each skipped entry (newer `version`, unknown kind, ...).
    pub skipped: Vec<Value>,
}

/// Reads `DrawingJson[]` (or `{ drawings: DrawingJson[] }`). Invalid entries are skipped
/// and reported, so one bad drawing never loses the others; the host should keep the raw
/// JSON of skipped ones. Errors only for malformed JSON or a wrong top-level shape.
pub fn parse_drawings(json: &str) -> Result<ParsedDrawings, String> {
    let v: Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let items = match v {
        Value::Array(a) => a,
        Value::Object(mut m) => match m.remove("drawings") {
            Some(Value::Array(a)) => a,
            _ => return Err("expected an array of drawings".into()),
        },
        _ => return Err("expected an array of drawings".into()),
    };
    let mut out = ParsedDrawings {
        drawings: Vec::with_capacity(items.len()),
        skipped: Vec::new(),
    };
    for (index, item) in items.into_iter().enumerate() {
        let id = item.get("id").cloned();
        match Drawing::from_json_value(item) {
            Ok(d) => out.drawings.push(d),
            Err(e) => {
                let mut s = json!({ "index": index, "error": e.to_string() });
                if let (Some(id), Value::Object(m)) = (id, &mut s) {
                    m.insert("id".into(), id);
                }
                out.skipped.push(s);
            }
        }
    }
    Ok(out)
}

/// Applies a JSON merge patch (RFC 7386): objects merge recursively, `null` removes a
/// member, anything else replaces.
pub fn merge_patch(target: &mut Value, patch: &Value) {
    let Value::Object(p) = patch else {
        *target = patch.clone();
        return;
    };
    if !target.is_object() {
        *target = Value::Object(Map::new());
    }
    if let Value::Object(t) = target {
        for (k, v) in p {
            if v.is_null() {
                t.remove(k);
            } else {
                merge_patch(t.entry(k.clone()).or_insert(Value::Null), v);
            }
        }
    }
}

/// `current` with `patch_json` merged in (`{"style":{"color":"#F23645FF"}}`, a full
/// drawing, ...). The id cannot change.
pub fn patch_drawing(current: &Drawing, patch_json: &str) -> Result<Drawing, String> {
    let patch: Value = serde_json::from_str(patch_json).map_err(|e| e.to_string())?;
    if !patch.is_object() {
        return Err("expected a JSON object".into());
    }
    let mut v = current.to_json_value();
    merge_patch(&mut v, &patch);
    let mut d = Drawing::from_json_value(v).map_err(|e| e.to_string())?;
    d.id.clone_from(&current.id);
    Ok(d)
}

/// The example drawings for [`Chart::set_drawing_defaults`] from
/// `{ [kind]: { style?, position? } }`. Absent style fields are the kind's defaults. Kinds
/// this version does not know and entries it cannot read are left out, so stored settings
/// never stop the user from drawing. Errors only for malformed JSON or a wrong shape.
pub fn parse_defaults(json: &str) -> Result<Vec<Drawing>, String> {
    let v: Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let Value::Object(kinds) = v else {
        return Err("expected an object".into());
    };
    let read = |(name, v): (String, Value)| {
        let kind = *DrawingKind::ALL.iter().find(|k| k.as_str() == name)?;
        let points = vec![
            DrawingPoint {
                time: 0,
                price: 0.0
            };
            kind.point_range().0
        ];
        let mut example = Drawing::new("", kind, points).to_json_value();
        for key in ["style", "position"] {
            if let Some(part) = v.get(key) {
                merge_patch(&mut example, &json!({ key: part }));
            }
        }
        Drawing::from_json_value(example).ok()
    };
    Ok(kinds.into_iter().filter_map(read).collect())
}

/// The kind's default style as JSON, without its placeholder text.
fn default_style_json(kind: DrawingKind) -> Value {
    let mut style = kind.default_style();
    style.text.clear();
    serde_json::to_value(style).unwrap_or_default()
}

/// Every kind with what the toolbar and the style bar need to know about it:
/// `{ kind, minClicks, maxClicks, options, style, levels, defaultColor, fillOpacity }[]`.
pub fn kinds_json() -> Value {
    let kinds = DrawingKind::ALL.iter().map(|k| {
        let (min, max) = k.click_range();
        let options: Vec<&str> = k.options().iter().map(|o| o.as_str()).collect();
        json!({
            "kind": k.as_str(),
            "minClicks": min,
            "maxClicks": max,
            "options": options,
            "style": default_style_json(*k),
            "levels": k.default_levels(),
            "defaultColor": k.default_color(),
            "fillOpacity": (f64::from(k.fill_alpha()) * 100.0).round() / 100.0,
        })
    });
    Value::Array(kinds.collect())
}

/// `{ tool, placed, min, max, canFinish }`.
pub fn progress_json(p: &DrawingProgress) -> Value {
    json!({
        "tool": p.tool.as_str(),
        "placed": p.placed,
        "min": p.min,
        "max": p.max,
        "canFinish": p.can_finish,
    })
}

/// `{ created, updated, removed, tool, selection, hidden, progress }`.
pub fn changes_json(c: &DrawingChanges) -> Value {
    json!({
        "created": c.created,
        "updated": c.updated,
        "removed": c.removed,
        "tool": c.tool,
        "selection": c.selection,
        "hidden": c.hidden,
        "progress": c.progress,
    })
}

/// `{ from, to, priceChange, percent, bars, durationMs, active }` (`percent` is `null`
/// when the start price is 0).
pub fn measurement_json(m: &Measurement) -> Value {
    json!({
        "from": { "time": m.from.time, "price": m.from.price },
        "to": { "time": m.to.time, "price": m.to.price },
        "priceChange": m.price_change,
        "percent": if m.percent.is_finite() { json!(m.percent) } else { Value::Null },
        "bars": m.bars,
        "durationMs": m.duration_ms,
        "active": m.active,
    })
}

/// Parses a tool name (`"trend_line"`, ..., `"measure"`, `"zoom"`).
pub fn parse_tool(name: &str) -> Result<ToolKind, String> {
    ToolKind::parse(name).ok_or_else(|| format!("unknown drawing tool {name:?}"))
}

#[cfg(target_arch = "wasm32")]
mod bindings {
    use candela_chart::MagnetMode;
    use wasm_bindgen::prelude::*;

    use super::*;
    use crate::web::{CandelaChart, js_err, to_js};

    #[wasm_bindgen]
    impl CandelaChart {
        /// Picks a drawing tool by name: a drawing kind, `"measure"` or `"zoom"`;
        /// `null`/`undefined` = the cursor.
        #[wasm_bindgen(js_name = setDrawingTool)]
        pub fn set_drawing_tool(&mut self, tool: Option<String>) -> Result<(), JsError> {
            let tool = tool
                .as_deref()
                .map(parse_tool)
                .transpose()
                .map_err(js_err)?;
            self.chart.set_drawing_tool(tool);
            Ok(())
        }

        /// The active tool's name, `undefined` for the cursor.
        #[wasm_bindgen(js_name = drawingTool)]
        pub fn drawing_tool(&self) -> Option<String> {
            self.chart.drawing_tool().map(|t| t.as_str().to_owned())
        }

        /// `"off"`, `"weak"` or `"strong"`.
        #[wasm_bindgen(js_name = setMagnet)]
        pub fn set_magnet(&mut self, mode: &str) -> Result<(), JsError> {
            let m = MagnetMode::parse(mode)
                .ok_or_else(|| JsError::new(&format!("unknown magnet mode {mode:?}")))?;
            self.chart.set_magnet(m);
            Ok(())
        }

        /// The magnet mode.
        pub fn magnet(&self) -> String {
            self.chart.magnet().as_str().to_owned()
        }

        /// Keep the tool after finishing a drawing.
        #[wasm_bindgen(js_name = setStayInDrawingMode)]
        pub fn set_stay_in_drawing_mode(&mut self, stay: bool) {
            self.chart.set_stay_in_drawing_mode(stay);
        }

        /// Hide or show all drawings.
        #[wasm_bindgen(js_name = setDrawingsHidden)]
        pub fn set_drawings_hidden(&mut self, hidden: bool) {
            self.chart.set_drawings_hidden(hidden);
        }

        /// Whether all drawings are hidden.
        #[wasm_bindgen(js_name = drawingsHidden)]
        pub fn drawings_hidden(&self) -> bool {
            self.chart.drawings_hidden()
        }

        /// Lock or unlock all drawings.
        #[wasm_bindgen(js_name = setDrawingsLocked)]
        pub fn set_drawings_locked(&mut self, locked: bool) {
            self.chart.set_drawings_locked(locked);
        }

        /// Whether all drawings are locked.
        #[wasm_bindgen(js_name = drawingsLocked)]
        pub fn drawings_locked(&self) -> bool {
            self.chart.drawings_locked()
        }

        /// Prefix of ids generated by the chart (`<prefix><n>`); use a random one per page
        /// load (e.g. from `crypto.randomUUID()`) so ids never collide in storage.
        #[wasm_bindgen(js_name = setDrawingIdPrefix)]
        pub fn set_drawing_id_prefix(&mut self, prefix: &str) {
            self.chart.set_drawing_id_prefix(prefix);
        }

        /// What new drawings start with, by kind: `{ [kind]: { style?, position? } }`.
        /// Replaces the last call's; other kinds have their defaults. Unknown kinds and
        /// unreadable entries are ignored; throws only for malformed JSON.
        #[wasm_bindgen(js_name = setDrawingDefaults)]
        pub fn set_drawing_defaults(&mut self, json: &str) -> Result<(), JsError> {
            self.chart
                .set_drawing_defaults(parse_defaults(json).map_err(js_err)?);
            Ok(())
        }

        /// All drawings: `DrawingJson[]`.
        pub fn drawings(&self) -> JsValue {
            to_js(&drawings_json(&self.chart))
        }

        /// Replaces all drawings with `DrawingJson[]` (after a symbol switch). Returns
        /// `{ loaded, skipped: { index, id?, error }[] }`; throws only for malformed JSON.
        #[wasm_bindgen(js_name = setDrawings)]
        pub fn set_drawings(&mut self, json: &str) -> Result<JsValue, JsError> {
            let parsed = parse_drawings(json).map_err(js_err)?;
            let loaded = parsed.drawings.len();
            self.chart.set_drawings(parsed.drawings);
            Ok(to_js(
                &json!({ "loaded": loaded, "skipped": parsed.skipped }),
            ))
        }

        /// Adds one `DrawingJson` (an existing id is replaced; a missing id is generated)
        /// and returns its id.
        #[wasm_bindgen(js_name = addDrawing)]
        pub fn add_drawing(&mut self, json: &str) -> Result<String, JsError> {
            let d = Drawing::from_json(json).map_err(js_err)?;
            self.chart.add_drawing(d).map_err(js_err)
        }

        /// Merges a JSON merge patch into drawing `id` (`{"style":{"color":"#F23645FF"}}`,
        /// `{"locked":true}`, or a full drawing). Returns `false` for an unknown id.
        #[wasm_bindgen(js_name = updateDrawing)]
        pub fn update_drawing(&mut self, id: &str, patch: &str) -> Result<bool, JsError> {
            let Some(current) = self.chart.drawing(id) else {
                return Ok(false);
            };
            let d = patch_drawing(current, patch).map_err(js_err)?;
            self.chart.update_drawing(id, d).map_err(js_err)
        }

        /// Removes drawing `id`.
        #[wasm_bindgen(js_name = removeDrawing)]
        pub fn remove_drawing(&mut self, id: &str) -> bool {
            self.chart.remove_drawing(id)
        }

        /// Id of the selected drawing.
        #[wasm_bindgen(js_name = selectedDrawing)]
        pub fn selected_drawing(&self) -> Option<String> {
            self.chart.selected_drawing().map(str::to_owned)
        }

        /// Selects a drawing (`null` deselects).
        #[wasm_bindgen(js_name = selectDrawing)]
        pub fn select_drawing(&mut self, id: Option<String>) {
            self.chart.select_drawing(id.as_deref());
        }

        /// Deletes the selected drawing unless it is locked (toolbar trash button).
        #[wasm_bindgen(js_name = deleteSelectedDrawing)]
        pub fn delete_selected_drawing(&mut self) -> bool {
            self.chart.delete_selected_drawing()
        }

        /// Id of the drawing at (x, y) (CSS px), e.g. for a context menu.
        #[wasm_bindgen(js_name = drawingAt)]
        pub fn drawing_at(&self, x: f64, y: f64) -> Option<String> {
            self.chart.drawing_at(x, y).map(str::to_owned)
        }

        /// What the user changed since the last call (take semantics): `{ created,
        /// updated, removed, tool, selection, hidden, progress }`, or `undefined` when nothing changed.
        #[wasm_bindgen(js_name = takeDrawingChanges)]
        pub fn take_drawing_changes(&mut self) -> JsValue {
            let c = self.chart.take_drawing_changes();
            if c.is_empty() {
                JsValue::UNDEFINED
            } else {
                to_js(&changes_json(&c))
            }
        }

        /// Every drawing kind with its clicks, options and default levels.
        #[wasm_bindgen(js_name = drawingKinds)]
        pub fn drawing_kinds(&self) -> JsValue {
            to_js(&kinds_json())
        }

        /// How far the drawing being created is, `undefined` before its first point.
        #[wasm_bindgen(js_name = drawingProgress)]
        pub fn drawing_progress(&self) -> JsValue {
            self.chart
                .drawing_progress()
                .map_or(JsValue::UNDEFINED, |p| to_js(&progress_json(&p)))
        }

        /// Ends a path or polyline that has enough points.
        #[wasm_bindgen(js_name = finishDrawing)]
        pub fn finish_drawing(&mut self) -> bool {
            self.chart.finish_drawing()
        }

        /// Whether `zoomBack` has somewhere to go.
        #[wasm_bindgen(js_name = canZoomBack)]
        pub fn can_zoom_back(&self) -> bool {
            self.chart.can_zoom_back()
        }

        /// Back to the view before the last box of the zoom tool.
        #[wasm_bindgen(js_name = zoomBack)]
        pub fn zoom_back(&mut self) -> bool {
            self.chart.zoom_back()
        }

        /// The measure tool's result, or `undefined`.
        pub fn measurement(&self) -> JsValue {
            self.chart
                .measurement()
                .map_or(JsValue::UNDEFINED, |m| to_js(&measurement_json(&m)))
        }

        /// Cancels a drawing in progress, a drag, the measurement, the tool or the
        /// selection (what `Esc` does). Returns `false` when there was nothing to cancel.
        #[wasm_bindgen(js_name = cancelDrawing)]
        pub fn cancel_drawing(&mut self) -> bool {
            self.chart.cancel_drawing_interaction()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line() -> Drawing {
        Drawing::new(
            "a",
            DrawingKind::TrendLine,
            vec![
                DrawingPoint {
                    time: 1_765_152_000_000,
                    price: 100.5,
                },
                DrawingPoint {
                    time: 1_765_173_600_000,
                    price: 101.25,
                },
            ],
        )
    }

    #[test]
    fn drawings_round_trip_and_skip_bad_entries() {
        let d = line();
        let json = format!(
            "[{}, {{\"id\":\"new\",\"version\":9,\"kind\":\"ray\"}}, {{\"kind\":\"spiral\",\"points\":[]}}]",
            d.to_json()
        );
        let parsed = parse_drawings(&json).unwrap();
        assert_eq!(parsed.drawings, vec![d.clone()]);
        assert_eq!(parsed.skipped.len(), 2);
        assert_eq!(parsed.skipped[0]["index"], 1);
        assert_eq!(parsed.skipped[0]["id"], "new");
        assert!(
            parsed.skipped[0]["error"]
                .as_str()
                .unwrap()
                .contains("version")
        );
        assert!(parsed.skipped[1].get("id").is_none());
        // the wrapped form
        let wrapped = format!("{{\"version\":1,\"drawings\":[{}]}}", d.to_json());
        assert_eq!(parse_drawings(&wrapped).unwrap().drawings.len(), 1);
        assert!(parse_drawings("{}").is_err());
        assert!(parse_drawings("nope").is_err());

        let mut chart = Chart::new(800.0, 600.0, 1.0);
        chart.set_drawings(parsed.drawings);
        let out = drawings_json(&chart);
        assert_eq!(out[0]["version"], 1);
        assert_eq!(out[0]["kind"], "trend_line");
        assert_eq!(out[0]["points"][0]["time"], 1_765_152_000_000_i64);
        assert_eq!(out[0]["points"][1]["price"], 101.25);
        assert_eq!(out[0]["locked"], false);
        assert_eq!(out[0]["visible"], true);
    }

    #[test]
    fn merge_patch_rules() {
        let mut v = json!({"a": 1, "b": {"c": 2, "d": 3}});
        merge_patch(&mut v, &json!({"b": {"c": null, "e": 4}, "f": [1]}));
        assert_eq!(v, json!({"a": 1, "b": {"d": 3, "e": 4}, "f": [1]}));
    }

    #[test]
    fn patches_style_and_keeps_id() {
        let d = line();
        let p = patch_drawing(
            &d,
            r##"{"id":"other","style":{"color":"#F23645FF","lineStyle":"dashed"},"locked":true}"##,
        )
        .unwrap();
        assert_eq!(p.id, "a");
        assert!(p.locked);
        assert_eq!(
            p.style.line_style,
            candela_chart::drawings::LineDash::Dashed
        );
        assert_eq!(p.points, d.points);
        // null resets the colour to the theme default
        let p2 = patch_drawing(&p, r#"{"style":{"color":null}}"#).unwrap();
        assert_eq!(p2.style.color, None);
        assert!(patch_drawing(&d, r#"{"points":[]}"#).is_err());
        assert!(patch_drawing(&d, "[]").is_err());
        assert!(patch_drawing(&d, r#"{"version":2}"#).is_err());
    }

    #[test]
    fn defaults_are_read_kind_by_kind() {
        let list = parse_defaults(
            r##"{
                "ray": { "style": { "color": "#F23645FF", "glow": 3 } },
                "highlighter": { "style": { "width": 24, "color": null } },
                "long_position": { "style": {}, "position": { "accountSize": 500, "risk": 2, "riskUnit": "amount" } },
                "spiral": { "style": { "width": 2 } },
                "rectangle": { "style": { "width": "wide" } },
                "circle": 7
            }"##,
        )
        .unwrap();
        let get = |k| list.iter().find(|d| d.kind == k);
        let ray = &get(DrawingKind::Ray).unwrap().style;
        // What is not set is the kind's: a ray extends to the right.
        assert!(ray.color.is_some() && ray.extend_right && ray.width == 1.0);
        let marker = &get(DrawingKind::Highlighter).unwrap().style;
        assert_eq!((marker.width, marker.color), (24.0, None));
        let position = get(DrawingKind::LongPosition).unwrap().position.unwrap();
        assert_eq!((position.account_size, position.risk), (500.0, 2.0));
        assert!(get(DrawingKind::Rectangle).is_none());
        // "circle" has nothing to read and stays as it is.
        assert_eq!(list.len(), 4);
        assert!(parse_defaults("[]").is_err());
        assert!(parse_defaults("nope").is_err());
        assert!(parse_defaults("{}").unwrap().is_empty());
    }

    #[test]
    fn changes_and_measurement_json() {
        let c = DrawingChanges {
            created: vec!["a".into()],
            updated: vec![],
            removed: vec!["b".into()],
            tool: true,
            selection: false,
            hidden: false,
            progress: true,
        };
        assert_eq!(
            changes_json(&c),
            json!({"created": ["a"], "updated": [], "removed": ["b"], "tool": true, "selection": false, "hidden": false, "progress": true})
        );
        let p = DrawingPoint {
            time: 0,
            price: 0.0,
        };
        let m = Measurement {
            from: p,
            to: DrawingPoint {
                time: 3_600_000,
                price: 2.0,
            },
            price_change: 2.0,
            percent: f64::NAN,
            bars: 1,
            duration_ms: 3_600_000,
            active: false,
        };
        let v = measurement_json(&m);
        assert_eq!(v["percent"], Value::Null);
        assert_eq!(v["durationMs"], 3_600_000);
        assert_eq!(v["to"]["price"], 2.0);
    }

    #[test]
    fn tool_names() {
        assert_eq!(parse_tool("measure"), Ok(ToolKind::Measure));
        assert_eq!(
            parse_tool("fib_retracement"),
            Ok(ToolKind::Draw(DrawingKind::FibRetracement))
        );
        assert_eq!(parse_tool("zoom"), Ok(ToolKind::Zoom));
        assert!(parse_tool("spiral").is_err());
    }

    #[test]
    fn kinds_and_progress_json() {
        let kinds = kinds_json();
        let get = |name: &str| {
            let list = kinds.as_array().unwrap();
            list.iter().find(|k| k["kind"] == name).unwrap().clone()
        };
        assert_eq!(kinds.as_array().unwrap().len(), DrawingKind::ALL.len());
        let path = get("path");
        assert_eq!(
            (&path["minClicks"], &path["maxClicks"]),
            (&json!(2), &json!(64))
        );
        assert_eq!(path["options"], json!(["color", "line"]));
        assert_eq!(get("long_position")["maxClicks"], 1);
        assert_eq!(get("ray")["style"]["extendRight"], true);
        assert_eq!(get("highlighter")["style"]["width"], 16.0);
        assert!(get("note")["style"].get("text").is_none());
        assert_eq!(get("arrow_down")["defaultColor"], "down");
        assert_eq!(get("rectangle")["fillOpacity"], 0.2);
        let fib = get("fib_retracement");
        let level = |v: f64| {
            let levels = fib["levels"].as_array().unwrap();
            levels.iter().find(|l| l["value"] == v).unwrap()["visible"].clone()
        };
        assert_eq!((level(0.618), level(1.618)), (json!(true), json!(false)));

        let p = DrawingProgress {
            tool: ToolKind::Draw(DrawingKind::Path),
            placed: 2,
            min: 2,
            max: 64,
            can_finish: true,
        };
        assert_eq!(
            progress_json(&p),
            json!({"tool": "path", "placed": 2, "min": 2, "max": 64, "canFinish": true})
        );
    }

    /// The server checks the points of each kind and the web app names each one; neither
    /// can use this crate's enum, so their lists are compared with it here.
    #[test]
    fn server_and_web_know_every_kind() {
        let server = include_str!("../../../server/src/drawings.rs");
        let types = include_str!("../../../apps/web/src/drawings/types.ts");
        let tools = include_str!("../../../apps/web/src/drawings/tools.ts");
        for k in DrawingKind::ALL {
            let (name, (min, max)) = (k.as_str(), k.point_range());
            let row = format!("(\"{name}\", {min}, {max}),");
            let row_max = row.replace(", 64)", ", MAX_POINTS)");
            assert!(
                server.contains(&row) || server.contains(&row_max),
                "server: {name}"
            );
            assert!(types.contains(&format!("| \"{name}\"")), "types.ts: {name}");
            assert!(
                tools.contains(&format!("tool: \"{name}\"")),
                "tools.ts: {name}"
            );
        }
        let list = tools.split("HAS_TEXT:").nth(1).unwrap();
        let list = list.split("]);").next().unwrap();
        for k in DrawingKind::ALL {
            assert_eq!(
                list.contains(&format!("\"{}\"", k.as_str())),
                k.has(candela_chart::DrawingOption::Text),
                "HAS_TEXT in tools.ts: {k:?}"
            );
        }
    }
}
