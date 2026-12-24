//! Addresses of logos at Elbstream (<https://elbstream.com/logos>), which the
//! user's browser loads itself.
//!
//! Their free plan allows no proxy and no cache of ours, so the server never
//! contacts Elbstream: it only says which picture belongs to a symbol. A wrong
//! logo is worse than a letter, and Elbstream guesses the market of a bare
//! ticker (`SAN` is Sanofi in Paris, `MC` is LVMH). So a US ticker is named
//! only with its exchange, a foreign one only with its suffix, and whatever is
//! not certain has no address.

use candela_market::{
    databento::catalog::Ticker,
    exchange::{ExchangeSymbol, canonical_exchange},
};
use candela_model::Symbol;

use super::asset::{Asset, FIAT};

/// Where the pictures are. The CSP of the web app allows this origin.
pub const ORIGIN: &str = "https://api.elbstream.com";

/// Without a size some answers are over a megabyte.
const FORMAT: &str = "format=webp&size=128";

/// Futures whose underlying is one commodity or currency, by root. Micro
/// contracts have roots of their own. Yahoo writes the root of ICE and NYMEX
/// softs the same way. Not here: coins ([`Asset`]), indices and rates (the web
/// app draws their badges), and grains, which keep the letter.
const FUTURES: &[(&str, &str)] = &[
    ("GC", "commodity/gold"),
    ("MGC", "commodity/gold"),
    ("SI", "commodity/silver"),
    ("SIL", "commodity/silver"),
    ("HG", "commodity/copper"),
    ("PL", "commodity/platinum"),
    ("PA", "commodity/palladium"),
    ("CL", "commodity/oil"),
    ("MCL", "commodity/oil"),
    ("BZ", "commodity/oil"),
    ("NG", "commodity/natural_gas"),
    ("RB", "commodity/gasoline"),
    ("HO", "commodity/diesel"),
    ("KC", "commodity/coffee"),
    ("CC", "commodity/cocoa"),
    ("CT", "commodity/cotton"),
    ("SB", "commodity/sugar"),
    ("6E", "currency/EUR"),
    ("6J", "currency/JPY"),
    ("6B", "currency/GBP"),
    ("6A", "currency/AUD"),
    ("6C", "currency/CAD"),
    ("6S", "currency/CHF"),
];

/// The address of the logo of `symbol`, if it is certain which one that is.
/// It may still not exist there (`404`).
///
/// `exchange` is where the instrument is listed, as its provider names it. US
/// stocks of a provider (`YAHOO:AAPL`) need it; `NASDAQ:AAPL` says it itself.
pub fn url(symbol: &Symbol, exchange: Option<&str>) -> Option<String> {
    let path = future(symbol)
        .or_else(|| currency_pair(symbol))
        .or_else(|| stock(symbol, exchange))?;
    let separator = if path.contains('?') { '&' } else { '?' };
    Some(format!("{ORIGIN}/logos/{path}{separator}{FORMAT}"))
}

fn future(symbol: &Symbol) -> Option<String> {
    let root = match symbol.provider() {
        "YAHOO" => symbol.ticker().strip_suffix("=F")?,
        "DATABENTO" => match Ticker::parse(symbol.ticker()).ok()? {
            Ticker::Future { product, .. } => product.root,
            Ticker::Equity(_) => return None,
        },
        _ => match ExchangeSymbol::parse(symbol).ok()? {
            ExchangeSymbol::Future { product, .. } => product.root,
            ExchangeSymbol::Stock { .. } => return None,
        },
    };
    let (_, path) = FUTURES.iter().find(|(r, _)| *r == root)?;
    Some((*path).to_owned())
}

/// Yahoo's `EURUSD=X`, and `JPY=X`, which is short for `USDJPY=X`.
fn currency_pair(symbol: &Symbol) -> Option<String> {
    if symbol.provider() != "YAHOO" {
        return None;
    }
    let pair = symbol.ticker().strip_suffix("=X")?;
    let (base, quote) = match pair.len() {
        3 => ("USD", pair),
        6 => pair.split_at_checked(3)?,
        _ => return None,
    };
    (base != quote && FIAT.contains(&base) && FIAT.contains(&quote))
        .then(|| format!("currency-pair/{base}/{quote}"))
}

fn stock(symbol: &Symbol, exchange: Option<&str>) -> Option<String> {
    let asset = Asset::of(symbol)?;
    let Asset::Stock(ticker) = &asset else {
        return None; // coins come from this server
    };
    if ticker.contains('.') && asset.share_class().is_none() {
        return Some(format!("symbol/{ticker}"));
    }
    let listed = match ExchangeSymbol::parse(symbol) {
        Ok(ExchangeSymbol::Stock { exchange, .. }) => exchange,
        _ => canonical_exchange(exchange?)?,
    };
    // With an exchange only the dash finds share classes.
    Some(format!(
        "symbol/{}?exchange={listed}",
        ticker.replace('.', "-")
    ))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// The path of the address, without the fixed parts.
    fn path(symbol: &str, exchange: Option<&str>) -> Option<String> {
        let url = url(&symbol.parse().unwrap(), exchange)?;
        let rest = url
            .strip_prefix("https://api.elbstream.com/logos/")
            .unwrap();
        let rest = rest.strip_suffix("format=webp&size=128").unwrap();
        Some(rest[..rest.len() - 1].to_owned())
    }

    #[test]
    fn us_stocks_are_named_with_their_exchange() {
        for (symbol, exchange, want) in [
            ("NASDAQ:AAPL", None, "symbol/AAPL?exchange=NASDAQ"),
            ("NYSE:SAN", None, "symbol/SAN?exchange=NYSE"),
            ("ARCA:SPY", None, "symbol/SPY?exchange=ARCA"),
            ("NYSE:BRK.B", None, "symbol/BRK-B?exchange=NYSE"),
            // The symbol's own exchange counts, not what the client says.
            ("NYSE:MC", Some("PAR"), "symbol/MC?exchange=NYSE"),
            (
                "YAHOO:AAPL",
                Some("NasdaqGS"),
                "symbol/AAPL?exchange=NASDAQ",
            ),
            ("YAHOO:BRK-B", Some("NYQ"), "symbol/BRK-B?exchange=NYSE"),
            ("ALPACA:SPY", Some("ARCA"), "symbol/SPY?exchange=ARCA"),
        ] {
            assert_eq!(path(symbol, exchange).as_deref(), Some(want), "{symbol}");
        }
    }

    /// `SAN` alone would be Sanofi.
    #[test]
    fn us_stocks_without_a_known_exchange_keep_the_letter() {
        for exchange in [
            None,
            Some(""),
            Some("US"),
            Some("OTC"),
            Some("PNK"),
            Some("PAR"),
        ] {
            for symbol in ["YAHOO:SAN", "ALPACA:SAN", "DATABENTO:SAN", "YAHOO:BRK-B"] {
                assert_eq!(path(symbol, exchange), None, "{symbol} {exchange:?}");
            }
        }
    }

    #[test]
    fn foreign_stocks_are_named_with_their_suffix() {
        for ticker in [
            "SAP.DE",
            "SAN.PA",
            "SAN.MC",
            "PKN.WA",
            "7203.T",
            "VOLV-B.ST",
        ] {
            let want = Some(format!("symbol/{ticker}"));
            assert_eq!(path(&format!("YAHOO:{ticker}"), None), want);
            assert_eq!(path(&format!("YAHOO:{ticker}"), Some("NYQ")), want);
        }
    }

    #[test]
    fn futures_show_their_commodity_or_currency() {
        for (symbol, want) in [
            ("COMEX:GC1!", "commodity/gold"),
            ("COMEX:MGC2!", "commodity/gold"),
            ("YAHOO:GC=F", "commodity/gold"),
            ("DATABENTO:GC.c.0", "commodity/gold"),
            ("DATABENTO:CLZ6", "commodity/oil"),
            ("NYMEX:NG1!", "commodity/natural_gas"),
            ("YAHOO:KC=F", "commodity/coffee"),
            ("CME:6E1!", "currency/EUR"),
        ] {
            assert_eq!(path(symbol, None).as_deref(), Some(want), "{symbol}");
        }
    }

    #[test]
    fn currency_pairs() {
        let pair = |s| path(s, None);
        assert_eq!(
            pair("YAHOO:EURUSD=X").as_deref(),
            Some("currency-pair/EUR/USD")
        );
        assert_eq!(
            pair("YAHOO:JPY=X").as_deref(),
            Some("currency-pair/USD/JPY")
        );
        for symbol in [
            "YAHOO:USD=X",
            "YAHOO:EURXXX=X",
            "YAHOO:EUR/USD=X",
            "YAHOO:\u{20ac}\u{20ac}=X",
        ] {
            assert_eq!(pair(symbol), None, "{symbol}");
        }
    }

    #[test]
    fn the_rest_keeps_the_letter() {
        for symbol in [
            // Coins have logos of their own on this server.
            "BINANCE:BTCUSDT",
            "YAHOO:BTC-USD",
            "COINBASE:EUR-USD",
            // Index, rate, grain and coin futures, indices: not from Elbstream.
            "CME:ES1!",
            "CME:NQ1!",
            "CBOT:ZN1!",
            "CBOT:ZC1!",
            "CME:BTC1!",
            "YAHOO:NQ=F",
            "YAHOO:^GSPC",
            "YAHOO:DX-Y.NYB",
            "YAHOO:GCZ26.CMX",
            // Not on that exchange, or not a ticker.
            "CME:GC1!",
            "NYSE:../X",
            "YAHOO:A&B",
            "FOREX:EURUSD",
        ] {
            assert_eq!(path(symbol, Some("NYSE")), None, "{symbol}");
        }
    }
}
