//! OpenAPI schemas of `candela-model` / `candela-market` wire types.
//!
//! Those crates do not depend on utoipa, so these structs mirror their JSON
//! for the spec only; handlers serialise the model types themselves. Tests
//! below keep the mirrors in step with the real serialisation.

#![allow(dead_code)] // Fields exist for the schema only.

use serde::Serialize;
use utoipa::ToSchema;

/// One OHLCV bar. `time` is the bar's open time (UTC ms); see
/// docs/data-providers.md#bar-time-conventions.
#[derive(Serialize, ToSchema)]
#[schema(as = Bar)]
pub struct BarSchema {
    #[schema(example = 1_765_152_000_000_i64)]
    pub time: i64,
    pub open: f64,
    pub high: f64,
    pub low: f64,
    pub close: f64,
    pub volume: f64,
}

/// Static instrument metadata.
#[derive(Serialize, ToSchema)]
#[schema(as = Instrument)]
pub struct InstrumentSchema {
    /// `PROVIDER:TICKER`.
    #[schema(example = "BINANCE:BTCUSDT")]
    pub symbol: String,
    #[schema(example = "Bitcoin / TetherUS")]
    pub name: String,
    /// `stock`, `fund`, `index`, `futures`, `forex`, `crypto`, `perpetual` or `other`.
    #[schema(example = "crypto")]
    pub kind: String,
    #[schema(example = "BINANCE")]
    pub exchange: String,
    #[schema(example = "USDT")]
    pub currency: String,
    /// Base asset of pairs; omitted otherwise.
    #[schema(example = "BTC")]
    pub base_currency: Option<String>,
    #[schema(example = 0.01)]
    pub tick_size: f64,
    /// IANA timezone of the exchange.
    #[schema(example = "UTC")]
    pub timezone: String,
    /// Regular trading hours, e.g. `0930-1600:23456` or `24x7`.
    #[schema(example = "24x7")]
    pub session: String,
}

/// A symbol to suggest before the search has answered.
#[derive(Serialize, ToSchema)]
#[schema(as = PopularSymbol)]
pub struct PopularSymbolSchema {
    /// As the symbol search returns it.
    #[schema(example = "CME:NQ1!")]
    pub symbol: String,
    #[schema(example = "E-mini Nasdaq-100 Futures")]
    pub name: String,
    /// As in `Instrument`.
    #[schema(example = "futures")]
    pub kind: String,
    #[schema(example = "CME")]
    pub exchange: String,
    /// What people call it when they type it in full, in capitals: `NQ`,
    /// `NVDA`, `BTC`, `EURUSD`. A query equal to it means this symbol.
    #[schema(example = "NQ")]
    pub code: String,
    /// Further words that find it and are not in its name, in capitals.
    #[schema(example = json!(["US100", "NAS100"]))]
    pub keywords: Vec<String>,
}

/// How fresh real-time data is: `{"type":"live"}` or
/// `{"type":"delayed","minutes":15}`.
#[derive(Serialize, ToSchema)]
#[schema(as = Realtime)]
pub struct RealtimeSchema {
    /// `live` or `delayed`.
    #[serde(rename = "type")]
    pub kind: String,
    /// Typical delay in minutes (only for `delayed`).
    pub minutes: Option<u32>,
}

/// A trade print.
#[derive(Serialize, ToSchema)]
#[schema(as = Tick)]
pub struct TickSchema {
    pub time: i64,
    pub price: f64,
    /// 0 when the provider does not report it.
    pub size: f64,
}

/// Top of the order book.
#[derive(Serialize, ToSchema)]
#[schema(as = Quote)]
pub struct QuoteSchema {
    pub time: i64,
    pub bid: f64,
    pub bid_size: f64,
    pub ask: f64,
    pub ask_size: f64,
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use std::collections::BTreeSet;

    use candela_market::Realtime;
    use candela_model::{Bar, Instrument, InstrumentKind, Quote, Session, Tick, Timezone};
    use serde_json::Value;
    use utoipa::{
        PartialSchema,
        openapi::{RefOr, Schema},
    };

    use super::*;

    fn schema_props<T: PartialSchema>() -> BTreeSet<String> {
        match T::schema() {
            RefOr::T(Schema::Object(o)) => o.properties.keys().cloned().collect(),
            _ => panic!("not an object schema"),
        }
    }

    fn json_keys(v: impl serde::Serialize) -> BTreeSet<String> {
        match serde_json::to_value(v).unwrap() {
            Value::Object(m) => m.keys().cloned().collect(),
            _ => panic!("not an object"),
        }
    }

    #[test]
    fn mirrors_match_model_serialisation() {
        let bar = Bar {
            time: 0,
            open: 1.0,
            high: 1.0,
            low: 1.0,
            close: 1.0,
            volume: 1.0,
        };
        assert_eq!(schema_props::<BarSchema>(), json_keys(bar));

        let popular = &candela_market::popular::popular()[0];
        assert_eq!(schema_props::<PopularSymbolSchema>(), json_keys(popular));

        let instrument = Instrument {
            symbol: "BINANCE:BTCUSDT".parse().unwrap(),
            name: "BTC".into(),
            kind: InstrumentKind::Crypto,
            exchange: "BINANCE".into(),
            currency: "USDT".into(),
            base_currency: Some("BTC".into()),
            tick_size: 0.01,
            timezone: Timezone::UTC,
            session: Session::always(),
        };
        assert_eq!(schema_props::<InstrumentSchema>(), json_keys(instrument));

        let tick = Tick {
            time: 0,
            price: 1.0,
            size: 0.0,
        };
        assert_eq!(schema_props::<TickSchema>(), json_keys(tick));
        let quote = Quote {
            time: 0,
            bid: 1.0,
            bid_size: 1.0,
            ask: 1.0,
            ask_size: 1.0,
        };
        assert_eq!(schema_props::<QuoteSchema>(), json_keys(quote));
        assert_eq!(
            schema_props::<RealtimeSchema>(),
            json_keys(Realtime::Delayed { minutes: 15 })
        );
    }
}
