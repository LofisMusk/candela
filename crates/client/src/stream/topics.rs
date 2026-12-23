//! Topics of the live stream besides prices: paper accounts, alerts and the
//! documents that `sync` keeps.

use std::sync::Arc;

use candela_paper::EventRecord;
use tokio::sync::mpsc;

use super::MarketStream;
use super::actor::{Command, TopicListener};
use crate::alerts::{Alert, AlertTrigger};
use crate::error::ErrorCode;
use crate::events::{Overflow, Queue};
use crate::paper::PaperAccount;

/// Notices one listener may be behind.
const QUEUE: usize = 1024;

/// Something the server reports about, besides symbols.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum Topic {
    /// One paper account.
    Account(String),
    Alerts,
    Drawings,
    Scripts,
    /// Watchlists and layouts.
    Workspace,
}

/// What comes in on a topic.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Notice {
    /// The server accepted the subscription; again after every reconnect. What
    /// happened before is not repeated.
    Subscribed,
    /// Notices were lost.
    Lagged,
    Account(Box<PaperAccount>),
    AccountEvents(Vec<EventRecord>),
    AccountDeleted,
    AlertTriggered(AlertTrigger),
    AlertState(Box<Alert>),
    AlertDeleted(String),
    /// A document was written.
    Document {
        key: String,
        version: i64,
        deleted: bool,
    },
    Refused {
        code: ErrorCode,
        message: String,
    },
}

impl Overflow for Notice {
    fn droppable(&self) -> bool {
        !matches!(self, Self::AccountDeleted | Self::Refused { .. })
    }

    fn lagged() -> Option<Self> {
        Some(Self::Lagged)
    }
}

/// One listener of a topic. Dropping it unsubscribes and ends whoever waits.
pub(crate) struct TopicSubscription {
    id: u64,
    topic: Topic,
    queue: Arc<Queue<Notice>>,
    commands: mpsc::UnboundedSender<Command>,
}

impl TopicSubscription {
    pub(crate) fn queue(&self) -> Arc<Queue<Notice>> {
        Arc::clone(&self.queue)
    }
}

impl Drop for TopicSubscription {
    fn drop(&mut self) {
        self.queue.close();
        let _ = self.commands.send(Command::RemoveTopic {
            topic: self.topic.clone(),
            id: self.id,
        });
    }
}

/// What an [`AccountSubscription`] receives.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum AccountEvent {
    /// The account's whole state: at first, after every change, and at most once
    /// per second while prices move.
    State {
        /// Replaces the previous one.
        account: Box<PaperAccount>,
    },
    /// New entries of the event log, oldest first; the new state follows. Use
    /// them for messages and to continue the list of fills.
    Events {
        /// The entries, without kinds this version does not know.
        events: Vec<EventRecord>,
    },
    /// The connection starts, or events were lost: load what is shown of the
    /// history (fills) again. The state comes by itself.
    Reload,
    /// The account was deleted; nothing follows.
    Deleted,
    /// The server refused the subscription, e.g. `NotFound`.
    Error {
        /// The reason.
        code: ErrorCode,
        /// Explanation for people.
        message: String,
    },
}

/// One paper account, live. Dropping it unsubscribes.
pub struct AccountSubscription {
    account: String,
    topic: TopicSubscription,
}

impl AccountSubscription {
    /// Waits for the next event. `None`: the account was deleted, the user signed
    /// out or the client was shut down.
    pub async fn next(&self) -> Option<AccountEvent> {
        loop {
            return Some(match self.topic.queue.next().await? {
                Notice::Account(account) => AccountEvent::State { account },
                Notice::AccountEvents(events) => AccountEvent::Events { events },
                Notice::Subscribed | Notice::Lagged => AccountEvent::Reload,
                Notice::AccountDeleted => AccountEvent::Deleted,
                Notice::Refused { code, message } => AccountEvent::Error { code, message },
                _ => continue,
            });
        }
    }

    /// Id of the account.
    pub fn account(&self) -> String {
        self.account.clone()
    }
}

/// What an [`AlertSubscription`] receives, about all alerts of the user.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum AlertEvent {
    /// The connection starts, or notices were lost: load the alerts (again). What
    /// changes from now on comes as events.
    Reload,
    /// An alert fired. Its new state follows.
    Triggered {
        /// When and why; `delivery` is not known yet.
        trigger: AlertTrigger,
    },
    /// An alert was created or changed, by any device or by the server.
    Changed {
        /// Replaces the one with the same id.
        alert: Box<Alert>,
    },
    /// An alert was deleted.
    Deleted {
        /// Its id.
        alert: String,
    },
    /// The server refused the subscription.
    Error {
        /// The reason.
        code: ErrorCode,
        /// Explanation for people.
        message: String,
    },
}

/// The user's alerts, live. Dropping it unsubscribes.
pub struct AlertSubscription {
    topic: TopicSubscription,
}

impl AlertSubscription {
    /// Waits for the next event. `None`: the user signed out or the client was
    /// shut down.
    pub async fn next(&self) -> Option<AlertEvent> {
        loop {
            return Some(match self.topic.queue.next().await? {
                Notice::AlertTriggered(trigger) => AlertEvent::Triggered { trigger },
                Notice::AlertState(alert) => AlertEvent::Changed { alert },
                Notice::AlertDeleted(alert) => AlertEvent::Deleted { alert },
                Notice::Subscribed | Notice::Lagged => AlertEvent::Reload,
                Notice::Refused { code, message } => AlertEvent::Error { code, message },
                _ => continue,
            });
        }
    }
}

impl MarketStream {
    /// Follows a paper account: its state after every change and with every move
    /// of the prices, and its new events.
    pub fn account(&self, account: String) -> AccountSubscription {
        AccountSubscription {
            topic: self.topic(Topic::Account(account.clone()), self.session.ended()),
            account,
        }
    }

    /// Follows all alerts of the user.
    pub fn alerts(&self) -> AlertSubscription {
        AlertSubscription {
            topic: self.topic(Topic::Alerts, self.session.ended()),
        }
    }

    /// Follows a topic as long as the session `ended` lasts.
    pub(crate) fn topic(&self, topic: Topic, ended: u64) -> TopicSubscription {
        let id = super::next_id();
        let queue = Queue::new(QUEUE);
        let listener = TopicListener::new(id, Arc::clone(&queue), ended);
        let add = Command::AddTopic {
            topic: topic.clone(),
            listener,
        };
        if self.commands.send(add).is_err() {
            queue.close();
        }
        TopicSubscription {
            id,
            topic,
            queue,
            commands: self.commands.clone(),
        }
    }
}
