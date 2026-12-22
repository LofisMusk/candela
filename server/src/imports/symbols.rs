//! Symbols as other platforms write them (`CME_MINI:NQ1!`, `COINBASE:BTCUSD`)
//! mapped to symbols Candela can load.
//!
//! The mapping is a table and a few rules: nothing here asks a provider, so a
//! mapped symbol can still turn out to be unknown to it. What has no
//! counterpart is an `Err` with the reason, for the user to read.

use candela_market::{
    databento::{DATABENTO, Ticker, catalog},
    exchange::{ExchangeSymbol, canonical_exchange},
};
use candela_model::Symbol;
use rust_decimal::Decimal;

use crate::market::providers::{ALPACA, BINANCE, YAHOO};

/// A symbol Candela can load.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mapped {
    pub symbol: Symbol,
    /// Not the venue of the file, but another source of the same pair
    /// (`BITSTAMP:BTCUSD` as `YAHOO:BTC-USD`): prices differ a little.
    pub substitute: bool,
}

/// Longest accepted symbol.
const MAX_LEN: usize = 64;

/// Venues whose dollar pairs of [`COINS`] Yahoo also quotes.
const USD_VENUES: &[&str] = &[
    "COINBASE", "KRAKEN", "BITSTAMP", "GEMINI", "CRYPTO", "BITFINEX",
];
/// Venues whose Tether pairs of [`COINS`] Binance also trades.
const USDT_VENUES: &[&str] = &[
    "BYBIT",
    "OKX",
    "KUCOIN",
    "BITGET",
    "MEXC",
    "GATEIO",
    "GATE",
    "HUOBI",
    "HTX",
    "COINBASE",
    "KRAKEN",
    "BITFINEX",
    "CRYPTO",
    "CRYPTOCOM",
    "BINGX",
    "PHEMEX",
];
/// Coins that are the same asset under the same ticker everywhere. Smaller
/// coins are left out: their tickers are reused.
const COINS: &[&str] = &[
    "BTC", "ETH", "SOL", "XRP", "ADA", "DOGE", "LTC", "BCH", "DOT", "LINK", "AVAX", "ATOM", "ETC",
    "XLM", "TRX", "BNB", "FIL", "AAVE", "ALGO",
];
/// Venues with foreign exchange pairs.
const FX_VENUES: &[&str] = &[
    "FX",
    "FX_IDC",
    "IDC",
    "OANDA",
    "FOREXCOM",
    "SAXO",
    "FXCM",
    "PEPPERSTONE",
    "CAPITALCOM",
    "ICMARKETS",
    "EIGHTCAP",
    "VANTAGE",
    "BLACKBULL",
    "CMCMARKETS",
    "THINKMARKETS",
    "FPMARKETS",
    "TICKMILL",
    "FXOPEN",
    "SKILLING",
    "FUSIONMARKETS",
];
const CURRENCIES: &[&str] = &[
    "USD", "EUR", "GBP", "JPY", "CHF", "AUD", "NZD", "CAD", "SEK", "NOK", "DKK", "PLN", "CZK",
    "HUF", "TRY", "ZAR", "MXN", "SGD", "HKD", "CNH", "CNY", "ILS", "INR", "KRW", "THB", "BRL",
    "RON",
];

/// Index tickers and Yahoo's names for them.
const INDICES: &[(&str, &str)] = &[
    ("SPX", "^GSPC"),
    ("NDX", "^NDX"),
    ("IXIC", "^IXIC"),
    ("DJI", "^DJI"),
    ("RUT", "^RUT"),
    ("VIX", "^VIX"),
    ("NYA", "^NYA"),
    ("SOX", "^SOX"),
    ("DXY", "DX-Y.NYB"),
    ("US10Y", "^TNX"),
    ("US30Y", "^TYX"),
    ("US05Y", "^FVX"),
    ("DAX", "^GDAXI"),
    ("DEU40", "^GDAXI"),
    ("UKX", "^FTSE"),
    ("CAC40", "^FCHI"),
    ("PX1", "^FCHI"),
    ("SX5E", "^STOXX50E"),
    ("NI225", "^N225"),
    ("HSI", "^HSI"),
    ("NIFTY", "^NSEI"),
    ("SENSEX", "^BSESN"),
    ("KOSPI", "^KS11"),
    ("XJO", "^AXJO"),
];
/// Where those index tickers mean the index, not a stock of that name.
const INDEX_VENUES: &[&str] = &[
    "SP",
    "TVC",
    "CBOE",
    "NASDAQ",
    "DJ",
    "INDEX",
    "ICEUS",
    "XETR",
    "EURONEXT",
    "FTSE",
    "CBOEFTSE",
    "CAPITALCOM",
    "NSE",
    "BSE",
    "HSI",
    "KRX",
    "ASX",
    "STOXX",
    "NYSE",
];

/// Stock exchanges outside the US: prefix, Yahoo's suffix.
const FOREIGN: &[(&str, &str)] = &[
    ("GPW", "WA"),
    ("NEWCONNECT", "WA"),
    ("XETR", "DE"),
    ("FWB", "F"),
    ("LSE", "L"),
    ("MIL", "MI"),
    ("BME", "MC"),
    ("SIX", "SW"),
    ("OMXSTO", "ST"),
    ("OMXCOP", "CO"),
    ("OMXHEX", "HE"),
    ("OSL", "OL"),
    ("VIE", "VI"),
    ("PSECZ", "PR"),
    ("BET", "BD"),
    ("TSX", "TO"),
    ("TSXV", "V"),
    ("ASX", "AX"),
    ("NZX", "NZ"),
    ("NSE", "NS"),
    ("BSE", "BO"),
    ("HKEX", "HK"),
    ("TSE", "T"),
    ("KRX", "KS"),
    ("KOSDAQ", "KQ"),
    ("TWSE", "TW"),
    ("SGX", "SI"),
    ("SSE", "SS"),
    ("SZSE", "SZ"),
    ("BMFBOVESPA", "SA"),
    ("JSE", "JO"),
    ("TASE", "TA"),
    ("BIST", "IS"),
];

/// Maps a symbol of another platform. `databento`: the server has a Databento
/// key, which single contract months and second months need.
pub fn map(raw: &str, databento: bool) -> Result<Mapped, String> {
    let written = raw.trim();
    let raw = written.to_ascii_uppercase();
    if raw.len() > MAX_LEN || !raw.bytes().all(|b| b.is_ascii_graphic()) {
        return Err("not a symbol".into());
    }
    let Some((venue, ticker)) = raw.split_once(':') else {
        return Err("no exchange in front of the ticker (EXCHANGE:TICKER)".into());
    };
    if ticker.contains(':') || venue.contains(['+', '-', '*', '/', '(']) {
        return Err("formulas of several symbols are not supported".into());
    }
    if venue.is_empty() || ticker.is_empty() {
        return Err("not a symbol".into());
    }

    match venue {
        BINANCE => return binance(ticker),
        // Candela's own names, e.g. from a list written by hand.
        YAHOO | ALPACA if plain(ticker, "^=.-_") => return exact(venue, ticker),
        DATABENTO if !databento => return Err(NEEDS_DATABENTO.into()),
        DATABENTO => {
            // `NQ.c.0`: the roll rule is lower case.
            let ticker = &written[written.len() - ticker.len()..];
            return match Ticker::parse(ticker) {
                Ok(_) => exact(DATABENTO, ticker),
                Err(_) => Err("unknown contract or ticker".into()),
            };
        }
        _ => {}
    }
    if let Some(exchange) = futures_exchange(venue) {
        return future(exchange, ticker, databento);
    }
    if INDEX_VENUES.contains(&venue)
        && let Some((_, yahoo)) = INDICES.iter().find(|(t, _)| *t == ticker)
    {
        return exact(YAHOO, yahoo);
    }
    if let Some(exchange) = canonical_exchange(venue) {
        let symbol = Symbol::new(exchange, ticker).map_err(|e| e.to_string())?;
        return match ExchangeSymbol::parse(&symbol) {
            Ok(_) => Ok(Mapped {
                symbol,
                substitute: false,
            }),
            Err(_) => Err(format!("{exchange} has no stock or ETF written like this")),
        };
    }
    if venue == "OTC" && plain(ticker, ".") {
        return exact(YAHOO, &ticker.replace('.', "-"));
    }
    if let Some((_, suffix)) = FOREIGN.iter().find(|(v, _)| *v == venue) {
        return foreign(venue, ticker, suffix);
    }
    if venue == "EURONEXT" {
        return Err(
            "Euronext covers several cities; add it as YAHOO:TICKER.PA (Paris), .AS (Amsterdam), \
             .BR (Brussels) or .LS (Lisbon)"
                .into(),
        );
    }
    if let Some(mapped) = fx(venue, ticker) {
        return mapped;
    }
    if let Some(symbol) = coin(venue, ticker) {
        return substitute(symbol.0, &symbol.1);
    }
    let hint = match ticker {
        "GOLD" | "XAUUSD" => " (the gold future is COMEX:GC1!)",
        "SILVER" | "XAGUSD" => " (the silver future is COMEX:SI1!)",
        "USOIL" | "WTI" | "USOUSD" => " (the crude oil future is NYMEX:CL1!)",
        _ => "",
    };
    Err(
        if USD_VENUES.contains(&venue) || USDT_VENUES.contains(&venue) {
            format!("no data source for this pair on {venue}")
        } else {
            format!("no data source for {venue}{hint}")
        },
    )
}

const NEEDS_DATABENTO: &str = "needs Databento, which this server has not set up";

fn exact(provider: &str, ticker: &str) -> Result<Mapped, String> {
    Ok(Mapped {
        symbol: Symbol::new(provider, ticker).map_err(|e| e.to_string())?,
        substitute: false,
    })
}

fn substitute(provider: &str, ticker: &str) -> Result<Mapped, String> {
    exact(provider, ticker).map(|m| Mapped {
        substitute: true,
        ..m
    })
}

/// Only letters, digits and `extra`.
fn plain(ticker: &str, extra: &str) -> bool {
    ticker
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || extra.contains(c))
}

/// Spot pairs and USD-margined perpetuals are named alike (`BTCUSDT.P`).
fn binance(ticker: &str) -> Result<Mapped, String> {
    let perp = ticker
        .strip_suffix(".P")
        .or_else(|| ticker.strip_suffix("PERP").map(|t| t.trim_end_matches('_')));
    let pair = perp.unwrap_or(ticker);
    if pair.is_empty() || !plain(pair, "_") {
        return Err("not a Binance pair".into());
    }
    if perp.is_none() {
        return exact(BINANCE, ticker);
    }
    if pair.ends_with("USD") {
        return Err("coin-margined contracts are not supported".into());
    }
    exact(BINANCE, &format!("{pair}.P"))
}

/// `CME_MINI`, `NYMEX_DL`, ...: the exchange of a CME Group market segment.
fn futures_exchange(venue: &str) -> Option<&'static str> {
    let base = venue.split('_').next().unwrap_or(venue);
    candela_market::exchange::FUTURES_EXCHANGES
        .iter()
        .find(|e| **e == base)
        .copied()
}

/// Root and rest of a futures ticker: `NQ1!` -> (`NQ`, `1!`),
/// `ESZ2026` -> (`ES`, `Z2026`).
fn split_future(ticker: &str) -> Option<(&str, &str)> {
    if let Some(body) = ticker.strip_suffix('!') {
        let root = body.trim_end_matches(|c: char| c.is_ascii_digit());
        return (root.len() < body.len()).then(|| ticker.split_at(root.len()));
    }
    let digits = ticker.len() - ticker.trim_end_matches(|c: char| c.is_ascii_digit()).len();
    if !matches!(digits, 1 | 2 | 4) || ticker.len() < digits + 2 || !ticker.is_ascii() {
        return None;
    }
    let (root, month) = ticker.split_at(ticker.len() - digits - 1);
    "FGHJKMNQUVXZ"
        .contains(&month[..1])
        .then_some((root, month))
}

fn future(exchange: &str, ticker: &str, databento: bool) -> Result<Mapped, String> {
    let (root, rest) =
        split_future(ticker).ok_or("not a futures contract such as NQ1! or NQZ2026")?;
    let product = catalog::product(root)
        .ok_or_else(|| format!("no data source for the {exchange} future {root}"))?;
    if rest.ends_with('!') {
        let symbol = Symbol::new(product.exchange, ticker).map_err(|e| e.to_string())?;
        if ExchangeSymbol::parse(&symbol).is_err() {
            return Err("no such continuous contract".into());
        }
        if rest != "1!" && !databento {
            return Err(format!("the {rest} contract {NEEDS_DATABENTO}"));
        }
        return exact(symbol.provider(), symbol.ticker());
    }
    if !databento {
        return Err(format!(
            "a single contract month {NEEDS_DATABENTO}; the front month is {}:{root}1!",
            product.exchange
        ));
    }
    // Databento writes one digit of the year: `ESZ6`.
    let (month, year) = rest.split_at(1);
    exact(
        DATABENTO,
        &format!("{root}{month}{}", &year[year.len() - 1..]),
    )
}

fn foreign(venue: &str, ticker: &str, suffix: &str) -> Result<Mapped, String> {
    // London writes `BP.`; share classes are `VOLV_B` here, `VOLV-B` there.
    let ticker = ticker.trim_end_matches('.').replace(['.', '_'], "-");
    if ticker.is_empty() || !plain(&ticker, "-&") {
        return Err(format!("{venue} has no stock written like this"));
    }
    let ticker = match ticker.parse::<u32>() {
        Ok(n) if venue == "HKEX" => format!("{n:04}"),
        _ => ticker,
    };
    exact(YAHOO, &format!("{ticker}.{suffix}"))
}

fn fx(venue: &str, ticker: &str) -> Option<Result<Mapped, String>> {
    if !FX_VENUES.contains(&venue) || ticker.len() != 6 {
        return None;
    }
    let (base, quote) = ticker.split_at_checked(3)?;
    let pair = CURRENCIES.contains(&base) && CURRENCIES.contains(&quote) && base != quote;
    pair.then(|| substitute(YAHOO, &format!("{ticker}=X")))
}

/// The same major coin at a source Candela has.
fn coin(venue: &str, ticker: &str) -> Option<(&'static str, String)> {
    let (pair, perp) = match ticker.strip_suffix(".P") {
        Some(p) => (p, true),
        None => (ticker, false),
    };
    let known = |quote: &str| {
        let base = pair.strip_suffix(quote)?.trim_end_matches(['-', '_']);
        COINS.iter().find(|c| **c == base)
    };
    if USDT_VENUES.contains(&venue)
        && let Some(base) = known("USDT")
    {
        let suffix = if perp { ".P" } else { "" };
        return Some((BINANCE, format!("{base}USDT{suffix}")));
    }
    if USD_VENUES.contains(&venue)
        && !perp
        && let Some(base) = known("USD")
    {
        return Some((YAHOO, format!("{base}-USD")));
    }
    None
}

/// Value of one contract per point of its price, in dollars, for the futures
/// in the catalog: the contract size in the unit the price is quoted in.
pub fn contract_size(root: &str) -> Option<Decimal> {
    let whole = |n: i64| Some(Decimal::from(n));
    match root {
        "MYM" => Some(Decimal::new(5, 1)),
        "MBT" => Some(Decimal::new(1, 1)),
        "MNQ" => whole(2),
        "MES" | "M2K" | "YM" | "BTC" => whole(5),
        "MGC" => whole(10),
        "NQ" => whole(20),
        "ES" | "RTY" | "ZC" | "ZS" | "ZW" | "PL" | "ETH" => whole(50),
        "GC" | "MCL" | "ZM" => whole(100),
        "ZL" => whole(600),
        "CL" | "ZF" | "ZN" | "TN" | "ZB" | "UB" => whole(1_000),
        "ZT" => whole(2_000),
        "SI" => whole(5_000),
        "NG" => whole(10_000),
        "HG" => whole(25_000),
        "RB" | "HO" => whole(42_000),
        "6B" => whole(62_500),
        "6A" | "6C" => whole(100_000),
        "6E" | "6S" => whole(125_000),
        "6J" => whole(12_500_000),
        _ => None,
    }
}

/// Whether a symbol of another platform is a futures contract, and its
/// [`contract_size`] if known.
pub fn contract(raw: &str) -> Option<Option<Decimal>> {
    let (venue, ticker) = raw.split_once(':')?;
    if futures_exchange(venue).is_some() {
        return Some(split_future(ticker).and_then(|(root, _)| contract_size(root)));
    }
    // Futures of other exchanges: continuous contracts only.
    ticker.ends_with('!').then_some(None)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use rust_decimal_macros::dec;

    #[test]
    fn maps_the_same_market() {
        for (raw, expected) in [
            ("BINANCE:BTCUSDT", "BINANCE:BTCUSDT"),
            ("binance:ethusdt.p", "BINANCE:ETHUSDT.P"),
            ("BINANCE:BTCUSDTPERP", "BINANCE:BTCUSDT.P"),
            ("NASDAQ:AAPL", "NASDAQ:AAPL"),
            ("NYSE:BRK.B", "NYSE:BRK.B"),
            ("AMEX:SPY", "AMEX:SPY"),
            ("CBOE:CBOE", "BATS:CBOE"),
            ("CME_MINI:NQ1!", "CME:NQ1!"),
            ("CME_MINI:ES2!", "CME:ES2!"),
            ("CBOT_MINI:YM1!", "CBOT:YM1!"),
            ("NYMEX:CL1!", "NYMEX:CL1!"),
            ("COMEX_MINI:MGC1!", "COMEX:MGC1!"),
            ("CME:6E1!", "CME:6E1!"),
            // The catalog knows the exchange better than the prefix.
            ("NYMEX_MINI:GC1!", "COMEX:GC1!"),
            ("CME_MINI:ESZ2026", "DATABENTO:ESZ6"),
            ("CME:6EH27", "DATABENTO:6EH7"),
            ("SP:SPX", "YAHOO:^GSPC"),
            ("NASDAQ:NDX", "YAHOO:^NDX"),
            ("TVC:DXY", "YAHOO:DX-Y.NYB"),
            ("GPW:CDR", "YAHOO:CDR.WA"),
            ("LSE:BP.", "YAHOO:BP.L"),
            ("OMXSTO:VOLV_B", "YAHOO:VOLV-B.ST"),
            ("HKEX:700", "YAHOO:0700.HK"),
            ("NSE:M&M", "YAHOO:M&M.NS"),
            ("YAHOO:ES=F", "YAHOO:ES=F"),
            ("DATABENTO:NQ.c.0", "DATABENTO:NQ.c.0"),
        ] {
            let mapped = map(raw, true).unwrap_or_else(|e| panic!("{raw}: {e}"));
            assert_eq!(mapped.symbol.to_string(), expected, "{raw}");
            assert!(!mapped.substitute, "{raw}");
        }
    }

    #[test]
    fn substitutes_are_marked() {
        for (raw, expected) in [
            ("COINBASE:BTCUSD", "YAHOO:BTC-USD"),
            ("COINBASE:BTC-USD", "YAHOO:BTC-USD"),
            ("KRAKEN:ETHUSD", "YAHOO:ETH-USD"),
            ("BYBIT:BTCUSDT.P", "BINANCE:BTCUSDT.P"),
            ("OKX:SOLUSDT", "BINANCE:SOLUSDT"),
            ("OANDA:EURUSD", "YAHOO:EURUSD=X"),
            ("FX:USDJPY", "YAHOO:USDJPY=X"),
        ] {
            assert_eq!(
                map(raw, false).unwrap(),
                Mapped {
                    symbol: expected.parse().unwrap(),
                    substitute: true
                },
                "{raw}"
            );
        }
    }

    #[test]
    fn says_why_a_symbol_cannot_be_mapped() {
        for (raw, reason) in [
            ("AAPL", "no exchange in front"),
            ("NASDAQ:AAPL/NASDAQ:MSFT", "formulas"),
            ("1/BINANCE:BTCUSDT", "formulas"),
            ("BINANCE:BTCUSD.P", "coin-margined"),
            (
                "COINBASE:TINYUSD",
                "no data source for this pair on COINBASE",
            ),
            ("CRYPTOCAP:BTC.D", "no data source for CRYPTOCAP"),
            ("OANDA:XAUUSD", "COMEX:GC1!"),
            ("OANDA:SPX500USD", "no data source for OANDA"),
            ("EUREX:FDAX1!", "no data source for EUREX"),
            ("CME:LE1!", "the CME future LE"),
            ("CME_MINI:NQ0!", "no such continuous contract"),
            ("CME_MINI:NQ", "not a futures contract"),
            ("EURONEXT:MC", ".PA (Paris)"),
            ("NYSE:BAC/PL", "NYSE has no stock"),
            ("BINANCE:", "not a symbol"),
            ("NASDAQ:<b>", "NASDAQ has no stock"),
            ("NASDAQ:ÄÖ", "not a symbol"),
        ] {
            let got = map(raw, true).unwrap_err();
            assert!(got.contains(reason), "{raw}: {got}");
        }
        assert!(map(&format!("NASDAQ:{}", "A".repeat(100)), true).is_err());
    }

    #[test]
    fn contract_months_need_databento() {
        assert_eq!(
            map("CME_MINI:NQ1!", false).unwrap().symbol.to_string(),
            "CME:NQ1!"
        );
        for raw in ["CME_MINI:NQ2!", "CME_MINI:NQZ2026", "DATABENTO:NQZ6"] {
            assert!(map(raw, false).unwrap_err().contains("Databento"), "{raw}");
        }
        assert!(
            map("CME_MINI:NQZ2026", false)
                .unwrap_err()
                .contains("CME:NQ1!")
        );
    }

    #[test]
    fn contract_sizes() {
        // Every future in the catalog has one.
        for p in catalog::PRODUCTS {
            assert!(contract_size(p.root).is_some(), "{}", p.root);
        }
        assert_eq!(contract("CME_MINI:MNQ1!"), Some(Some(dec!(2))));
        assert_eq!(contract("CME_MINI:MESM2026"), Some(Some(dec!(5))));
        assert_eq!(contract("CBOT_MINI:MYM1!"), Some(Some(dec!(0.5))));
        assert_eq!(contract("EUREX:FDAX1!"), Some(None));
        assert_eq!(contract("CME:XYZ1!"), Some(None));
        assert_eq!(contract("NASDAQ:AAPL"), None);
        assert_eq!(contract("BINANCE:BTCUSDT.P"), None);
    }
}
