//! UniFFI bindings (Swift today; Kotlin and C# later) over the Candela core.
//!
//! The native apps see a small, FFI-shaped surface instead of the whole client:
//!
//! - [`CandelaCore`]: one server and one user (`candela-client`): session,
//!   market data, watchlist, paper trading, alerts and notification settings.
//! - [`ChartView`]: a chart drawn into a platform layer (a `CAMetalLayer` on
//!   Apple), with its data feed (history, paging, live bars) run here, so every
//!   app gets the same behaviour.
//!
//! Money and quantities cross as decimal strings, times as UTC milliseconds,
//! symbols as `PROVIDER:TICKER` / `EXCHANGE:TICKER` strings. Errors are
//! [`FfiError`] with the server's code and a message to show.
//!
//! This is the only crate with `#[uniffi::export]` items. Its `unsafe` is
//! UniFFI's scaffolding and the layer pointer in `chart.rs`.

mod alerts;
mod chart;
mod core;
mod draft;
mod error;
mod market;
mod paper;
mod runtime;
mod types;

pub use alerts::*;
pub use chart::*;
pub use core::*;
pub use draft::*;
pub use error::*;
pub use market::*;
pub use paper::*;
pub use types::*;

uniffi::setup_scaffolding!();
