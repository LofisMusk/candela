//! Watchlist files: symbols separated by commas or line breaks, with
//! `###Section` headers.

use serde::Serialize;
use utoipa::ToSchema;

use super::{SkippedLine, shown, symbols};
use crate::error::{ApiError, ApiResult, FieldError};

/// Largest accepted file.
pub const MAX_BYTES: usize = 1024 * 1024;
/// Most entries read from one file.
pub const MAX_ENTRIES: usize = 2_000;
const MAX_SECTION_CHARS: usize = 60;

/// What a watchlist file holds. Nothing is stored: the client changes the
/// watchlist.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct WatchlistImport {
    /// Entries in file order, sections included.
    pub entries: Vec<WatchlistEntry>,
    /// Entries without a counterpart here.
    pub skipped: Vec<SkippedLine>,
    /// Entries that name a symbol the file already had.
    pub duplicates: u32,
}

/// One entry of a watchlist.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum WatchlistEntry {
    /// A header; the symbols after it belong to it.
    Section { title: String },
    Symbol {
        /// 1-based line in the file.
        line: u32,
        /// As written in the file.
        #[schema(example = "COINBASE:BTCUSD")]
        source: String,
        /// The symbol to add.
        #[schema(example = "YAHOO:BTC-USD")]
        symbol: String,
        /// Another source of the same pair, not the venue in the file.
        substitute: bool,
    },
}

/// Reads a watchlist file.
pub fn parse(content: &str, databento: bool) -> ApiResult<WatchlistImport> {
    if content.len() > MAX_BYTES {
        return Err(ApiError::TooLarge("at most 1 MiB".into()));
    }
    let content = content.trim_start_matches('\u{feff}');
    let mut out = WatchlistImport {
        entries: Vec::new(),
        skipped: Vec::new(),
        duplicates: 0,
    };
    let mut seen = std::collections::HashSet::new();
    let mut count = 0;
    for (line, text) in (1..).zip(content.lines()) {
        for item in text.split([',', ';', '\t']) {
            let item = item.trim().trim_matches('"').trim();
            if item.is_empty() {
                continue;
            }
            count += 1;
            if count > MAX_ENTRIES {
                return Err(invalid("content", "at most 2,000 entries per file"));
            }
            if let Some(title) = item.strip_prefix("###") {
                let title: String = title
                    .chars()
                    .filter(|c| !c.is_control())
                    .take(MAX_SECTION_CHARS)
                    .collect();
                let title = title.trim().to_owned();
                if !title.is_empty() {
                    out.entries.push(WatchlistEntry::Section { title });
                }
                continue;
            }
            match symbols::map(item, databento) {
                Ok(mapped) => {
                    let symbol = mapped.symbol.to_string();
                    if seen.insert(symbol.clone()) {
                        out.entries.push(WatchlistEntry::Symbol {
                            line,
                            source: item.to_ascii_uppercase(),
                            symbol,
                            substitute: mapped.substitute,
                        });
                    } else {
                        out.duplicates += 1;
                    }
                }
                Err(reason) => out.skipped.push(SkippedLine {
                    line,
                    text: shown(item),
                    reason,
                }),
            }
        }
    }
    Ok(out)
}

fn invalid(field: &'static str, message: &str) -> ApiError {
    ApiError::Validation(vec![FieldError {
        field,
        message: message.into(),
    }])
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn list(content: &str) -> (Vec<String>, WatchlistImport) {
        let out = parse(content, false).unwrap();
        let items = out
            .entries
            .iter()
            .map(|e| match e {
                WatchlistEntry::Section { title } => format!("###{title}"),
                WatchlistEntry::Symbol { symbol, .. } => symbol.clone(),
            })
            .collect();
        (items, out)
    }

    #[test]
    fn sections_symbols_and_reasons() {
        let (items, out) = list(
            "\u{feff}###Indices,SP:SPX,CME_MINI:NQ1!,###Crypto & co,BINANCE:BTCUSDT,\
             CRYPTOCAP:TOTAL,BINANCE:BTCUSDT\r\nNASDAQ:AAPL\r\n\r\nCOINBASE:BTCUSD, hello\r\n###\r\n",
        );
        assert_eq!(
            items,
            [
                "###Indices",
                "YAHOO:^GSPC",
                "CME:NQ1!",
                "###Crypto & co",
                "BINANCE:BTCUSDT",
                "NASDAQ:AAPL",
                "YAHOO:BTC-USD",
            ]
        );
        assert_eq!(out.duplicates, 1);
        let skipped: Vec<_> = out
            .skipped
            .iter()
            .map(|s| (s.line, s.text.as_str()))
            .collect();
        assert_eq!(skipped, [(1, "CRYPTOCAP:TOTAL"), (4, "hello")]);
        assert!(matches!(
            out.entries.last(),
            Some(WatchlistEntry::Symbol { line: 4, substitute: true, source, .. })
                if source == "COINBASE:BTCUSD"
        ));
    }

    #[test]
    fn empty_and_oversized_files() {
        assert_eq!(list("").0, Vec::<String>::new());
        assert_eq!(list("\n , ,\n").0, Vec::<String>::new());
        assert!(parse(&"NASDAQ:AAPL,".repeat(MAX_ENTRIES), false).is_ok());
        assert!(parse(&"NASDAQ:AAPL,".repeat(MAX_ENTRIES + 1), false).is_err());
        assert!(matches!(
            parse(&"x".repeat(MAX_BYTES + 1), false),
            Err(ApiError::TooLarge(_))
        ));
    }

    #[test]
    fn hostile_text_is_only_text() {
        let (items, out) = list("<script>alert(1)</script>\n###<b>\u{7}x</b>\n\u{0}\n=cmd|'/c'!A1");
        assert_eq!(items, ["###<b>x</b>"]);
        assert_eq!(out.skipped.len(), 3);
        assert!(!out.skipped.iter().any(|s| s.text.contains('\u{0}')));
    }
}
