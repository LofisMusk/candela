//! Chart model, input handling and wgpu renderer.
//!
//! The crate is split into a GPU-independent model and a thin renderer:
//!
//! - [`Chart`] owns the bars, the [`TimeScale`], the [`PriceScale`], the [`Layout`], the
//!   crosshair and the gesture state. Platforms forward raw input
//!   ([`Chart::pointer_down`], [`Chart::wheel`], [`Chart::key`], ...) and the chart turns it
//!   into pan, zoom and crosshair changes.
//! - [`Chart::scene`] produces a [`Scene`]: pixel-snapped rectangles and text runs in
//!   physical pixels. Everything up to here is unit-tested without a GPU.
//! - [`Renderer`] draws a scene with wgpu; [`ChartSurface`] owns a window/canvas surface
//!   and renders a chart on demand (only when it is dirty).
//!
//! See `crates/chart/AGENTS.md` for the design and current status.

#![forbid(unsafe_code)]

mod chart;
mod font;
pub mod input;
pub mod keymap;
pub mod layout;
pub mod price_scale;
pub mod render;
pub mod scene;
pub mod theme;
pub mod ticks;
pub mod time_scale;

pub use candela_model::Bar;
pub use chart::{Chart, Crosshair, LastPrice, PRICE_TICK_SPACING, TIME_TICK_SPACING};
pub use input::{PointerButton, PointerEvent, PointerKind};
pub use keymap::{Action, Key, Modifiers};
pub use layout::{HitArea, Layout, Rect};
pub use price_scale::{PriceScale, PriceScaleMode};
pub use render::{ChartSurface, RenderError, Renderer};
pub use scene::{Layer, RectPrim, Scene, TextAlign, TextPrim};
pub use theme::{Color, Theme, ThemeKind};
pub use time_scale::TimeScale;
