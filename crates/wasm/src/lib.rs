//! WebAssembly bindings for the Candela web app.
//!
//! Currently exposes the chart (`createChart` → `CandelaChart`, including drawing tools
//! in `drawings.rs`, trading overlays in `trading.rs` and price scale controls in
//! `scale.rs`) and the account of a bar replay (`practice.rs`). Everything is compiled only for `wasm32`; on other targets the crate is
//! empty so `cargo build --workspace` stays cheap. Build with `cargo build -p candela-wasm --target wasm32-unknown-unknown` and run
//! `wasm-bindgen --target web` on the output (the web app's build does this).
//!
//! Minimal browser glue (the web app owns the real wiring):
//!
//! ```js
//! import init, { createChart } from "./candela_wasm.js";
//! await init();
//! const chart = await createChart(canvas);          // WebGPU, or WebGL2 as fallback
//! chart.setBars(new Float64Array(flatBars));        // [time, o, h, l, c, v, ...]
//! canvas.style.touchAction = "none";
//! for (const [type, fn] of [["pointerdown", "pointerDown"], ["pointerup", "pointerUp"]])
//!   canvas.addEventListener(type, e => chart[fn](e.pointerId, e.pointerType, e.button,
//!     e.offsetX, e.offsetY, e.timeStamp, e.shiftKey, e.ctrlKey, e.altKey, e.metaKey));
//! canvas.addEventListener("pointermove", e =>
//!   chart.pointerMove(e.pointerId, e.pointerType, e.offsetX, e.offsetY, e.timeStamp,
//!     e.shiftKey, e.ctrlKey, e.altKey, e.metaKey));
//! canvas.addEventListener("pointercancel", e => chart.pointerCancel(e.pointerId));
//! canvas.addEventListener("pointerleave", () => chart.pointerLeave());
//! canvas.addEventListener("wheel", e => { e.preventDefault();
//!   const k = e.deltaMode === 1 ? 40 : 1;
//!   chart.wheel(e.offsetX, e.offsetY, e.deltaX * k, e.deltaY * k,
//!     e.shiftKey, e.ctrlKey, e.altKey, e.metaKey); }, { passive: false });
//! canvas.tabIndex = 0;
//! canvas.addEventListener("keydown", e => {
//!   if (chart.key(e.code, e.shiftKey, e.ctrlKey, e.altKey, e.metaKey)) e.preventDefault(); });
//! new ResizeObserver(() => chart.resize(canvas.clientWidth, canvas.clientHeight,
//!   devicePixelRatio)).observe(canvas);
//! const frame = t => { chart.tick(t); chart.render(); requestAnimationFrame(frame); };
//! requestAnimationFrame(frame);
//! ```
//! (Call `setPointerCapture` on `pointerdown` so drags keep working outside the canvas.)

#![forbid(unsafe_code)]

pub mod alerts;
pub mod api;
pub mod compare;
pub mod drawings;
pub mod look;
pub mod practice;
pub mod replay;
pub mod requests;
pub mod scale;
pub mod strategy;
pub mod trading;
pub mod view;

#[cfg(target_arch = "wasm32")]
mod web;

#[cfg(target_arch = "wasm32")]
pub use trading::trade_markers_from_fills;
#[cfg(target_arch = "wasm32")]
pub use web::{
    CandelaChart, builtin_indicator_source, compile_pine_js, create_chart, list_builtin_indicators,
};
