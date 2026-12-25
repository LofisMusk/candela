//! The Tokio runtime behind every call from the app.

use std::future::Future;
use std::sync::OnceLock;

/// One multi-threaded runtime for the process. UniFFI's async calls are polled
/// by the app (`async_runtime = "tokio"` enters it); work that must outlive a
/// call (the chart feed) is spawned on it.
pub(crate) fn runtime() -> &'static tokio::runtime::Runtime {
    static RUNTIME: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RUNTIME.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("candela-core")
            .enable_all()
            .build()
            .unwrap_or_else(|e| {
                // Documented invariant: without threads and a reactor nothing works.
                panic!("cannot start the Tokio runtime: {e}")
            })
    })
}

/// Spawns `future` on the runtime.
pub(crate) fn spawn<F>(future: F) -> tokio::task::JoinHandle<F::Output>
where
    F: Future + Send + 'static,
    F::Output: Send + 'static,
{
    runtime().spawn(future)
}
