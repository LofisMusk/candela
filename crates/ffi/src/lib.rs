//! UniFFI bindings (Swift, Kotlin, C#) over the Candela core.
//!
//! This is the only crate allowed to contain `unsafe` code for FFI purposes,
//! and only once UniFFI is wired in. See `crates/AGENTS.md`.

#![forbid(unsafe_code)]
