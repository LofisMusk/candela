//! Databento tickers: which dataset and symbology a ticker uses, its
//! instrument metadata and which free provider shows it live.
//!
//! Tickers (after `DATABENTO:`):
//! - CME futures, continuous: `ES.c.0` (calendar: nearest expiry first),
//!   `ES.v.0` (highest volume), `ES.n.0` (highest open interest); the last
//!   number is the rank (0 = front, 1 = second, …).
//! - CME futures, one contract: `ESZ6` (Databento's raw symbol, one-digit year).
//! - US stocks and ETFs: the ticker as Nasdaq writes it (`AAPL`, `BRK.B`).
//!
//! Metadata comes from a static table, so resolving a symbol costs nothing.

use std::fmt;

use candela_model::{Instrument, InstrumentKind, Symbol};

use crate::{Error, Result};

/// Provider id used as the symbol prefix.
pub const DATABENTO: &str = "DATABENTO";

/// The CME Globex dataset (every CME Group futures contract since 2010).
pub const CME_DATASET: &str = "GLBX.MDP3";

/// Default US equities dataset (see `docs/data-providers.md`).
pub const DEFAULT_EQUITY_DATASET: &str = "EQUS.MINI";

/// Databento symbology type of a request (`stype_in`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SType {
    /// Publisher symbol (`ESZ6`, `AAPL`).
    RawSymbol,
    /// Databento continuous contract (`ES.c.0`).
    Continuous,
}

impl SType {
    /// The API value.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::RawSymbol => "raw_symbol",
            Self::Continuous => "continuous",
        }
    }
}

/// How a continuous contract picks its instrument.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Roll {
    /// `c`: by expiration.
    Calendar,
    /// `v`: by volume.
    Volume,
    /// `n`: by open interest.
    OpenInterest,
}

impl Roll {
    fn code(self) -> char {
        match self {
            Self::Calendar => 'c',
            Self::Volume => 'v',
            Self::OpenInterest => 'n',
        }
    }

    fn describe(self) -> &'static str {
        match self {
            Self::Calendar => "by expiry",
            Self::Volume => "by volume",
            Self::OpenInterest => "by open interest",
        }
    }
}

/// What a futures ticker names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Contract {
    /// A continuous series of rank `rank` (0 = front).
    Continuous {
        /// Roll rule.
        roll: Roll,
        /// 0 = front month.
        rank: u8,
    },
    /// One expiry: month code (`F`…`Z`) and the last digit of the year.
    Outright {
        /// CME month code.
        month: char,
        /// Last digit of the year, as Databento writes it.
        year_digit: u8,
    },
}

/// A parsed Databento ticker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ticker {
    /// A CME Group future.
    Future {
        /// Product row from the catalog.
        product: &'static Product,
        /// Which contract.
        contract: Contract,
    },
    /// A US stock or ETF.
    Equity(String),
}

/// Trading hours family of a product.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hours {
    /// Globex 17:00–16:00 CT, Sunday evening to Friday.
    Globex,
    /// CBOT grains: 19:00–07:45 and 08:30–13:20 CT.
    Grains,
}

/// One CME Group product.
#[derive(Debug)]
pub struct Product {
    /// Globex root, e.g. `ES`.
    pub root: &'static str,
    /// Name shown to users.
    pub name: &'static str,
    /// Exchange shown to users (`CME`, `CBOT`, `NYMEX`, `COMEX`).
    pub exchange: &'static str,
    /// Yahoo's exchange suffix for single contracts (`ESZ26.CME`).
    yahoo_exchange: &'static str,
    /// Minimum price increment, in Databento's price units.
    pub tick_size: f64,
    /// Trading hours.
    pub hours: Hours,
}

impl PartialEq for Product {
    fn eq(&self, other: &Self) -> bool {
        self.root == other.root
    }
}

impl Eq for Product {}

macro_rules! product {
    ($root:literal, $name:literal, $ex:literal, $yx:literal, $tick:expr, $hours:ident) => {
        Product {
            root: $root,
            name: $name,
            exchange: $ex,
            yahoo_exchange: $yx,
            tick_size: $tick,
            hours: Hours::$hours,
        }
    };
}

/// CME Group futures Candela knows. Other roots are refused (no metadata).
pub static PRODUCTS: &[Product] = &[
    product!("ES", "E-mini S&P 500", "CME", "CME", 0.25, Globex),
    product!("MES", "Micro E-mini S&P 500", "CME", "CME", 0.25, Globex),
    product!("NQ", "E-mini Nasdaq-100", "CME", "CME", 0.25, Globex),
    product!("MNQ", "Micro E-mini Nasdaq-100", "CME", "CME", 0.25, Globex),
    product!("RTY", "E-mini Russell 2000", "CME", "CME", 0.1, Globex),
    product!(
        "M2K",
        "Micro E-mini Russell 2000",
        "CME",
        "CME",
        0.1,
        Globex
    ),
    product!("YM", "E-mini Dow ($5)", "CBOT", "CBT", 1.0, Globex),
    product!("MYM", "Micro E-mini Dow", "CBOT", "CBT", 1.0, Globex),
    product!("CL", "Crude Oil (WTI)", "NYMEX", "NYM", 0.01, Globex),
    product!("MCL", "Micro WTI Crude Oil", "NYMEX", "NYM", 0.01, Globex),
    product!("NG", "Henry Hub Natural Gas", "NYMEX", "NYM", 0.001, Globex),
    product!("RB", "RBOB Gasoline", "NYMEX", "NYM", 0.0001, Globex),
    product!(
        "HO",
        "NY Harbor ULSD (Heating Oil)",
        "NYMEX",
        "NYM",
        0.0001,
        Globex
    ),
    product!("GC", "Gold", "COMEX", "CMX", 0.1, Globex),
    product!("MGC", "Micro Gold", "COMEX", "CMX", 0.1, Globex),
    product!("SI", "Silver", "COMEX", "CMX", 0.005, Globex),
    product!("HG", "Copper", "COMEX", "CMX", 0.0005, Globex),
    product!("PL", "Platinum", "NYMEX", "NYM", 0.1, Globex),
    product!("ZT", "2-Year T-Note", "CBOT", "CBT", 0.001_953_125, Globex),
    product!("ZF", "5-Year T-Note", "CBOT", "CBT", 0.003_906_25, Globex),
    product!("ZN", "10-Year T-Note", "CBOT", "CBT", 0.015_625, Globex),
    product!(
        "TN",
        "Ultra 10-Year T-Note",
        "CBOT",
        "CBT",
        0.015_625,
        Globex
    ),
    product!("ZB", "U.S. Treasury Bond", "CBOT", "CBT", 0.031_25, Globex),
    product!(
        "UB",
        "Ultra U.S. Treasury Bond",
        "CBOT",
        "CBT",
        0.031_25,
        Globex
    ),
    product!("ZC", "Corn", "CBOT", "CBT", 0.25, Grains),
    product!("ZS", "Soybeans", "CBOT", "CBT", 0.25, Grains),
    product!("ZW", "Chicago SRW Wheat", "CBOT", "CBT", 0.25, Grains),
    product!("ZL", "Soybean Oil", "CBOT", "CBT", 0.01, Grains),
    product!("ZM", "Soybean Meal", "CBOT", "CBT", 0.1, Grains),
    product!("6E", "Euro FX", "CME", "CME", 0.000_05, Globex),
    product!("6J", "Japanese Yen", "CME", "CME", 0.000_000_5, Globex),
    product!("6B", "British Pound", "CME", "CME", 0.0001, Globex),
    product!("6A", "Australian Dollar", "CME", "CME", 0.000_05, Globex),
    product!("6C", "Canadian Dollar", "CME", "CME", 0.000_05, Globex),
    product!("6S", "Swiss Franc", "CME", "CME", 0.000_05, Globex),
    product!("BTC", "Bitcoin (CME)", "CME", "CME", 5.0, Globex),
    product!("MBT", "Micro Bitcoin (CME)", "CME", "CME", 5.0, Globex),
    product!("ETH", "Ether (CME)", "CME", "CME", 0.5, Globex),
];

const MONTH_CODES: &str = "FGHJKMNQUVXZ";
const MONTH_NAMES: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// The catalog entry of a Globex root (`ES`).
pub fn product(root: &str) -> Option<&'static Product> {
    PRODUCTS.iter().find(|p| p.root == root)
}

impl Ticker {
    /// Parses a ticker (without the `DATABENTO:` prefix).
    pub fn parse(raw: &str) -> Result<Self> {
        let s = raw.trim();
        let not_found = || Error::NotFound(s.to_owned());
        // Continuous: ROOT.{c,v,n}.RANK
        let parts: Vec<&str> = s.split('.').collect();
        if let [root, rule, rank] = parts[..] {
            let product = product(root).ok_or_else(not_found)?;
            let roll = match rule {
                "c" => Roll::Calendar,
                "v" => Roll::Volume,
                "n" => Roll::OpenInterest,
                _ => return Err(not_found()),
            };
            let rank: u8 = rank.parse().map_err(|_| not_found())?;
            if rank > 9 {
                return Err(not_found());
            }
            return Ok(Self::Future {
                product,
                contract: Contract::Continuous { roll, rank },
            });
        }
        // Outright: ROOT + month code + year digit, e.g. ESZ6, 6EH7.
        if s.len() >= 3 && s.is_ascii() {
            let (head, tail) = s.split_at(s.len() - 2);
            let mut chars = tail.chars();
            if let (Some(month), Some(year)) = (chars.next(), chars.next())
                && MONTH_CODES.contains(month)
                && let Some(year_digit) = year.to_digit(10)
                && let Some(product) = product(head)
            {
                return Ok(Self::Future {
                    product,
                    contract: Contract::Outright {
                        month,
                        year_digit: year_digit as u8,
                    },
                });
            }
        }
        if is_equity_ticker(s) {
            return Ok(Self::Equity(s.to_owned()));
        }
        Err(not_found())
    }

    /// The Databento dataset this ticker is requested from.
    pub fn dataset<'a>(&self, equity_dataset: &'a str) -> &'a str {
        match self {
            Self::Future { .. } => CME_DATASET,
            Self::Equity(_) => equity_dataset,
        }
    }

    /// The symbology of the ticker.
    pub fn stype_in(&self) -> SType {
        match self {
            Self::Future {
                contract: Contract::Continuous { .. },
                ..
            } => SType::Continuous,
            _ => SType::RawSymbol,
        }
    }

    /// Instrument metadata. US equities use the regular session; extended
    /// hours are dropped like for every other stock provider.
    pub fn instrument(&self) -> Instrument {
        let symbol = self.symbol();
        match self {
            Self::Future { product, contract } => Instrument {
                symbol,
                name: match contract {
                    Contract::Continuous { roll, rank } => format!(
                        "{} (continuous{}, {})",
                        product.name,
                        match rank {
                            0 => String::new(),
                            n => format!(" #{}", n + 1),
                        },
                        roll.describe()
                    ),
                    Contract::Outright { month, year_digit } => {
                        let idx = MONTH_CODES.find(*month).unwrap_or(0);
                        format!("{} {} '{year_digit}", product.name, MONTH_NAMES[idx])
                    }
                },
                kind: InstrumentKind::Futures,
                exchange: product.exchange.to_owned(),
                currency: "USD".into(),
                base_currency: None,
                tick_size: product.tick_size,
                timezone: tz("America/Chicago"),
                session: session(match product.hours {
                    Hours::Globex => "1700-1600:23456",
                    Hours::Grains => "1900-0745:23456,0830-1320:23456",
                }),
            },
            Self::Equity(t) => Instrument {
                symbol,
                name: t.clone(),
                kind: InstrumentKind::Stock,
                exchange: "US".into(),
                currency: "USD".into(),
                base_currency: None,
                tick_size: 0.01,
                timezone: tz("America/New_York"),
                session: session("0930-1600:23456"),
            },
        }
    }

    /// `DATABENTO:<ticker>`.
    #[allow(clippy::expect_used)]
    pub fn symbol(&self) -> Symbol {
        // Invariant: tickers built by `parse` are never empty and contain no `:`.
        Symbol::new(DATABENTO, &self.to_string()).expect("Databento tickers are valid symbols")
    }

    /// The Yahoo ticker that shows the same market live (delayed), used for
    /// the most recent bars and real-time updates. `year` is the current year,
    /// to expand the one-digit year of outrights.
    pub fn yahoo_ticker(&self, year: i32) -> Option<String> {
        match self {
            Self::Future {
                product,
                contract: Contract::Continuous { rank: 0, .. },
            } => Some(format!("{}=F", product.root)),
            Self::Future {
                product,
                contract: Contract::Outright { month, year_digit },
            } => {
                let full = expand_year(year, *year_digit);
                Some(format!(
                    "{}{month}{:02}.{}",
                    product.root,
                    full.rem_euclid(100),
                    product.yahoo_exchange
                ))
            }
            Self::Future { .. } => None,
            Self::Equity(t) => Some(t.replace('.', "-")),
        }
    }

    /// The stock ticker, for equities (Alpaca writes share classes like Nasdaq).
    pub fn equity(&self) -> Option<&str> {
        match self {
            Self::Equity(t) => Some(t),
            Self::Future { .. } => None,
        }
    }
}

impl fmt::Display for Ticker {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Future {
                product,
                contract: Contract::Continuous { roll, rank },
            } => write!(f, "{}.{}.{rank}", product.root, roll.code()),
            Self::Future {
                product,
                contract: Contract::Outright { month, year_digit },
            } => write!(f, "{}{month}{year_digit}", product.root),
            Self::Equity(t) => f.write_str(t),
        }
    }
}

/// The year in `[year - 2, year + 7]` ending in `digit`: contracts are listed
/// up to a few years ahead, and older ones are rarely charted.
fn expand_year(year: i32, digit: u8) -> i32 {
    let base = year - 2;
    let d = i32::from(digit);
    base + (d - base.rem_euclid(10)).rem_euclid(10)
}

/// `AAPL`, `BRK.B`: 1–5 letters, optionally `.` and a share class.
pub(crate) fn is_equity_ticker(s: &str) -> bool {
    let (head, class) = match s.split_once('.') {
        Some((h, c)) => (h, Some(c)),
        None => (s, None),
    };
    let letters = |x: &str, max: usize| {
        !x.is_empty() && x.len() <= max && x.bytes().all(|b| b.is_ascii_uppercase())
    };
    letters(head, 5) && class.is_none_or(|c| letters(c, 2))
}

fn tz(name: &str) -> candela_model::Timezone {
    // Static, valid IANA names.
    name.parse()
        .unwrap_or_else(|_| candela_model::Timezone::default())
}

fn session(s: &str) -> candela_model::Session {
    s.parse()
        .unwrap_or_else(|_| candela_model::Session::always())
}

/// Catalog search: continuous front contracts (calendar and volume roll) for
/// matching futures roots or names, an outright when the query is one, and a
/// stock ticker when the query looks like one (validated by the caller).
pub fn search(query: &str) -> Vec<Ticker> {
    let q = query.trim();
    let upper = q.to_ascii_uppercase();
    let mut out = Vec::new();
    if upper.is_empty() {
        return out;
    }
    if let Ok(t @ Ticker::Future { .. }) = Ticker::parse(q) {
        out.push(t);
    }
    let lower = q.to_ascii_lowercase();
    let mut matches: Vec<(u8, &'static Product)> = PRODUCTS
        .iter()
        .filter_map(|p| {
            let rank = if p.root == upper {
                0
            } else if p.root.starts_with(&upper) {
                1
            } else if p.name.to_ascii_lowercase().contains(&lower) {
                2
            } else {
                return None;
            };
            Some((rank, p))
        })
        .collect();
    matches.sort_by_key(|(rank, p)| (*rank, p.root));
    for (_, product) in matches {
        for roll in [Roll::Calendar, Roll::Volume] {
            let t = Ticker::Future {
                product,
                contract: Contract::Continuous { roll, rank: 0 },
            };
            if !out.contains(&t) {
                out.push(t);
            }
        }
    }
    if out.is_empty() && is_equity_ticker(&upper) {
        out.push(Ticker::Equity(upper));
    }
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn parses_continuous_outright_and_equity() {
        let es = Ticker::parse("ES.c.0").unwrap();
        assert_eq!(es.stype_in(), SType::Continuous);
        assert_eq!(es.dataset("EQUS.MINI"), CME_DATASET);
        assert_eq!(es.to_string(), "ES.c.0");
        assert_eq!(es.yahoo_ticker(2026).as_deref(), Some("ES=F"));
        assert_eq!(Ticker::parse("NQ.v.1").unwrap().yahoo_ticker(2026), None);

        let z = Ticker::parse("ESZ6").unwrap();
        assert_eq!(z.stype_in(), SType::RawSymbol);
        assert_eq!(z.yahoo_ticker(2026).as_deref(), Some("ESZ26.CME"));
        assert_eq!(z.instrument().name, "E-mini S&P 500 Dec '6");
        let g = Ticker::parse("GCG7").unwrap();
        assert_eq!(g.yahoo_ticker(2026).as_deref(), Some("GCG27.CMX"));
        let e = Ticker::parse("6EH5").unwrap();
        assert_eq!(e.yahoo_ticker(2026).as_deref(), Some("6EH25.CME"));

        let brk = Ticker::parse("BRK.B").unwrap();
        assert_eq!(brk.dataset("EQUS.MINI"), "EQUS.MINI");
        assert_eq!(brk.yahoo_ticker(2026).as_deref(), Some("BRK-B"));
        assert_eq!(brk.instrument().session.to_string(), "0930-1600:23456");

        assert!(Ticker::parse("XX.c.0").is_err());
        assert!(Ticker::parse("ES.x.0").is_err());
        assert!(Ticker::parse("aapl").is_err());
        assert!(Ticker::parse("TOOLONG").is_err());
    }

    #[test]
    fn futures_metadata() {
        let zc = Ticker::parse("ZC.v.0").unwrap().instrument();
        assert_eq!(zc.session.to_string(), "1900-0745:23456,0830-1320:23456");
        assert_eq!(zc.timezone.name(), "America/Chicago");
        assert_eq!(zc.name, "Corn (continuous, by volume)");
        let es = Ticker::parse("ES.c.1").unwrap().instrument();
        assert_eq!(es.symbol.to_string(), "DATABENTO:ES.c.1");
        assert_eq!(es.name, "E-mini S&P 500 (continuous #2, by expiry)");
        assert_eq!(es.tick_size, 0.25);
    }

    #[test]
    fn years_expand_around_now() {
        assert_eq!(expand_year(2026, 6), 2026);
        assert_eq!(expand_year(2026, 4), 2024);
        assert_eq!(expand_year(2026, 3), 2033);
        assert_eq!(expand_year(2026, 9), 2029);
    }

    #[test]
    fn search_ranks_roots_then_names() {
        let hits: Vec<String> = search("es").iter().map(ToString::to_string).collect();
        assert_eq!(hits[..2], ["ES.c.0", "ES.v.0"]);
        let gold: Vec<String> = search("gold").iter().map(ToString::to_string).collect();
        assert_eq!(gold, ["GC.c.0", "GC.v.0", "MGC.c.0", "MGC.v.0"]);
        let z: Vec<String> = search("ESZ6").iter().map(ToString::to_string).collect();
        assert_eq!(z, ["ESZ6"]);
        let stock: Vec<String> = search("msft").iter().map(ToString::to_string).collect();
        assert_eq!(stock, ["MSFT"]);
        assert!(search("  ").is_empty());
    }
}
