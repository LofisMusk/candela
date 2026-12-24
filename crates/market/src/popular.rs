//! Popular symbols: what the symbol search offers before anything is typed
//! and with the first keystroke, before a provider has answered.
//!
//! The list is made by hand (Candela counts no usage) and its order is the
//! ranking; the first dozen mixes the kinds of markets, since an empty search
//! shows them. Rules for an entry:
//!
//! - The symbol is spelled as `GET /api/v1/symbols` returns it, so picking
//!   it is the same as picking the search result: exchange symbols for
//!   futures and US stocks, `BINANCE:` for coins, `YAHOO:` for indices and
//!   currencies.
//! - It opens for every user: no provider that needs the user's own key and
//!   no second futures months (they need Databento).
//!
//! `tests/live.rs` checks both against the real providers: run it after a
//! change, companies do move between exchanges.

use std::sync::LazyLock;

use candela_model::{InstrumentKind, Symbol};
use serde::Serialize;

use crate::exchange::ExchangeSymbol;

/// One entry, ready for the wire.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PopularSymbol {
    /// As the symbol search returns it, e.g. `CME:NQ1!`.
    pub symbol: Symbol,
    /// Name shown to users, e.g. `E-mini Nasdaq-100 Futures`.
    pub name: String,
    /// What it is.
    pub kind: InstrumentKind,
    /// Exchange shown to users.
    pub exchange: String,
    /// What people call it when they type it in full: `NQ`, `NVDA`, `BTC`,
    /// `EURUSD`. A query equal to it means this symbol.
    pub code: &'static str,
    /// Further words that find it and are not in its name.
    pub keywords: &'static [&'static str],
}

/// A row of the table below. Futures take their name from the catalog.
struct Row {
    symbol: &'static str,
    name: &'static str,
    kind: InstrumentKind,
    exchange: &'static str,
    code: &'static str,
    keywords: &'static [&'static str],
}

const fn row(
    kind: InstrumentKind,
    symbol: &'static str,
    code: &'static str,
    name: &'static str,
    exchange: &'static str,
    keywords: &'static [&'static str],
) -> Row {
    Row {
        symbol,
        name,
        kind,
        exchange,
        code,
        keywords,
    }
}

const fn future(
    symbol: &'static str,
    code: &'static str,
    keywords: &'static [&'static str],
) -> Row {
    row(InstrumentKind::Futures, symbol, code, "", "", keywords)
}

const fn stock(
    symbol: &'static str,
    code: &'static str,
    name: &'static str,
    keywords: &'static [&'static str],
) -> Row {
    row(InstrumentKind::Stock, symbol, code, name, "", keywords)
}

const fn fund(
    symbol: &'static str,
    code: &'static str,
    name: &'static str,
    keywords: &'static [&'static str],
) -> Row {
    row(InstrumentKind::Fund, symbol, code, name, "", keywords)
}

/// Named like Binance's instruments (`BTC / USDT`), with the coin's name.
const fn coin(
    symbol: &'static str,
    code: &'static str,
    name: &'static str,
    keywords: &'static [&'static str],
) -> Row {
    row(
        InstrumentKind::Crypto,
        symbol,
        code,
        name,
        "BINANCE",
        keywords,
    )
}

const fn index(
    symbol: &'static str,
    code: &'static str,
    name: &'static str,
    exchange: &'static str,
    keywords: &'static [&'static str],
) -> Row {
    row(
        InstrumentKind::Index,
        symbol,
        code,
        name,
        exchange,
        keywords,
    )
}

const fn forex(
    symbol: &'static str,
    code: &'static str,
    name: &'static str,
    keywords: &'static [&'static str],
) -> Row {
    row(InstrumentKind::Forex, symbol, code, name, "CCY", keywords)
}

#[rustfmt::skip]
const ROWS: &[Row] = &[
    // An empty search shows these first: one of everything.
    future("CME:NQ1!", "NQ", &["US100", "NAS100"]),
    future("CME:ES1!", "ES", &["SP500", "SPX", "US500"]),
    coin("BINANCE:BTCUSDT", "BTC", "Bitcoin / USDT", &[]),
    stock("NASDAQ:NVDA", "NVDA", "NVIDIA Corporation", &[]),
    future("COMEX:GC1!", "GC", &["XAUUSD"]),
    stock("NASDAQ:AAPL", "AAPL", "Apple Inc.", &[]),
    future("NYMEX:CL1!", "CL", &["USOIL"]),
    forex("YAHOO:EURUSD=X", "EURUSD", "EUR/USD", &["EURO", "DOLLAR"]),
    stock("NASDAQ:TSLA", "TSLA", "Tesla, Inc.", &[]),
    coin("BINANCE:ETHUSDT", "ETH", "Ethereum / USDT", &["ETHER"]),
    fund("ARCA:SPY", "SPY", "SPDR S&P 500 ETF", &["SP500"]),
    fund("NASDAQ:QQQ", "QQQ", "Invesco QQQ Trust", &["NASDAQ 100"]),

    // Large US companies.
    stock("NASDAQ:MSFT", "MSFT", "Microsoft Corporation", &[]),
    stock("NASDAQ:AMZN", "AMZN", "Amazon.com, Inc.", &[]),
    stock("NASDAQ:META", "META", "Meta Platforms, Inc.", &["FACEBOOK"]),
    stock("NASDAQ:GOOGL", "GOOGL", "Alphabet Inc.", &["GOOGLE"]),
    stock("NASDAQ:AMD", "AMD", "Advanced Micro Devices, Inc.", &[]),
    stock("NASDAQ:NFLX", "NFLX", "Netflix, Inc.", &[]),
    stock("NASDAQ:AVGO", "AVGO", "Broadcom Inc.", &[]),
    stock("NASDAQ:PLTR", "PLTR", "Palantir Technologies Inc.", &[]),
    stock("NASDAQ:COIN", "COIN", "Coinbase Global, Inc.", &[]),
    stock("NASDAQ:MSTR", "MSTR", "Strategy Inc", &["MICROSTRATEGY"]),

    // Futures.
    future("CBOT:YM1!", "YM", &["DOW JONES", "US30"]),
    future("CME:RTY1!", "RTY", &["US2000"]),
    future("COMEX:SI1!", "SI", &["XAGUSD"]),
    future("NYMEX:NG1!", "NG", &["GAS"]),
    future("CME:MNQ1!", "MNQ", &[]),
    future("CME:MES1!", "MES", &["SP500"]),
    future("COMEX:MGC1!", "MGC", &[]),
    future("NYMEX:MCL1!", "MCL", &[]),
    future("COMEX:HG1!", "HG", &[]),
    future("CBOT:ZN1!", "ZN", &["TREASURY", "BONDS"]),
    future("CBOT:ZB1!", "ZB", &["BONDS", "30-YEAR"]),
    future("CME:6E1!", "6E", &["EURUSD"]),
    future("CME:BTC1!", "BTC1!", &[]),
    future("CBOT:ZC1!", "ZC", &[]),
    future("CBOT:ZW1!", "ZW", &[]),
    future("CBOT:ZS1!", "ZS", &[]),

    // Coins.
    coin("BINANCE:SOLUSDT", "SOL", "Solana / USDT", &[]),
    coin("BINANCE:XRPUSDT", "XRP", "XRP / USDT", &["RIPPLE"]),
    coin("BINANCE:BNBUSDT", "BNB", "BNB / USDT", &["BINANCE COIN"]),
    coin("BINANCE:DOGEUSDT", "DOGE", "Dogecoin / USDT", &[]),
    coin("BINANCE:ADAUSDT", "ADA", "Cardano / USDT", &[]),
    coin("BINANCE:LINKUSDT", "LINK", "Chainlink / USDT", &[]),
    coin("BINANCE:AVAXUSDT", "AVAX", "Avalanche / USDT", &[]),
    coin("BINANCE:LTCUSDT", "LTC", "Litecoin / USDT", &[]),
    coin("BINANCE:DOTUSDT", "DOT", "Polkadot / USDT", &[]),
    coin("BINANCE:SUIUSDT", "SUI", "Sui / USDT", &[]),

    // Indices.
    index("YAHOO:^GSPC", "GSPC", "S&P 500", "SNP", &["SPX", "SP500", "INDEX"]),
    index("YAHOO:^NDX", "NDX", "NASDAQ-100", "NASDAQ GIDS", &["INDEX"]),
    index("YAHOO:^DJI", "DJI", "Dow Jones Industrial Average", "Dow Jones", &["INDEX"]),
    index("YAHOO:^VIX", "VIX", "CBOE Volatility Index", "CXI", &["FEAR"]),

    // Currencies.
    forex("YAHOO:GBPUSD=X", "GBPUSD", "GBP/USD", &["POUND", "STERLING"]),
    forex("YAHOO:JPY=X", "USDJPY", "USD/JPY", &["YEN"]),
    forex("YAHOO:CHF=X", "USDCHF", "USD/CHF", &["FRANC"]),
    forex("YAHOO:AUDUSD=X", "AUDUSD", "AUD/USD", &["AUSTRALIAN"]),
    forex("YAHOO:CAD=X", "USDCAD", "USD/CAD", &["CANADIAN"]),
    forex("YAHOO:PLN=X", "USDPLN", "USD/PLN", &["ZLOTY", "DOLLAR"]),
    forex("YAHOO:EURPLN=X", "EURPLN", "EUR/PLN", &["ZLOTY", "EURO"]),
    forex("YAHOO:EURGBP=X", "EURGBP", "EUR/GBP", &["EURO", "POUND"]),
    forex("YAHOO:EURJPY=X", "EURJPY", "EUR/JPY", &["EURO", "YEN"]),

    // More funds.
    fund("ARCA:IWM", "IWM", "iShares Russell 2000 ETF", &[]),
    fund("ARCA:DIA", "DIA", "SPDR Dow Jones Industrial Average ETF Trust", &[]),
    fund("ARCA:GLD", "GLD", "SPDR Gold Shares", &[]),
    fund("ARCA:SLV", "SLV", "iShares Silver Trust", &[]),
    fund("NASDAQ:TLT", "TLT", "iShares 20+ Year Treasury Bond ETF", &["BONDS"]),
    fund("ARCA:VOO", "VOO", "Vanguard S&P 500 ETF", &["SP500"]),
    fund("NASDAQ:IBIT", "IBIT", "iShares Bitcoin Trust ETF", &[]),

    // More US companies, the one-letter tickers among them: those are typed
    // in full with the first keystroke.
    stock("NYSE:TSM", "TSM", "Taiwan Semiconductor Manufacturing Company Limited", &["TSMC"]),
    stock("NASDAQ:INTC", "INTC", "Intel Corporation", &[]),
    stock("NASDAQ:MU", "MU", "Micron Technology, Inc.", &[]),
    stock("NASDAQ:SMCI", "SMCI", "Super Micro Computer, Inc.", &[]),
    stock("NASDAQ:HOOD", "HOOD", "Robinhood Markets, Inc.", &[]),
    stock("NYSE:GME", "GME", "GameStop Corp.", &[]),
    stock("NYSE:BABA", "BABA", "Alibaba Group Holding Limited", &[]),
    stock("NYSE:JPM", "JPM", "JPMorgan Chase & Co.", &["JP MORGAN"]),
    stock("NYSE:BRK.B", "BRK.B", "Berkshire Hathaway Inc.", &["BRKB"]),
    stock("NYSE:LLY", "LLY", "Eli Lilly and Company", &[]),
    stock("NYSE:UNH", "UNH", "UnitedHealth Group Incorporated", &[]),
    stock("NYSE:V", "V", "Visa Inc.", &[]),
    stock("NYSE:MA", "MA", "Mastercard Incorporated", &[]),
    stock("NASDAQ:WMT", "WMT", "Walmart Inc.", &[]),
    stock("NASDAQ:COST", "COST", "Costco Wholesale Corporation", &[]),
    stock("NYSE:XOM", "XOM", "Exxon Mobil Corporation", &[]),
    stock("NYSE:DIS", "DIS", "The Walt Disney Company", &[]),
    stock("NYSE:BA", "BA", "The Boeing Company", &[]),
    stock("NYSE:NKE", "NKE", "NIKE, Inc.", &[]),
    stock("NYSE:KO", "KO", "The Coca-Cola Company", &["COCACOLA"]),
    stock("NYSE:MCD", "MCD", "McDonald's Corporation", &[]),
    stock("NYSE:UBER", "UBER", "Uber Technologies, Inc.", &[]),
    stock("NYSE:ORCL", "ORCL", "Oracle Corporation", &[]),
    stock("NYSE:F", "F", "Ford Motor Company", &[]),
    stock("NYSE:C", "C", "Citigroup Inc.", &["CITIBANK"]),
    stock("NYSE:T", "T", "AT&T Inc.", &[]),
];

/// The popular symbols, best known first.
pub fn popular() -> &'static [PopularSymbol] {
    static LIST: LazyLock<Vec<PopularSymbol>> =
        LazyLock::new(|| ROWS.iter().filter_map(entry).collect());
    &LIST
}

/// `None` for a symbol that does not exist; a test keeps those out.
fn entry(row: &Row) -> Option<PopularSymbol> {
    let symbol: Symbol = row.symbol.parse().ok()?;
    let mut name = row.name.to_owned();
    let mut exchange = row.exchange.to_owned();
    if exchange.is_empty() {
        let market = ExchangeSymbol::parse(&symbol).ok()?;
        if let Some(future) = market.future_instrument() {
            name = future.name;
        }
        symbol.provider().clone_into(&mut exchange);
    }
    Some(PopularSymbol {
        symbol,
        name,
        kind: row.kind,
        exchange,
        code: row.code,
        keywords: row.keywords,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn every_row_is_a_symbol_the_search_can_return() {
        assert_eq!(popular().len(), ROWS.len());
        assert!((60..=100).contains(&ROWS.len()), "{}", ROWS.len());
        for p in popular() {
            let s = &p.symbol;
            assert!(!p.name.is_empty() && !p.exchange.is_empty(), "{s}");
            match p.kind {
                InstrumentKind::Futures => match ExchangeSymbol::parse(s).unwrap() {
                    // Later months need Databento.
                    ExchangeSymbol::Future { rank, .. } => assert_eq!(rank, 1, "{s}"),
                    ExchangeSymbol::Stock { .. } => panic!("{s} is a stock"),
                },
                InstrumentKind::Stock | InstrumentKind::Fund => {
                    assert!(
                        matches!(ExchangeSymbol::parse(s), Ok(ExchangeSymbol::Stock { .. })),
                        "{s}"
                    );
                    assert_eq!(p.code, s.ticker());
                }
                InstrumentKind::Crypto => {
                    assert_eq!(s.provider(), "BINANCE");
                    assert_eq!(s.ticker(), format!("{}USDT", p.code));
                }
                InstrumentKind::Index | InstrumentKind::Forex => {
                    assert_eq!(s.provider(), "YAHOO", "{s}");
                }
                other => panic!("{s}: {other:?}"),
            }
        }
    }

    #[test]
    fn symbols_and_codes_are_unique() {
        let symbols: HashSet<_> = popular().iter().map(|p| p.symbol.to_string()).collect();
        assert_eq!(symbols.len(), popular().len());
        let codes: HashSet<_> = popular().iter().map(|p| p.code).collect();
        assert_eq!(codes.len(), popular().len());
        // Compared with what is typed in capitals.
        for p in popular() {
            for word in p.keywords.iter().chain([&p.code]) {
                assert_eq!(*word, word.to_uppercase());
            }
        }
    }

    #[test]
    fn an_empty_search_shows_every_kind_of_market() {
        let first: HashSet<_> = popular()[..12]
            .iter()
            .map(|p| format!("{:?}", p.kind))
            .collect();
        for kind in ["Futures", "Stock", "Crypto", "Forex", "Fund"] {
            assert!(first.contains(kind), "{kind}");
        }
    }

    #[test]
    fn futures_are_named_like_the_search_names_them() {
        let nq = &popular()[0];
        assert_eq!(nq.symbol.to_string(), "CME:NQ1!");
        assert_eq!(nq.name, "E-mini Nasdaq-100 Futures");
        assert_eq!(nq.exchange, "CME");
        assert_eq!(
            serde_json::to_value(nq).unwrap(),
            serde_json::json!({
                "symbol": "CME:NQ1!",
                "name": "E-mini Nasdaq-100 Futures",
                "kind": "futures",
                "exchange": "CME",
                "code": "NQ",
                "keywords": ["US100", "NAS100"],
            })
        );
    }
}
