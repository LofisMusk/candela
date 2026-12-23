//! Work on the main loop that stops when nobody wants its result any more.

use std::future::Future;
use std::time::Duration;

use gtk::glib;

/// A running future. Dropping this drops the future too, which cancels its requests.
pub struct Task(glib::JoinHandle<()>);

impl Task {
    pub fn spawn(future: impl Future<Output = ()> + 'static) -> Self {
        Self(glib::spawn_future_local(future))
    }
}

impl Drop for Task {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// How long to wait before the `failures`th repetition: 2 s, 4 s, … 30 s, or what the server
/// asked for.
pub fn backoff(failures: u32, server: Option<u64>) -> Duration {
    let own = 2u64.saturating_pow(failures.clamp(1, 5)).min(30);
    Duration::from_secs(server.unwrap_or(own).clamp(1, 300))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waits_get_longer() {
        let seconds = |n| backoff(n, None).as_secs();
        assert_eq!([0, 1, 2, 4, 5, 99].map(seconds), [2, 2, 4, 16, 30, 30]);
        assert_eq!(backoff(1, Some(45)).as_secs(), 45);
        assert_eq!(backoff(1, Some(0)).as_secs(), 1);
    }
}
