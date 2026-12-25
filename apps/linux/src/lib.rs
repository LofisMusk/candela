//! The parts of Candela for Linux that need no GTK: which server the windows
//! show, and what the web app may ask of the shell. Built without the `gui`
//! feature, so `cargo test --no-default-features` runs anywhere.

#![forbid(unsafe_code)]

pub mod bridge;
pub mod server;
