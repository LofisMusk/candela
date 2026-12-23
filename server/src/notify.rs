//! Per-user fan-out of change notices to WebSocket connections.

use std::{
    collections::HashMap,
    sync::{Mutex, MutexGuard, PoisonError},
};

use tokio::sync::broadcast;
use uuid::Uuid;

/// Buffered notices per user before a slow connection lags.
const CAPACITY: usize = 64;

/// Sends notices of type `T` to the connections of one user.
pub struct Notifier<T> {
    channels: Mutex<HashMap<Uuid, broadcast::Sender<T>>>,
}

impl<T> Default for Notifier<T> {
    fn default() -> Self {
        Self {
            channels: Mutex::default(),
        }
    }
}

impl<T: Clone> Notifier<T> {
    fn channels(&self) -> MutexGuard<'_, HashMap<Uuid, broadcast::Sender<T>>> {
        // Every critical section leaves the map consistent.
        self.channels.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A receiver of every notice for `user`.
    pub fn subscribe(&self, user: Uuid) -> broadcast::Receiver<T> {
        self.channels()
            .entry(user)
            .or_insert_with(|| broadcast::channel(CAPACITY).0)
            .subscribe()
    }

    /// Sends `change` to `user`'s receivers; forgets the channel once nobody listens.
    pub fn notify(&self, user: Uuid, change: T) {
        let mut channels = self.channels();
        if let Some(tx) = channels.get(&user)
            && tx.send(change).is_err()
        {
            channels.remove(&user);
        }
    }
}
