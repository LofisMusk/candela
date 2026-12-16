//! Reference types: `array<T>`, `matrix<T>`, `map<K, V>` and instances of
//! user-defined types.
//!
//! - [`heap`]: the object store the runtime owns (`Value::Ref(id)`), slices,
//!   garbage collection and the `varip` hand-over after realtime updates.
//! - [`ops`]: the `array.*` / `matrix.*` / `map.*` signatures and typing.
//! - [`exec`]: their runtime semantics; [`linalg`]: matrix algebra.

pub(crate) mod exec;
pub(crate) mod heap;
pub(crate) mod linalg;
pub(crate) mod ops;

pub(crate) use heap::{Heap, Obj, Udt};
pub(crate) use ops::Op;
