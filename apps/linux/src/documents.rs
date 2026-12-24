//! The user's watchlist, chart layout (`docs/api-workspace.md`) and drawings
//! (`docs/api-drawings.md`), which every device shares.
//!
//! The app shows one chart: the first one on the screen of the layout. Everything else in the
//! layout stays as it is, and of this chart only what the user changes is written.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use candela_chart::drawings::Drawing;
use candela_chart::{Appearance, ChartType, PriceScaleMode};
use candela_client::{
    Client, DocumentEvent, Drawings, Error, Layout, Result, SymbolDrawings, SyncStatus, Watchlist,
    Workspace,
};
use candela_model::{Symbol, Timeframe};
use serde_json::{Map, Value, json};

use crate::drawings::Board;
use crate::task::Task;
use crate::tools;

/// The chart that every layout has.
const FIRST: &str = "default";
/// Charts the web app shows; more of them are left alone.
const MAX_CHARTS: usize = 4;
/// The volume columns among the indicators.
const VOLUME: &str = "$volume";

/// The volume columns.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Volume {
    Shown,
    Hidden,
    Removed,
}

/// What the layout says about the chart that is shown.
#[derive(Debug, Clone, PartialEq)]
pub struct ChartContent {
    id: String,
    pub symbol: Symbol,
    pub timeframe: Timeframe,
    /// One of `tools::CHART_TYPES`.
    pub type_id: &'static str,
    /// The settings of the types that have some, by type.
    types: Value,
    pub appearance: Appearance,
    pub scale: PriceScaleMode,
    pub inverted: bool,
    pub volume: Volume,
}

impl Default for ChartContent {
    /// The chart of somebody who never changed it, as in the web app.
    #[allow(clippy::expect_used)]
    fn default() -> Self {
        Self {
            id: FIRST.into(),
            symbol: "BINANCE:BTCUSDT".parse().expect("a constant symbol"),
            timeframe: Timeframe::Days(1),
            type_id: tools::chart_type("candles").id,
            types: Value::Null,
            appearance: Appearance::default(),
            scale: PriceScaleMode::Normal,
            inverted: false,
            volume: Volume::Shown,
        }
    }
}

/// The ids of all charts the web app shows, `default` first.
fn charts(layout: &Value) -> Vec<&str> {
    let all = layout["charts"].as_array().map_or(&[][..], Vec::as_slice);
    let ids = || all.iter().filter_map(|c| c["id"].as_str());
    let mut found: Vec<&str> = ids().filter(|id| *id == FIRST).take(1).collect();
    for id in ids().filter(|id| !id.is_empty()) {
        if found.len() < MAX_CHARTS && !found.contains(&id) {
            found.push(id);
        }
    }
    found
}

/// The ids of the charts on the screen, in their places.
fn on_screen(layout: &Value) -> Vec<&str> {
    let all = charts(layout);
    let places = match layout["grid"]["kind"].as_str() {
        Some("columns" | "rows") => 2,
        Some("three") => 3,
        Some("four") => 4,
        _ => 1,
    };
    let places = if places <= all.len() { places } else { 1 };
    let wanted = layout["grid"]["charts"].as_array();
    let mut picked: Vec<&str> = Vec::new();
    let wanted = wanted.into_iter().flatten().filter_map(Value::as_str);
    for id in wanted.chain(all.iter().copied()) {
        if picked.len() < places && all.contains(&id) && !picked.contains(&id) {
            picked.push(id);
        }
    }
    all.into_iter().filter(|id| picked.contains(id)).collect()
}

fn appearance(stored: &Value) -> Appearance {
    let color = |text: &str| {
        text.strip_prefix('#')
            .is_some_and(|hex| hex.len() == 6 && hex.chars().all(|c| c.is_ascii_hexdigit()))
    };
    // One bad value must not cost the others.
    let good: Map<String, Value> = stored
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(key, value)| match key.as_str() {
            "grid" | "body" | "wick" | "border" => value.is_boolean(),
            _ => value.as_str().is_some_and(color),
        })
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    serde_json::from_value(good.into()).unwrap_or_default()
}

impl ChartContent {
    /// The chart that this app shows of `layout`. What is missing or invalid is the default.
    pub fn read(layout: &Value) -> Self {
        let default = Self::default();
        let Some(id) = on_screen(layout).first().copied() else {
            return default;
        };
        let all = layout["charts"].as_array().into_iter().flatten();
        let Some(chart) = all.into_iter().find(|c| c["id"] == id) else {
            return default;
        };
        let parsed = |key: &str| chart[key].as_str();
        let look = &chart["look"];
        let volume = chart["indicators"].as_array().into_iter().flatten();
        Self {
            id: id.to_owned(),
            symbol: parsed("symbol")
                .and_then(|s| s.parse().ok())
                .unwrap_or(default.symbol),
            timeframe: parsed("timeframe")
                .and_then(|t| t.parse().ok())
                .unwrap_or(default.timeframe),
            type_id: tools::chart_type(look["type"].as_str().unwrap_or_default()).id,
            types: look["types"].clone(),
            appearance: appearance(&look["appearance"]),
            scale: match chart["scale"]["mode"].as_str() {
                Some("log") => PriceScaleMode::Logarithmic,
                Some("percent") => PriceScaleMode::Percentage,
                _ => PriceScaleMode::Normal,
            },
            inverted: chart["scale"]["inverted"] == true,
            volume: match volume.into_iter().find(|i| i["uid"] == VOLUME) {
                None => Volume::Removed,
                Some(entry) if entry["visible"] == false => Volume::Hidden,
                Some(_) => Volume::Shown,
            },
        }
    }

    /// The chart type with its settings.
    pub fn chart_type(&self) -> ChartType {
        let settings = self.types[self.type_id].as_object();
        let mut json = settings.cloned().unwrap_or_default();
        json.insert("type".into(), self.type_id.into());
        let plain = || serde_json::from_value(json!({ "type": self.type_id }));
        serde_json::from_value(json.into())
            .or_else(|_| plain())
            .unwrap_or_default()
    }

    /// `layout` after the user made `self` out of `before`: only what differs is written.
    fn write(&self, before: &Self, layout: &Value) -> Value {
        let mut new = layout.clone();
        let screen = on_screen(layout);
        // Charts that share their symbol or timeframe get it from the app that changes it.
        let together = |what: &str| {
            let linked = layout["sync"][what] == true && screen.contains(&self.id.as_str());
            if linked {
                screen.clone()
            } else {
                vec![self.id.as_str()]
            }
        };
        if self.symbol != before.symbol {
            let symbol = Value::from(self.symbol.to_string());
            for id in together("symbol") {
                set(&mut new, id, &["symbol"], symbol.clone());
            }
        }
        if self.timeframe != before.timeframe {
            let timeframe = Value::from(self.timeframe.to_string());
            for id in together("interval") {
                set(&mut new, id, &["timeframe"], timeframe.clone());
            }
        }
        if self.type_id != before.type_id {
            set(&mut new, &self.id, &["look", "type"], self.type_id.into());
        }
        if self.scale != before.scale {
            let mode = match self.scale {
                PriceScaleMode::Normal => "normal",
                PriceScaleMode::Logarithmic => "log",
                PriceScaleMode::Percentage => "percent",
            };
            set(&mut new, &self.id, &["scale", "mode"], mode.into());
        }
        if self.inverted != before.inverted {
            let inverted = self.inverted.into();
            set(&mut new, &self.id, &["scale", "inverted"], inverted);
        }
        new
    }
}

/// Sets the field at `path` of the chart `id`.
fn set(layout: &mut Value, id: &str, path: &[&str], value: Value) {
    let all = layout["charts"].as_array_mut().into_iter().flatten();
    let Some(mut place) = all.into_iter().find(|c| c["id"] == id) else {
        return;
    };
    for key in path {
        if !place.is_object() {
            *place = json!({});
        }
        place = &mut place[*key];
    }
    *place = value;
}

/// The documents of the user who is signed in.
pub struct Documents {
    workspace: Workspace,
    pub watchlist: Watchlist,
    pub layout: Layout,
    /// The layout as it is shown, with the user's changes.
    shown: RefCell<Value>,
    drawings: Drawings,
    /// Those on the chart.
    on_chart: RefCell<Option<OnChart>>,
    /// Those of symbols that left the chart before the server had everything. The task tells
    /// when it does.
    left: RefCell<Vec<(Rc<SymbolDrawings>, Task)>>,
}

struct OnChart {
    document: Rc<SymbolDrawings>,
    board: Board,
    /// The user changed something that the server may not have.
    unsent: Cell<bool>,
}

impl OnChart {
    fn is_unsent(&self) -> bool {
        if self.document.status() == SyncStatus::Saved {
            self.unsent.set(false);
        }
        self.unsent.get()
    }
}

impl Documents {
    /// Returns once the watchlist and the layout are known; until then nobody can tell them
    /// from the defaults. `waiting` gets the reason when that takes longer.
    pub async fn open(client: &Client, waiting: impl Fn(&str)) -> Result<Self> {
        let drawings = client.drawings().await?;
        let workspace = client.workspace().await?;
        let (watchlist, layout) = (workspace.watchlist(), workspace.layout());
        known(|| watchlist.status(), || watchlist.next(), &waiting).await?;
        known(|| layout.status(), || layout.next(), &waiting).await?;
        Ok(Self {
            workspace,
            watchlist,
            layout,
            shown: RefCell::default(),
            drawings,
            on_chart: RefCell::default(),
            left: RefCell::default(),
        })
    }

    /// Reads the chart anew.
    pub fn chart(&self) -> ChartContent {
        let layout = self.layout.layout();
        let chart = ChartContent::read(&layout);
        self.shown.replace(layout);
        chart
    }

    /// The user made `after` out of `before`, which is what the app shows.
    pub fn save_chart(&self, before: &ChartContent, after: &ChartContent) {
        let mut shown = self.shown.borrow_mut();
        *shown = after.write(before, &shown);
        self.layout.edit(shown.clone());
    }

    /// Another symbol is on the chart. `follow` watches the drawings of the one before until
    /// the server has them, if it does not yet.
    pub fn open_drawings(
        &self,
        symbol: Symbol,
        follow: impl FnOnce(Rc<SymbolDrawings>) -> Task,
    ) -> Rc<SymbolDrawings> {
        let document = Rc::new(self.drawings.open(symbol.clone()));
        // Before the server was asked: a problem is one with changes of an earlier time.
        let unsent = !matches!(document.status(), SyncStatus::Saved | SyncStatus::Loading);
        let before = self.on_chart.replace(Some(OnChart {
            document: document.clone(),
            board: Board::default(),
            unsent: Cell::new(unsent),
        }));
        let mut left = self.left.borrow_mut();
        if let Some(before) = before.filter(OnChart::is_unsent) {
            let task = follow(before.document.clone());
            left.push((before.document, task));
        }
        left.retain(|(d, _)| d.symbol() != symbol && d.status() != SyncStatus::Saved);
        document
    }

    /// Reads the drawings of the symbol on the chart anew.
    pub fn read_drawings(&self) -> Vec<Drawing> {
        let mut on_chart = self.on_chart.borrow_mut();
        let Some(on_chart) = on_chart.as_mut() else {
            return Vec::new();
        };
        on_chart.board = Board::read(on_chart.document.drawings());
        on_chart.board.shown()
    }

    /// The user changed the drawings on the chart: `now` are all it has.
    pub fn save_drawings(&self, now: &[Drawing]) {
        if let Some(on_chart) = self.on_chart.borrow_mut().as_mut() {
            on_chart.unsent.set(true);
            on_chart.document.edit(on_chart.board.update(now), false);
        }
    }

    /// Removes all drawings of the symbol on the chart, also those this version cannot show.
    pub fn remove_drawings(&self) {
        if let Some(on_chart) = self.on_chart.borrow_mut().as_mut() {
            on_chart.board = Board::default();
            on_chart.unsent.set(true);
            on_chart.document.edit(Vec::new(), false);
        }
    }

    /// How many drawings of the symbol the chart cannot show.
    pub fn unknown_drawings(&self) -> usize {
        let on_chart = self.on_chart.borrow();
        on_chart.as_ref().map_or(0, |o| o.board.unknown())
    }

    /// Sends what is unsaved. `false`: something could not be sent and stays on this computer.
    /// After the session has ended this only tells whether there is such a thing.
    pub async fn flush(&self) -> bool {
        let (workspace, drawings) =
            futures_util::future::join(self.workspace.flush(), self.drawings.flush()).await;
        workspace && drawings
    }

    /// Why the documents are not in step with the server.
    pub fn problem(&self) -> Option<Problem> {
        problem("Layout", self.layout.status(), true)
            .or_else(|| problem("Watchlist", self.watchlist.status(), true))
            .or_else(|| {
                let on_chart = self.on_chart.borrow();
                let on_chart = on_chart.as_ref()?;
                let unsent = on_chart.is_unsent();
                problem("Drawings", on_chart.document.status(), unsent)
            })
            .or_else(|| {
                self.left.borrow().iter().find_map(|(document, _)| {
                    let name = format!("Drawings of {}", document.symbol().ticker());
                    problem(&name, document.status(), true)
                })
            })
    }
}

/// Something about a document the user should know.
#[derive(Debug, PartialEq)]
pub struct Problem {
    pub text: String,
    /// The reason, if the text does not say it.
    pub reason: String,
}

/// Waits until the server or this computer knows a document.
async fn known<F>(
    status: impl Fn() -> SyncStatus,
    next: impl Fn() -> F,
    waiting: impl Fn(&str),
) -> Result<()>
where
    F: Future<Output = Option<DocumentEvent>>,
{
    loop {
        match status() {
            SyncStatus::Loading => {}
            SyncStatus::Retrying { message } => waiting(&message),
            _ => return Ok(()),
        }
        next().await.ok_or(Error::NotSignedIn)?;
    }
}

/// `changes`: the user may have made some that are only here.
fn problem(name: &str, status: SyncStatus, changes: bool) -> Option<Problem> {
    let (text, reason) = match status {
        SyncStatus::Loading | SyncStatus::Saved | SyncStatus::Unsaved => return None,
        SyncStatus::Retrying { message } | SyncStatus::Refused { message } => {
            let text = if changes {
                ", changes stay on this computer"
            } else {
                ""
            };
            (text, message)
        }
        SyncStatus::Newer => (
            ", a newer Candela changed it, update this one",
            String::new(),
        ),
    };
    let text = format!("{name} not synced{text}");
    Some(Problem { text, reason })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    fn layout() -> Value {
        json!({
            "version": 1,
            "grid": { "kind": "columns", "charts": ["b", "default"], "future": 1 },
            "sync": { "symbol": true, "interval": false },
            "charts": [
                { "id": "hidden", "symbol": "BINANCE:XRPUSDT", "timeframe": "1" },
                { "id": "b", "symbol": "BINANCE:ETHUSDT", "timeframe": "5" },
                {
                    "id": "default", "symbol": "BINANCE:SOLUSDT", "timeframe": "240",
                    "look": {
                        "type": "renko",
                        "types": { "renko": { "size": { "kind": "fixed", "value": 5.0 }, "wicks": false } },
                        "appearance": { "grid": false, "bodyUp": "#112233", "bodyDown": "red" },
                    },
                    "scale": { "mode": "log", "inverted": true },
                    "compare": { "items": [{ "symbol": "BINANCE:ETHUSDT" }] },
                    "indicators": [{ "uid": "$volume", "visible": false }, { "uid": "x" }],
                },
            ],
        })
    }

    #[test]
    fn reads_the_first_chart_on_the_screen() {
        let chart = ChartContent::read(&layout());
        assert_eq!(chart.symbol.to_string(), "BINANCE:SOLUSDT");
        assert_eq!(chart.timeframe, Timeframe::Minutes(240));
        let json = serde_json::to_value(chart.chart_type()).unwrap();
        assert_eq!(
            (&json["type"], &json["wicks"]),
            (&json!("renko"), &json!(false))
        );
        assert!(!chart.appearance.grid && chart.appearance.body);
        assert!(chart.appearance.body_up.is_some() && chart.appearance.body_down.is_none());
        assert_eq!(chart.scale, PriceScaleMode::Logarithmic);
        assert!(chart.inverted);
        assert_eq!(chart.volume, Volume::Hidden);

        // One place: the chart the grid names, not the first of all.
        let mut single = layout();
        single["grid"] = json!({ "kind": "from the future", "charts": ["b"] });
        assert_eq!(ChartContent::read(&single).id, "b");
        // Charts are missing: one place, too.
        single["grid"] = json!({ "kind": "four", "charts": ["gone", "hidden"] });
        assert_eq!(ChartContent::read(&single).id, "hidden");
    }

    #[test]
    fn what_is_missing_or_invalid_is_the_default() {
        let bare = json!({ "version": 1, "charts": [{
            "id": "default", "symbol": 7, "timeframe": "soon", "look": { "type": "hologram" },
            "scale": [], "indicators": [{ "uid": "$volume" }],
        }] });
        assert_eq!(
            ChartContent::read(&bare),
            ChartContent {
                types: Value::Null,
                ..ChartContent::default()
            }
        );
        assert_eq!(ChartContent::read(&Value::Null), ChartContent::default());
        // The entry was removed.
        let removed = json!({ "charts": [{ "id": "default", "indicators": [] }] });
        assert_eq!(ChartContent::read(&removed).volume, Volume::Removed);
        // Settings the engine does not take: those of the type.
        let odd = json!({ "charts": [{ "id": "default", "look": {
            "type": "renko", "types": { "renko": { "size": "big" } },
        } }] });
        let json = serde_json::to_value(ChartContent::read(&odd).chart_type()).unwrap();
        assert_eq!(json["type"], "renko");
    }

    #[test]
    fn only_what_the_user_changed_is_written() {
        let before = ChartContent::read(&layout());
        assert_eq!(before.write(&before, &layout()), layout());

        let after = ChartContent {
            symbol: "ALPACA:AAPL".parse().unwrap(),
            timeframe: Timeframe::Days(1),
            type_id: "line",
            scale: PriceScaleMode::Normal,
            ..before.clone()
        };
        let mut expected = layout();
        // The symbol is shared by the charts on the screen, the timeframe is not.
        expected["charts"][1]["symbol"] = json!("ALPACA:AAPL");
        expected["charts"][2]["symbol"] = json!("ALPACA:AAPL");
        expected["charts"][2]["timeframe"] = json!("1D");
        expected["charts"][2]["look"]["type"] = json!("line");
        expected["charts"][2]["scale"]["mode"] = json!("normal");
        assert_eq!(after.write(&before, &layout()), expected);
    }

    #[test]
    fn fields_that_were_not_there_are_added() {
        let bare = json!({ "charts": [{ "id": "default", "look": null }] });
        let before = ChartContent::read(&bare);
        let after = ChartContent {
            type_id: "bars",
            inverted: true,
            ..before.clone()
        };
        let chart = &after.write(&before, &bare)["charts"][0];
        assert_eq!(chart["look"], json!({ "type": "bars" }));
        assert_eq!(chart["scale"], json!({ "inverted": true }));
    }
}
