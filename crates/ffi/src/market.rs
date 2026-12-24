//! Search, symbol details, bars and live quotes.

use std::sync::Arc;

use candela_client::{BarsRequest, MarketEvent, MarketSubscription};

use crate::types::{parse_symbol, parse_timeframe};
use crate::{BarData, CandelaCore, FfiResult, InstrumentInfo, SymbolDetails};

/// A live update for one symbol.
#[derive(Debug, Clone, uniffi::Enum)]
pub enum QuoteUpdate {
    /// A trade at `price`.
    Trade {
        /// Price.
        price: f64,
        /// UTC ms.
        time: i64,
    },
    /// The current bar of the subscribed timeframe (daily for quotes).
    Bar {
        /// The bar.
        bar: BarData,
        /// It is final.
        closed: bool,
    },
    /// Updates were lost (reconnect, slow reader): reload what is shown.
    Lagged,
    /// The provider is reconnecting (`false`) or live again (`true`).
    Live {
        /// Data flows.
        live: bool,
    },
    /// The subscription failed for good (unknown symbol, missing keys).
    Error {
        /// Text to show.
        message: String,
    },
}

/// Live updates of one symbol; dropping it unsubscribes.
#[derive(uniffi::Object)]
pub struct QuoteStream {
    inner: MarketSubscription,
}

#[uniffi::export(async_runtime = "tokio")]
impl QuoteStream {
    /// The next update; `None` when the subscription is over (signed out).
    pub async fn next(&self) -> Option<QuoteUpdate> {
        loop {
            let update = match self.inner.next().await? {
                MarketEvent::Trade { tick } => QuoteUpdate::Trade {
                    price: tick.price,
                    time: tick.time,
                },
                MarketEvent::Bar { bar, closed } => QuoteUpdate::Bar {
                    bar: bar.into(),
                    closed,
                },
                MarketEvent::Lagged => QuoteUpdate::Lagged,
                MarketEvent::Status { status } => QuoteUpdate::Live {
                    live: matches!(status, candela_client::StreamStatus::Live),
                },
                MarketEvent::Error { message, .. } => QuoteUpdate::Error { message },
                _ => continue,
            };
            return Some(update);
        }
    }
}

#[uniffi::export(async_runtime = "tokio")]
impl CandelaCore {
    /// Up to 50 instruments for `query`, exchange symbols first.
    pub async fn search_symbols(&self, query: String) -> FfiResult<Vec<InstrumentInfo>> {
        Ok(self
            .client()
            .search_symbols(query, None)
            .await?
            .into_iter()
            .map(Into::into)
            .collect())
    }

    /// Details of one symbol.
    pub async fn resolve_symbol(&self, symbol: String) -> FfiResult<SymbolDetails> {
        Ok(self
            .client()
            .resolve_symbol(parse_symbol(&symbol)?)
            .await?
            .into())
    }

    /// The latest `limit` bars of `symbol` in `timeframe` (Pine notation: `1`,
    /// `60`, `1D`), oldest first; with `before`, the bars that open before it.
    pub async fn bars(
        &self,
        symbol: String,
        timeframe: String,
        limit: u32,
        before: Option<i64>,
    ) -> FfiResult<Vec<BarData>> {
        let bars = self
            .client()
            .bars(BarsRequest {
                symbol: parse_symbol(&symbol)?,
                timeframe: parse_timeframe(&timeframe)?,
                from: None,
                to: before.map(|t| t - 1),
                limit: Some(limit),
            })
            .await?;
        Ok(bars.bars.into_iter().map(Into::into).collect())
    }

    /// Live trades and the daily bar of `symbol` (for quotes in lists).
    pub fn watch_quote(&self, symbol: String) -> FfiResult<Arc<QuoteStream>> {
        let _guard = crate::runtime::runtime().enter();
        let symbol = parse_symbol(&symbol)?;
        let timeframe = parse_timeframe("1D")?;
        Ok(Arc::new(QuoteStream {
            inner: self.client().stream().subscribe(symbol, Some(timeframe)),
        }))
    }
}
