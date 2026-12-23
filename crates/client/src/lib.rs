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

mod auth;
mod client;
mod error;
mod events;
mod http;
mod market;
mod server;
mod session;
mod stream;
mod token;

#[cfg(test)]
mod tests;

pub use auth::{PASSKEY_REDIRECT_URI, PasskeyScreen, PasskeySignIn, User};
pub use client::{Client, ClientConfig, ServerInfo};
pub use error::{ApiError, Error, ErrorCode, FieldError, Result};
pub use market::{
    Bars, BarsRequest, KeyEnvironment, Logo, LogoRequest, Provider, ProviderCredentials,
    ProviderKey, ProviderKeyKind, ProviderPurpose, Realtime, SymbolInfo,
};
pub use server::ServerUrl;
pub use session::{SessionEvent, SessionEvents};
pub use stream::{
    ConnectionEvents, ConnectionState, MarketEvent, MarketStream, MarketSubscription, StreamStatus,
};
pub use token::{MemoryTokenStore, TokenStore, TokenStoreError};
