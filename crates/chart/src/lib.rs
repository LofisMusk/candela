//! Chart model, input handling and wgpu renderer.
//!
//! The crate is split into a GPU-independent model and a thin renderer:
//!
//! - [`Chart`] owns the bars, the [`TimeScale`], the [`PriceScale`]s of its panes, the
//!   [`Layout`], the crosshair, the gesture state and the Pine [`Indicator`]s (overlay
//!   indicators on the main pane, the others in panes stacked below it). Platforms forward raw input
//!   ([`Chart::pointer_down`], [`Chart::wheel`], [`Chart::key`], ...) and the chart turns it
//!   into pan, zoom and crosshair changes.
//! - [`Chart::scene`] produces a [`Scene`]: pixel-snapped rectangles and text runs in
//!   physical pixels. Everything up to here is unit-tested without a GPU.
//! - [`Renderer`] draws a scene with wgpu; [`ChartSurface`] owns a window/canvas surface
//!   and renders a chart on demand (only when it is dirty).
//!
//! See `crates/chart/AGENTS.md` for the design and current status.

#![forbid(unsafe_code)]

pub mod appearance;
mod chart;
pub mod chart_type;
pub mod compare;
mod displayed;
pub mod drawings;
mod font;
pub mod indicator;
pub mod input;
pub mod keymap;
pub mod layout;
pub mod legend;
mod pine_objects;
mod plots;
pub mod price_scale;
pub mod render;
pub mod replay;
pub mod requests;
pub mod scene;
mod series;
pub mod theme;
pub mod ticks;
pub mod time_scale;
pub mod trading;
mod view_link;

pub use appearance::Appearance;
pub use candela_model::Bar;
pub use candela_pine::{DataRequest, Lit, SymInfo};
pub use chart::{
    Chart, Crosshair, HISTORY_MARGIN_BARS, LastPrice, PRICE_TICK_SPACING, PriceScaleState,
    TIME_TICK_SPACING, ValueFormat, ViewEnd, format_compact,
};
pub use chart_type::{BoxSize, ChartType};
pub use compare::{CompareId, CompareLegend, CompareScale, CompareStyle, Compared};
pub use drawings::{
    Drawing, DrawingChanges, DrawingFormatError, DrawingKind, DrawingOption, DrawingPoint,
    DrawingProgress, DrawingStyle, FibLevel, MagnetMode, Measurement, PositionSettings,
    PositionStats, RiskUnit, ToolKind,
};
pub use indicator::{Indicator, IndicatorError, IndicatorId, OutputSpec, PlotStyle};
pub use input::{Cursor, PointerButton, PointerEvent, PointerKind};
pub use keymap::{Action, Key, Modifiers};
pub use layout::{HitArea, Layout, PaneLayout, Rect};
pub use legend::{AxisValueLabel, LegendEntry, LegendValue, VolumeLegend};
pub use price_scale::{PriceScale, PriceScaleMode};
pub use render::{ChartSurface, RenderError, Renderer};
pub use replay::{Replay, ReplayState};
pub use scene::{Layer, RectPrim, Scene, TextAlign, TextPrim, Vertex};
pub use theme::{CandleColors, Color, Theme, ThemeKind};
pub use time_scale::TimeScale;
pub use trading::{
    BracketKind, MarkerKind, TradeMarker, TradeSide, TradingLine, TradingLineEvent, TradingLineKind,
};
pub use view_link::ViewSpan;
