//! Which coin or company a Candela symbol stands for.
//!
//! Pure string rules, no provider calls: a logo must never cost a market-data
//! request. Many symbols name one [`Asset`] (`BINANCE:BTCUSDT`,
//! `BINANCE:BTCUSDT.P`, `COINBASE:BTC-USD` are all Bitcoin), and logos are
//! fetched and cached per asset. Whatever has no company or coin behind it
//! (futures, indices, currencies) is `None`. [`super::elbstream`] knows logos
//! of some of those.

use candela_market::{
    databento::catalog::Ticker,
    exchange::{ExchangeSymbol, STOCK_EXCHANGES},
};
use candela_model::Symbol;

/// Longest coin or stock ticker looked up.
const MAX_CODE: usize = 20;

/// Quote assets of Binance symbols (`BTCUSDT` has no separator). Only quotes
/// Binance still lists: delisted ones make live symbols ambiguous (`ADAEUR`
/// would end in `AEUR`, `BNBUSD` in `BUSD`).
const BINANCE_QUOTES: &[&str] = &[
    "FDUSD", "RLUSD", "USDT", "USDC", "USD1", "USDS", "EURI", "DOGE", "BTC", "ETH", "BNB", "XRP",
    "SOL", "TRX", "DAI", "TRY", "EUR", "BRL", "ARS", "JPY", "MXN", "COP", "IDR", "KZT", "AED",
    "THB", "ZAR", "PLN", "RON", "UAH", "CZK", "GBP", "AUD", "USD", "U",
];

/// Government currencies: a pair of two of these is foreign exchange, and one
/// as the base (`EURUSDT`) has no coin.
pub(super) const FIAT: &[&str] = &[
    "USD", "EUR", "GBP", "JPY", "CHF", "AUD", "NZD", "CAD", "PLN", "CZK", "HUF", "RON", "SEK",
    "NOK", "DKK", "TRY", "RUB", "UAH", "BRL", "MXN", "ARS", "COP", "CLP", "ZAR", "CNY", "HKD",
    "SGD", "KRW", "INR", "IDR", "THB", "MYR", "PHP", "VND", "TWD", "ILS", "AED", "SAR", "KZT",
    "NGN",
];

/// Exchange suffixes of non-US stocks that Yahoo and logo.dev write the same
/// way (`SAP.DE`, `7203.T`). Anything else after a dot (`ESZ26.CME`,
/// `DX-Y.NYB`) is not a stock.
const FOREIGN_SUFFIXES: &[&str] = &[
    "TO", "V", "CN", "NE", "MX", "SA", "BA", "SN", "CL", "L", "IL", "AQ", "IR", "PA", "AS", "BR",
    "LS", "MC", "MI", "DE", "F", "SG", "DU", "HM", "BE", "MU", "SW", "VI", "ST", "OL", "CO", "HE",
    "IC", "TL", "RG", "WA", "PR", "BD", "AT", "IS", "ME", "T", "HK", "SS", "SZ", "TW", "TWO", "KS",
    "KQ", "NS", "BO", "SI", "BK", "JK", "KL", "VN", "AX", "NZ", "TA", "SR", "AE", "QA", "KW", "CA",
    "JO",
];

/// What a logo belongs to. The code is upper-case `A-Z0-9`, plus `.` and `-`
/// in stock tickers, so it is safe in a file name and a URL.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Asset {
    /// A coin or token by its ticker: `BTC`.
    Crypto(String),
    /// A listed company or fund. US stocks without a suffix and with
    /// Nasdaq-style share classes (`AAPL`, `BRK.B`), others with Yahoo's
    /// exchange suffix (`SAP.DE`).
    Stock(String),
}

impl Asset {
    /// The asset `symbol` trades, if it is one that can have a logo.
    pub fn of(symbol: &Symbol) -> Option<Self> {
        let ticker = symbol.ticker();
        match symbol.provider() {
            "BINANCE" => crypto(binance_base(ticker)?),
            "COINBASE" => crypto(ticker.split_once(['-', '/'])?.0),
            "YAHOO" => yahoo(ticker),
            "ALPACA" => match ticker.split_once('/') {
                Some((base, _)) => crypto(base),
                None => us_stock(ticker),
            },
            "DATABENTO" => match Ticker::parse(ticker).ok()? {
                Ticker::Equity(t) => us_stock(&t),
                Ticker::Future { .. } => None,
            },
            exchange if STOCK_EXCHANGES.contains(&exchange) => {
                match ExchangeSymbol::parse(symbol).ok()? {
                    ExchangeSymbol::Stock { ticker, .. } => us_stock(&ticker),
                    ExchangeSymbol::Future { .. } => None,
                }
            }
            _ => None,
        }
    }

    /// Name in the cache: `crypto-BTC`, `stock-BRK.B`.
    pub fn key(&self) -> String {
        match self {
            Self::Crypto(c) => format!("crypto-{c}"),
            Self::Stock(t) => format!("stock-{t}"),
        }
    }

    /// `BRK.B` → (`BRK`, `B`); `None` for one class and for foreign stocks.
    pub fn share_class(&self) -> Option<(&str, &str)> {
        match self {
            Self::Stock(t) => t
                .split_once('.')
                .filter(|(_, class)| !FOREIGN_SUFFIXES.contains(class)),
            Self::Crypto(_) => None,
        }
    }
}

fn crypto(base: &str) -> Option<Asset> {
    let base = base.to_ascii_uppercase();
    if FIAT.contains(&base.as_str()) {
        return None;
    }
    // Contracts on many units of a cheap coin: 1000SHIB, 1MBABYDOGE.
    let base = ["1000000", "10000", "1000", "1M"]
        .iter()
        .find_map(|p| base.strip_prefix(p))
        .filter(|rest| rest.len() > 1 && rest.starts_with(|c: char| c.is_ascii_uppercase()))
        .unwrap_or(&base);
    let valid =
        (1..=MAX_CODE).contains(&base.len()) && base.bytes().all(|b| b.is_ascii_alphanumeric());
    valid.then(|| Asset::Crypto(base.to_owned()))
}

/// `BTCUSDT`, `BTCUSDT.P` (perpetual), `BTCUSDT_260327` (dated) → `BTC`.
fn binance_base(ticker: &str) -> Option<&str> {
    let pair = ticker.split(['.', '_']).next()?;
    BINANCE_QUOTES
        .iter()
        .find_map(|q| pair.strip_suffix(q))
        .filter(|base| !base.is_empty())
}

/// A US ticker: letters, optionally a share class (`BRK.B`).
fn us_stock(ticker: &str) -> Option<Asset> {
    let letters = |s: &str, max: usize| {
        (1..=max).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_uppercase())
    };
    let ok = match ticker.split_once('.') {
        Some((head, class)) => letters(head, 5) && letters(class, 2),
        None => letters(ticker, 5),
    };
    ok.then(|| Asset::Stock(ticker.to_owned()))
}

/// Yahoo marks other markets in the ticker: `^GSPC`, `NQ=F`, `EURUSD=X`,
/// `BTC-USD`, `SAP.DE`, `BRK-B`.
fn yahoo(ticker: &str) -> Option<Asset> {
    if ticker.contains(['^', '=']) {
        return None;
    }
    if let Some((head, suffix)) = ticker.rsplit_once('.') {
        let code = |s: &str| {
            (1..=12).contains(&s.len())
                && s.bytes()
                    .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'-')
        };
        return (FOREIGN_SUFFIXES.contains(&suffix) && code(head))
            .then(|| Asset::Stock(ticker.to_owned()));
    }
    match ticker.rsplit_once('-') {
        Some((base, quote)) if FIAT.contains(&quote) => {
            // Yahoo numbers coins whose ticker is taken: SUI20947-USD.
            let name = base.trim_end_matches(|c: char| c.is_ascii_digit());
            crypto(if !name.is_empty() && base.len() >= name.len() + 3 {
                name
            } else {
                base
            })
        }
        Some((head, class)) => us_stock(&format!("{head}.{class}")),
        None => us_stock(ticker),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn key(symbol: &str) -> Option<String> {
        Asset::of(&symbol.parse().unwrap()).map(|a| a.key())
    }

    #[test]
    fn pairs_share_the_base_coin() {
        for symbol in [
            "BINANCE:BTCUSDT",
            "BINANCE:BTCUSDT.P",
            "BINANCE:BTCUSDT_260327",
            "BINANCE:BTCEUR",
            "BINANCE:BTCUSD1",
            "BINANCE:BTCU",
            "COINBASE:BTC-USD",
            "COINBASE:BTC-USDC",
            "YAHOO:BTC-USD",
            "YAHOO:BTC-EUR",
            "ALPACA:BTC/USD",
        ] {
            assert_eq!(key(symbol).as_deref(), Some("crypto-BTC"), "{symbol}");
        }
    }

    #[test]
    fn binance_quotes_are_split_at_the_right_place() {
        for (symbol, base) in [
            ("BINANCE:ETHBTC", "ETH"),
            ("BINANCE:BNBETH", "BNB"),
            ("BINANCE:TUSDT", "T"),
            ("BINANCE:USDCUSDT", "USDC"),
            ("BINANCE:USDTTRY", "USDT"),
            // Longer, delisted quotes (AEUR, BIDR, BUSD, TUSD) must not win.
            ("BINANCE:ADAEUR", "ADA"),
            ("BINANCE:ARBIDR", "ARB"),
            ("BINANCE:BNBUSD", "BNB"),
            ("BINANCE:USDTUSD", "USDT"),
            ("BINANCE:1INCHUSDT", "1INCH"),
            ("BINANCE:1000SHIBUSDT.P", "SHIB"),
            ("BINANCE:1MBABYDOGEUSDT", "BABYDOGE"),
            ("BINANCE:1000000MOGUSDT.P", "MOG"),
            ("YAHOO:SUI20947-USD", "SUI"),
            ("YAHOO:C98-USD", "C98"),
        ] {
            assert_eq!(key(symbol), Some(format!("crypto-{base}")), "{symbol}");
        }
    }

    #[test]
    fn listings_share_the_company() {
        for symbol in [
            "NASDAQ:AAPL",
            "NYSE:AAPL",
            "YAHOO:AAPL",
            "ALPACA:AAPL",
            "DATABENTO:AAPL",
        ] {
            assert_eq!(key(symbol).as_deref(), Some("stock-AAPL"), "{symbol}");
        }
        for symbol in ["NYSE:BRK.B", "YAHOO:BRK-B", "ALPACA:BRK.B"] {
            assert_eq!(key(symbol).as_deref(), Some("stock-BRK.B"), "{symbol}");
        }
        assert_eq!(
            Asset::Stock("BRK.B".into()).share_class(),
            Some(("BRK", "B"))
        );
        assert_eq!(Asset::Stock("SAP.DE".into()).share_class(), None);
        assert_eq!(key("YAHOO:SAP.DE").as_deref(), Some("stock-SAP.DE"));
        assert_eq!(key("YAHOO:7203.T").as_deref(), Some("stock-7203.T"));
        assert_eq!(key("YAHOO:ATCO-A.ST").as_deref(), Some("stock-ATCO-A.ST"));
    }

    #[test]
    fn markets_without_a_logo() {
        for symbol in [
            "CME:NQ1!",
            "COMEX:GC2!",
            "DATABENTO:ES.c.0",
            "DATABENTO:ESZ6",
            "YAHOO:NQ=F",
            "YAHOO:^GSPC",
            "YAHOO:EURUSD=X",
            "YAHOO:ESZ26.CME",
            "YAHOO:DX-Y.NYB",
            "BINANCE:EURUSDT",
            "COINBASE:EUR-USD",
            "ALPACA:EUR/USD",
            "BINANCE:USDT",
            "FOREX:EUR/USD",
            "NASDAQ:TOOLONG",
        ] {
            assert_eq!(key(symbol), None, "{symbol}");
        }
    }

    /// Codes end up in file names and request URLs.
    #[test]
    fn hostile_tickers_are_refused() {
        for symbol in [
            "BINANCE:../../etc/passwdUSDT",
            "BINANCE:A/BUSDT",
            "BINANCE:币安人生USDT",
            "COINBASE:..-USD",
            "COINBASE:A?x=1-USD",
            "YAHOO:../X.DE",
            "YAHOO:%2e%2e.DE",
            "YAHOO:A&B",
            "ALPACA:../A/USD",
            "NASDAQ:../AAPL",
        ] {
            if let Ok(symbol) = symbol.parse::<Symbol>() {
                assert_eq!(Asset::of(&symbol), None, "{symbol}");
            }
        }
        let long = format!("BINANCE:{}USDT", "A".repeat(64));
        assert_eq!(key(&long), None);
    }
}
