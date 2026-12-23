//! Candela API client (REST + WebSocket) shared by native apps.
//!
//! [`Client`] talks to one server for one user. Every app gives it a
//! [`TokenStore`] of its platform:
//!
//! ```no_run
//! # async fn example() -> candela_client::Result<()> {
//! use std::sync::Arc;
//! use candela_client::{Client, ClientConfig, MarketEvent, MemoryTokenStore, ServerUrl};
//!
//! let client = Client::new(ClientConfig {
//!     server: ServerUrl::parse("candela.example.org".into())?,
//!     user_agent: "Candela/0.1.0 (Linux)".into(),
//!     token_store: Arc::new(MemoryTokenStore::new()), // the app's keyring
//!     data_dir: None, // the app's folder for offline copies
//! })?;
//! if client.resume().await?.is_none() {
//!     client.sign_in("username".into(), "password".into()).await?;
//! }
//! let symbol: candela_model::Symbol = "BINANCE:BTCUSDT".parse().map_err(|_| {
//!     candela_client::Error::InvalidArgument { message: "Unknown symbol".into() }
//! })?;
//! let live = client.stream().subscribe(symbol, None);
//! while let Some(event) = live.next().await {
//!     if let MarketEvent::Trade { tick } = event {
//!         println!("{}", tick.price);
//!     }
//! }
//! # Ok(())
//! # }
//! ```
//!
//! See `crates/AGENTS.md` for the design and current status.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod alerts;
mod auth;
mod calendar;
mod client;
mod error;
mod events;
mod http;
mod imports;
mod journal;
mod libraries;
mod market;
mod notifications;
mod paper;
mod random;
mod server;
mod session;
mod stream;
mod sync;
mod templates;
mod token;

#[cfg(test)]
mod tests;

pub use alerts::{
    Alert, AlertChange, AlertCondition, AlertExpiry, AlertFrequency, AlertState, AlertTrigger,
    AlertTriggersPage, NewAlert, PineTrigger,
};
pub use auth::{PASSKEY_REDIRECT_URI, PasskeyScreen, PasskeySignIn, User};
pub use calendar::{
    Calendar, CalendarEvent, CalendarEventKind, CalendarRequest, CalendarSource,
    CalendarSourceState, Earning, EarningsCalendar, EarningsSession, EarningsState, Importance,
};
/// The paper engine: its types of orders, fills and events are those of the API.
pub use candela_paper;
pub use client::{Client, ClientConfig, ServerInfo};
pub use error::{ApiError, Error, ErrorCode, FieldError, Result};
pub use imports::{
    ImportedEntry, PaperImportAccount, PaperImportPosition, PaperImportReport, PaperImportRequest,
    PaperImportResult, PaperImportSymbol, PaperImportTarget, SkippedLine, WatchlistImport,
};
pub use journal::{
    AttachmentUsage, JournalAttachment, JournalEntry, JournalEntryInput, JournalFilter,
    JournalPage, TradeSide,
};
pub use libraries::{
    CommunityFilter, CommunityPage, CommunityScript, CommunityScriptSummary, Library,
    LibraryDetail, LibraryExport, LibraryVersion, LibraryVersionSummary, ResolvedLibraries,
    ResolvedLibrary, ScriptKind, UnresolvedLibrary,
};
pub use market::{
    Bars, BarsRequest, KeyEnvironment, Logo, LogoRequest, Provider, ProviderCredentials,
    ProviderKey, ProviderKeyKind, ProviderPurpose, Realtime, SymbolInfo,
};
pub use notifications::{
    Channel, ChannelReport, DeliveryReport, DeliveryStatus, EmailSettings, NotificationChange,
    NotificationSettings, NtfySettings, PushRegistration, PushSettings, PushSubscription,
    SkipReason,
};
pub use paper::{PaperAccount, PaperEventsPage, PaperFill, PaperFillsPage};
pub use server::ServerUrl;
pub use session::{SessionEvent, SessionEvents};
pub use stream::{
    AccountEvent, AccountSubscription, AlertEvent, AlertSubscription, ConnectionEvents,
    ConnectionState, MarketEvent, MarketStream, MarketSubscription, StreamStatus,
};
pub use sync::{
    DocumentEvent, Drawings, Layout, Script, ScriptEvent, ScriptEvents, Scripts, SymbolDrawings,
    SyncStatus, Watchlist, WatchlistEntry, Workspace,
};
pub use templates::{DrawingTemplate, IndicatorTemplate, IndicatorTemplateSummary};
pub use token::{MemoryTokenStore, TokenStore, TokenStoreError};
