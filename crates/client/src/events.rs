//! Queues that carry events from the client to one listener in the app.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, PoisonError, Weak};

use tokio::sync::Notify;

/// How a queue makes room when its listener does not keep up.
pub(crate) trait Overflow: Sized {
    /// Whether the event only carries data that a reload brings back.
    fn droppable(&self) -> bool;
    /// The event that says data was dropped, if this kind has one.
    fn lagged() -> Option<Self>;
}

struct State<T> {
    events: VecDeque<T>,
    closed: bool,
}

/// A bounded queue for one listener. It is not a channel of `tokio`, because on
/// overflow it drops the data of the past and says so instead of blocking.
pub(crate) struct Queue<T> {
    state: Mutex<State<T>>,
    notify: Notify,
    capacity: usize,
}

impl<T: Overflow> Queue<T> {
    pub(crate) fn new(capacity: usize) -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(State {
                events: VecDeque::new(),
                closed: false,
            }),
            notify: Notify::new(),
            capacity,
        })
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State<T>> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn push(&self, event: T) {
        {
            let mut state = self.state();
            if state.closed {
                return;
            }
            if state.events.len() >= self.capacity {
                state.events.retain(|e| !e.droppable());
                // Only when nobody reads at all: the oldest news go first.
                while state.events.len() >= self.capacity {
                    state.events.pop_front();
                }
                state.events.extend(T::lagged());
            }
            state.events.push_back(event);
        }
        self.notify.notify_one();
    }

    /// No more events: the listener gets the queued ones, then `None`.
    pub(crate) fn close(&self) {
        self.state().closed = true;
        self.notify.notify_one();
    }

    /// The next event; `None` once the queue is closed and empty.
    pub(crate) async fn next(&self) -> Option<T> {
        loop {
            {
                let mut state = self.state();
                if let Some(event) = state.events.pop_front() {
                    return Some(event);
                }
                if state.closed {
                    drop(state);
                    // Another task may wait on the same queue.
                    self.notify.notify_one();
                    return None;
                }
            }
            // `notify_one` leaves a permit when nobody waits, so an event pushed
            // between the check and here is not missed.
            self.notify.notified().await;
        }
    }
}

/// The listeners of one kind of event; a dropped listener disappears.
pub(crate) struct Listeners<T> {
    queues: Mutex<Vec<Weak<Queue<T>>>>,
}

impl<T> Default for Listeners<T> {
    fn default() -> Self {
        Self {
            queues: Mutex::new(Vec::new()),
        }
    }
}

impl<T: Overflow + Clone> Listeners<T> {
    pub(crate) fn add(&self, capacity: usize) -> Arc<Queue<T>> {
        let queue = Queue::new(capacity);
        self.queues
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(Arc::downgrade(&queue));
        queue
    }

    pub(crate) fn emit(&self, event: &T) {
        self.each(|queue| queue.push(event.clone()));
    }

    pub(crate) fn close(&self) {
        self.each(Queue::close);
    }

    fn each(&self, f: impl Fn(&Queue<T>)) {
        self.queues
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|weak| match weak.upgrade() {
                Some(queue) => {
                    f(&queue);
                    true
                }
                None => false,
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, Clone, PartialEq)]
    enum Event {
        Data(u32),
        News(u32),
        Lagged,
    }

    impl Overflow for Event {
        fn droppable(&self) -> bool {
            matches!(self, Self::Data(_) | Self::Lagged)
        }
        fn lagged() -> Option<Self> {
            Some(Self::Lagged)
        }
    }

    #[tokio::test]
    async fn a_full_queue_drops_data_and_says_so() {
        let queue = Queue::new(3);
        for event in [
            Event::Data(1),
            Event::News(2),
            Event::Data(3),
            Event::Data(4),
        ] {
            queue.push(event);
        }
        queue.close();
        assert_eq!(queue.next().await, Some(Event::News(2)));
        assert_eq!(queue.next().await, Some(Event::Lagged));
        assert_eq!(queue.next().await, Some(Event::Data(4)));
        assert_eq!(queue.next().await, None);
        assert_eq!(queue.next().await, None);
    }

    #[tokio::test]
    async fn dropped_listeners_are_forgotten() {
        let listeners = Listeners::default();
        let a = listeners.add(8);
        drop(listeners.add(8));
        listeners.emit(&Event::News(1));
        assert_eq!(a.next().await, Some(Event::News(1)));
        assert_eq!(listeners.queues.lock().map(|q| q.len()).ok(), Some(1));
    }
}
