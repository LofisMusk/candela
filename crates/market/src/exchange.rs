//! Exchange symbols: one symbol per market, merged from several providers.
//!
//! - Futures: `CME:NQ1!` (front month), `CME:NQ2!` (second month),
//!   `COMEX:GC1!`, `CBOT:ZN1!`, `NYMEX:CL1!`. The prefix is the product's
//!   exchange in the Databento catalog.
//! - US stocks and ETFs: `NASDAQ:AAPL`, `NYSE:BRK.B`, `ARCA:SPY`. Any of
//!   [`STOCK_EXCHANGES`] names the same stock; search picks the listing one.
//!
//! The server serves them from the provider with the freshest data (Yahoo, or
//! the user's own Alpaca keys for stocks) and, where that provider's history
//! ends, from Databento. This module only names and maps them.

use std::fmt;

use candela_model::{Instrument, InstrumentKind, Symbol};

use crate::databento::catalog::{self, Contract, Product, Roll, Ticker};
use crate::{Error, Result};

/// Prefixes of futures symbols (CME Group exchanges).
pub const FUTURES_EXCHANGES: &[&str] = &["CME", "CBOT", "NYMEX", "COMEX"];
/// Prefixes of US stock and ETF symbols.
pub const STOCK_EXCHANGES: &[&str] = &["NASDAQ", "NYSE", "AMEX", "ARCA", "BATS"];
/// Deepest continuous contract (`NQ9!`).
const MAX_RANK: u8 = 9;

/// A parsed exchange symbol.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExchangeSymbol {
    /// A continuous futures contract: `rank` 1 = front month.
    Future {
        /// Catalog entry.
        product: &'static Product,
        /// 1-based (`NQ1!`).
        rank: u8,
    },
    /// A US stock or ETF.
    Stock {
        /// One of [`STOCK_EXCHANGES`].
        exchange: &'static str,
        /// Nasdaq-style ticker (`BRK.B`).
        ticker: String,
    },
}

/// Whether `prefix` names an exchange rather than a data provider.
pub fn is_exchange(prefix: &str) -> bool {
    FUTURES_EXCHANGES.contains(&prefix) || STOCK_EXCHANGES.contains(&prefix)
}

impl ExchangeSymbol {
    /// Parses `EXCHANGE:TICKER`. A known exchange with a ticker it does not
    /// list (`CME:GC1!`, `CME:XX1!`, `NYSE:aapl`) is [`Error::NotFound`]; a
    /// prefix that is not an exchange is [`Error::Unsupported`].
    pub fn parse(symbol: &Symbol) -> Result<Self> {
        let exchange = symbol.provider();
        let ticker = symbol.ticker();
        let unknown = || Error::NotFound(symbol.to_string());
        if FUTURES_EXCHANGES.contains(&exchange) {
            let (product, rank) = parse_continuous(ticker).ok_or_else(unknown)?;
            if product.exchange != exchange {
                return Err(unknown());
            }
            return Ok(Self::Future { product, rank });
        }
        if let Some(&exchange) = STOCK_EXCHANGES.iter().find(|e| **e == exchange) {
            if !catalog::is_equity_ticker(ticker) {
                return Err(unknown());
            }
            return Ok(Self::Stock {
                exchange,
                ticker: ticker.to_owned(),
            });
        }
        Err(Error::Unsupported(format!(
            "`{exchange}` is not an exchange prefix"
        )))
    }

    /// `CME:NQ1!`.
    #[allow(clippy::expect_used)]
    pub fn symbol(&self) -> Symbol {
        let (prefix, ticker) = match self {
            Self::Future { product, rank } => {
                (product.exchange, format!("{}{rank}!", product.root))
            }
            Self::Stock { exchange, ticker } => (*exchange, ticker.clone()),
        };
        // Invariant: both parts are non-empty and contain no `:`.
        Symbol::new(prefix, &ticker).expect("exchange symbols are valid")
    }

    /// The Databento ticker with the same bars: the calendar-roll continuous
    /// contract (`NQ.c.0` for `NQ1!`), or the stock.
    pub fn databento(&self) -> Ticker {
        match self {
            Self::Future { product, rank } => Ticker::Future {
                product,
                contract: Contract::Continuous {
                    roll: Roll::Calendar,
                    rank: rank - 1,
                },
            },
            Self::Stock { ticker, .. } => Ticker::Equity(ticker.clone()),
        }
    }

    /// The Yahoo ticker for recent bars and live updates: `NQ=F` for front
    /// months (Yahoo has no second-month series), `BRK-B` for stocks.
    pub fn yahoo_ticker(&self) -> Option<String> {
        match self {
            Self::Future { product, rank: 1 } => Some(format!("{}=F", product.root)),
            Self::Future { .. } => None,
            Self::Stock { ticker, .. } => Some(ticker.replace('.', "-")),
        }
    }

    /// The Alpaca ticker of a stock (Alpaca writes share classes like Nasdaq).
    pub fn alpaca_ticker(&self) -> Option<&str> {
        match self {
            Self::Stock { ticker, .. } => Some(ticker),
            Self::Future { .. } => None,
        }
    }

    /// Catalog metadata of a futures symbol, under this symbol's name. Stocks
    /// take their metadata from the provider that serves them ([`Self::adopt`]).
    pub fn future_instrument(&self) -> Option<Instrument> {
        let Self::Future { product, rank } = self else {
            return None;
        };
        let mut instrument = self.databento().instrument();
        instrument.symbol = self.symbol();
        instrument.name = match rank {
            1 => format!("{} Futures", product.name),
            n => format!("{} Futures ({} contract)", product.name, ordinal(*n)),
        };
        Some(instrument)
    }

    /// A provider's instrument for this market, renamed to this symbol.
    pub fn adopt(&self, mut instrument: Instrument) -> Instrument {
        instrument.symbol = self.symbol();
        if let Self::Stock { exchange, .. } = self {
            (*exchange).clone_into(&mut instrument.exchange);
        }
        instrument
    }

    /// The exchange symbol of a provider's search hit, if it has one: Yahoo
    /// front-month futures (`NQ=F`), Databento continuous contracts
    /// (`NQ.c.0` → `NQ1!`, any roll), and US stocks and ETFs from Yahoo or
    /// Alpaca whose exchange is known.
    pub fn of_instrument(instrument: &Instrument) -> Option<Self> {
        let ticker = instrument.symbol.ticker();
        match instrument.symbol.provider() {
            catalog::DATABENTO => match Ticker::parse(ticker).ok()? {
                Ticker::Future {
                    product,
                    contract: Contract::Continuous { rank, .. },
                } if rank < MAX_RANK => Some(Self::Future {
                    product,
                    rank: rank + 1,
                }),
                _ => None,
            },
            "YAHOO" if instrument.kind == InstrumentKind::Futures => {
                let product = catalog::product(ticker.strip_suffix("=F")?)?;
                Some(Self::Future { product, rank: 1 })
            }
            "YAHOO" | "ALPACA"
                if matches!(
                    instrument.kind,
                    InstrumentKind::Stock | InstrumentKind::Fund
                ) =>
            {
                let exchange = canonical_exchange(&instrument.exchange)?;
                let ticker = if instrument.symbol.provider() == "YAHOO" {
                    ticker.replace('-', ".")
                } else {
                    ticker.to_owned()
                };
                (catalog::is_equity_ticker(&ticker) && !is_mutual_fund(&ticker))
                    .then_some(Self::Stock { exchange, ticker })
            }
            _ => None,
        }
    }

    /// Futures symbols matching a query: `NQ1!`/`NQ2!` exactly, else the
    /// front month of every product whose root or name matches (exact root
    /// first, then root prefix, then name).
    pub fn search_futures(query: &str) -> Vec<Self> {
        let q = query.trim();
        let upper = q.to_ascii_uppercase();
        if upper.is_empty() {
            return Vec::new();
        }
        if let Some((product, rank)) = parse_continuous(&upper) {
            return vec![Self::Future { product, rank }];
        }
        let lower = q.to_ascii_lowercase();
        let mut hits: Vec<(u8, &'static Product)> = catalog::PRODUCTS
            .iter()
            .filter_map(|p| {
                let order = if p.root == upper {
                    0
                } else if p.root.starts_with(&upper) {
                    1
                } else if p.name.to_ascii_lowercase().contains(&lower) {
                    2
                } else {
                    return None;
                };
                Some((order, p))
            })
            .collect();
        hits.sort_by_key(|(order, p)| (*order, p.root));
        hits.into_iter()
            .map(|(_, product)| Self::Future { product, rank: 1 })
            .collect()
    }
}

impl fmt::Display for ExchangeSymbol {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.symbol().fmt(f)
    }
}

/// US mutual funds (`VFIAX`, `NQVRX`: five letters ending in X) are priced
/// once a day and not exchange-traded, so they get no exchange symbol.
fn is_mutual_fund(ticker: &str) -> bool {
    ticker.len() == 5 && ticker.ends_with('X') && ticker.bytes().all(|b| b.is_ascii_uppercase())
}

/// `NQ1!` → (NQ, 1).
fn parse_continuous(ticker: &str) -> Option<(&'static Product, u8)> {
    let body = ticker.strip_suffix('!')?;
    let digits = body.len() - body.trim_end_matches(|c: char| c.is_ascii_digit()).len();
    if digits != 1 {
        return None;
    }
    let (root, rank) = body.split_at(body.len() - 1);
    let rank: u8 = rank.parse().ok()?;
    if !(1..=MAX_RANK).contains(&rank) {
        return None;
    }
    Some((catalog::product(root)?, rank))
}

/// Our exchange prefix for the exchange names Yahoo (`NMS`, `NYQ`, `PCX`, or
/// display names such as `NasdaqGS`, `NYSEArca`) and Alpaca (`NASDAQ`,
/// `ARCA`) report. `None` for venues we do not merge (OTC, foreign).
pub fn canonical_exchange(raw: &str) -> Option<&'static str> {
    let key: String = raw
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect::<String>()
        .to_ascii_uppercase();
    let k = key.as_str();
    Some(match k {
        "NYSEARCA" | "ARCA" | "PCX" | "NYSEARCAEXCHANGE" => "ARCA",
        "NYSEAMERICAN" | "NYSEMKT" | "AMEX" | "ASE" => "AMEX",
        "NYSE" | "NYQ" => "NYSE",
        "BATS" | "BTS" | "CBOE" | "CBOEBZX" | "BZX" | "CBOEUS" => "BATS",
        "NMS" | "NGM" | "NCM" | "NAS" | "NIM" => "NASDAQ",
        _ if k.starts_with("NASDAQ") => "NASDAQ",
        _ => return None,
    })
}

fn ordinal(n: u8) -> String {
    let suffix = match n {
        1 => "st",
        2 => "nd",
        3 => "rd",
        _ => "th",
    };
    format!("{n}{suffix}")
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn sym(s: &str) -> Symbol {
        s.parse().unwrap()
    }

    #[test]
    fn parses_futures_and_stocks() {
        let nq = ExchangeSymbol::parse(&sym("CME:NQ1!")).unwrap();
        assert_eq!(nq.symbol().to_string(), "CME:NQ1!");
        assert_eq!(nq.databento().to_string(), "NQ.c.0");
        assert_eq!(nq.yahoo_ticker().as_deref(), Some("NQ=F"));
        assert_eq!(nq.alpaca_ticker(), None);

        let gc2 = ExchangeSymbol::parse(&sym("COMEX:GC2!")).unwrap();
        assert_eq!(gc2.databento().to_string(), "GC.c.1");
        assert_eq!(gc2.yahoo_ticker(), None);

        let brk = ExchangeSymbol::parse(&sym("NYSE:BRK.B")).unwrap();
        assert_eq!(brk.yahoo_ticker().as_deref(), Some("BRK-B"));
        assert_eq!(brk.alpaca_ticker(), Some("BRK.B"));
        assert_eq!(brk.databento().to_string(), "BRK.B");
        // Any US exchange names the same stock.
        assert!(ExchangeSymbol::parse(&sym("NASDAQ:BRK.B")).is_ok());
    }

    #[test]
    fn refuses_unknown_tickers_and_wrong_exchanges() {
        let not_found = |s: &str| matches!(ExchangeSymbol::parse(&sym(s)), Err(Error::NotFound(_)));
        assert!(not_found("CME:GC1!")); // gold is COMEX
        assert!(not_found("CME:XX1!"));
        assert!(not_found("CME:NQ0!"));
        assert!(not_found("CME:NQ10!"));
        assert!(not_found("CME:NQ"));
        assert!(not_found("NYSE:TOOLONG"));
        assert!(matches!(
            ExchangeSymbol::parse(&sym("YAHOO:NQ=F")),
            Err(Error::Unsupported(_))
        ));
        assert!(is_exchange("CME") && is_exchange("NASDAQ") && !is_exchange("YAHOO"));
    }

    #[test]
    fn futures_metadata_under_the_exchange_name() {
        let i = ExchangeSymbol::parse(&sym("CME:NQ1!"))
            .unwrap()
            .future_instrument()
            .unwrap();
        assert_eq!(i.symbol.to_string(), "CME:NQ1!");
        assert_eq!(i.name, "E-mini Nasdaq-100 Futures");
        assert_eq!(i.exchange, "CME");
        assert!((i.tick_size - 0.25).abs() < f64::EPSILON);
        assert_eq!(i.session.to_string(), "1700-1600:23456");
        let two = ExchangeSymbol::parse(&sym("NYMEX:CL2!")).unwrap();
        assert_eq!(
            two.future_instrument().unwrap().name,
            "Crude Oil (WTI) Futures (2nd contract)"
        );
        let stock = ExchangeSymbol::parse(&sym("NASDAQ:AAPL")).unwrap();
        assert!(stock.future_instrument().is_none());
    }

    #[test]
    fn maps_provider_hits() {
        let mut yahoo = ExchangeSymbol::parse(&sym("NASDAQ:AAPL"))
            .unwrap()
            .databento()
            .instrument();
        yahoo.symbol = sym("YAHOO:BRK-B");
        yahoo.exchange = "NYSE".into();
        assert_eq!(
            ExchangeSymbol::of_instrument(&yahoo).unwrap().to_string(),
            "NYSE:BRK.B"
        );
        yahoo.symbol = sym("ALPACA:SPY");
        yahoo.exchange = "ARCA".into();
        yahoo.kind = InstrumentKind::Fund;
        assert_eq!(
            ExchangeSymbol::of_instrument(&yahoo).unwrap().to_string(),
            "ARCA:SPY"
        );
        yahoo.exchange = "OTC".into();
        assert_eq!(ExchangeSymbol::of_instrument(&yahoo), None);
        // Mutual funds are not exchange-traded.
        yahoo.symbol = sym("YAHOO:NQVRX");
        yahoo.exchange = "NAS".into();
        assert_eq!(ExchangeSymbol::of_instrument(&yahoo), None);
        yahoo.symbol = sym("YAHOO:QQQ");
        assert_eq!(
            ExchangeSymbol::of_instrument(&yahoo).unwrap().to_string(),
            "NASDAQ:QQQ"
        );

        let mut fut = Ticker::parse("NQ.v.1").unwrap().instrument();
        assert_eq!(
            ExchangeSymbol::of_instrument(&fut).unwrap().to_string(),
            "CME:NQ2!"
        );
        fut.symbol = sym("YAHOO:GC=F");
        assert_eq!(
            ExchangeSymbol::of_instrument(&fut).unwrap().to_string(),
            "COMEX:GC1!"
        );
        fut.symbol = sym("YAHOO:ZZ=F");
        assert_eq!(ExchangeSymbol::of_instrument(&fut), None);
    }

    #[test]
    fn canonical_exchanges() {
        for (raw, want) in [
            ("NMS", Some("NASDAQ")),
            ("NasdaqGS", Some("NASDAQ")),
            ("NASDAQ", Some("NASDAQ")),
            ("NYQ", Some("NYSE")),
            ("NYSE", Some("NYSE")),
            ("NYSEArca", Some("ARCA")),
            ("PCX", Some("ARCA")),
            ("NYSE American", Some("AMEX")),
            ("ASE", Some("AMEX")),
            ("BATS", Some("BATS")),
            ("Cboe US", Some("BATS")),
            ("OTC", None),
            ("LSE", None),
        ] {
            assert_eq!(canonical_exchange(raw), want, "{raw}");
        }
    }

    #[test]
    fn futures_search() {
        let tickers = |q: &str| {
            ExchangeSymbol::search_futures(q)
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
        };
        assert_eq!(tickers("nq1!"), ["CME:NQ1!"]);
        assert_eq!(tickers("NQ2!"), ["CME:NQ2!"]);
        assert_eq!(tickers("nq")[0], "CME:NQ1!");
        assert_eq!(tickers("gold"), ["COMEX:GC1!", "COMEX:MGC1!"]);
        assert!(tickers("zzz").is_empty());
        assert!(tickers("").is_empty());
    }
}
