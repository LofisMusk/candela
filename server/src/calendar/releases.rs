//! The fixed list of releases the calendar shows, and how much each matters.
//!
//! Sources publish far more than traders look at (Eurostat alone has thousands
//! of entries), so only what is listed here gets in. Names are the source's,
//! compared without case and extra spaces; `importance` is our own judgement of
//! how much a release usually moves markets. The list is documented in
//! docs/api-calendar.md: change both together.

use super::{EventKind, Importance, Region, SourceId};

/// One entry of the list.
#[derive(Debug)]
pub struct Release {
    pub source: SourceId,
    /// The name in the source's own calendar.
    pub name: &'static str,
    /// Part of the event id; stays the same when the source renames a release.
    pub slug: &'static str,
    pub title: &'static str,
    pub kind: EventKind,
    pub importance: Importance,
}

use EventKind::{Policy, Release as Data};
use Importance::{High, Low, Medium};
use SourceId::{Bea, Bls, Ecb, Eurostat, Fed};

const fn entry(
    source: SourceId,
    name: &'static str,
    slug: &'static str,
    title: &'static str,
    kind: EventKind,
    importance: Importance,
) -> Release {
    Release {
        source,
        name,
        slug,
        title,
        kind,
        importance,
    }
}

#[rustfmt::skip]
pub const RELEASES: &[Release] = &[
    entry(Fed, "FOMC Meeting", "fomc-meeting", "FOMC rate decision", Policy, High),
    entry(Fed, "FOMC Press Conference", "fomc-press", "FOMC press conference", Policy, High),
    entry(Fed, "FOMC Minutes", "fomc-minutes", "FOMC minutes", Policy, Medium),
    entry(Fed, "Beige Book", "beige-book", "Beige Book", Policy, Low),
    entry(Fed, "G.17 - Industrial Production and Capacity Utilization", "g17", "Industrial production", Data, Medium),
    entry(Fed, "G.19 - Consumer Credit", "g19", "Consumer credit", Data, Low),
    entry(Fed, "H.4.1 - Factors Affecting Reserve Balances", "h41", "Fed balance sheet (H.4.1)", Data, Low),
    entry(Fed, "H.6 - Money Stock Measures", "h6", "Money stock (H.6)", Data, Low),
    entry(Fed, "Senior Loan Officer Opinion Survey on Bank Lending Practices (SLOOS)", "sloos", "Senior loan officer survey", Data, Low),
    entry(Fed, "Z.1 - Financial Accounts of the United States", "z1", "Financial accounts (Z.1)", Data, Low),

    entry(Bea, "Gross Domestic Product", "gdp", "GDP", Data, High),
    entry(Bea, "Personal Income and Outlays", "pce", "Personal income and outlays (PCE)", Data, High),
    entry(Bea, "U.S. International Trade in Goods and Services", "trade", "International trade", Data, Medium),
    entry(Bea, "Corporate Profits", "profits", "Corporate profits", Data, Low),
    entry(Bea, "U.S. International Transactions", "transactions", "International transactions", Data, Low),
    entry(Bea, "U.S. International Transactions and Investment Position", "transactions", "International transactions", Data, Low),

    entry(Bls, "Employment Situation", "employment", "Employment situation (payrolls)", Data, High),
    entry(Bls, "Consumer Price Index", "cpi", "Consumer price index (CPI)", Data, High),
    entry(Bls, "Producer Price Index", "ppi", "Producer price index (PPI)", Data, Medium),
    entry(Bls, "Job Openings and Labor Turnover Survey", "jolts", "Job openings (JOLTS)", Data, Medium),
    entry(Bls, "Employment Cost Index", "eci", "Employment cost index", Data, Medium),
    entry(Bls, "U.S. Import and Export Price Indexes", "import-prices", "Import and export prices", Data, Low),
    entry(Bls, "Productivity and Costs (P)", "productivity-p", "Productivity and costs, preliminary", Data, Low),
    entry(Bls, "Productivity and Costs (R)", "productivity-r", "Productivity and costs, revised", Data, Low),

    entry(Eurostat, "Flash estimate inflation euro area", "hicp-flash", "Inflation, flash estimate (HICP)", Data, High),
    entry(Eurostat, "Preliminary flash estimate GDP - EU and euro area", "gdp-preliminary", "GDP, preliminary flash estimate", Data, High),
    entry(Eurostat, "Inflation (HICP)", "hicp", "Inflation (HICP)", Data, Medium),
    entry(Eurostat, "Flash estimate GDP and employment - EU and euro area", "gdp-flash", "GDP and employment, flash estimate", Data, Medium),
    entry(Eurostat, "Unemployment", "unemployment", "Unemployment", Data, Medium),
    entry(Eurostat, "Industrial production", "industrial-production", "Industrial production", Data, Medium),
    entry(Eurostat, "Retail trade", "retail-trade", "Retail trade", Data, Medium),
    entry(Eurostat, "GDP main aggregates and employment", "gdp", "GDP main aggregates and employment", Data, Low),
    entry(Eurostat, "Industrial producer prices, domestic market", "producer-prices", "Industrial producer prices", Data, Low),
    entry(Eurostat, "International trade in goods", "trade", "International trade in goods", Data, Low),
    entry(Eurostat, "Labour cost index", "labour-cost", "Labour cost index", Data, Low),
    entry(Eurostat, "Production in construction", "construction", "Production in construction", Data, Low),
    entry(Eurostat, "Services production", "services", "Services production", Data, Low),

    entry(Ecb, "Monetary policy meeting", "policy-meeting", "ECB rate decision", Policy, High),
];

/// Looks a release up by the source's name for it.
pub fn find(source: SourceId, name: &str) -> Option<&'static Release> {
    RELEASES
        .iter()
        .find(|r| r.source == source && same_name(r.name, name))
}

/// Equal without case and runs of (also non-breaking) spaces.
fn same_name(a: &str, b: &str) -> bool {
    let lower = |c: char| c.to_lowercase();
    a.split_whitespace()
        .flat_map(|w| w.chars().flat_map(lower).chain([' ']))
        .eq(b
            .split_whitespace()
            .flat_map(|w| w.chars().flat_map(lower).chain([' '])))
}

impl SourceId {
    pub const ALL: [Self; 5] = [Bls, Bea, Fed, Eurostat, Ecb];

    pub fn as_str(self) -> &'static str {
        match self {
            Fed => "fed",
            Bea => "bea",
            Bls => "bls",
            Eurostat => "eurostat",
            Ecb => "ecb",
        }
    }

    /// The name to cite; their terms ask for it (docs/data-providers.md).
    pub fn name(self) -> &'static str {
        match self {
            Fed => "Board of Governors of the Federal Reserve System",
            Bea => "U.S. Bureau of Economic Analysis",
            Bls => "U.S. Bureau of Labor Statistics",
            Eurostat => "Eurostat",
            Ecb => "European Central Bank",
        }
    }

    /// The source's own calendar, for people.
    pub fn page(self) -> &'static str {
        match self {
            Fed => "https://www.federalreserve.gov/newsevents/calendar.htm",
            Bea => "https://www.bea.gov/news/schedule",
            Bls => "https://www.bls.gov/schedule/",
            Eurostat => "https://ec.europa.eu/eurostat/news/release-calendar",
            Ecb => "https://www.ecb.europa.eu/press/calendars/mgcgc/html/index.en.html",
        }
    }

    pub fn region(self) -> Region {
        match self {
            Fed | Bea | Bls => Region::Us,
            Eurostat | Ecb => Region::Eu,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_match_without_case_and_odd_spaces() {
        let hit = find(Eurostat, " industrial\u{a0}Production ").map(|r| r.slug);
        assert_eq!(hit, Some("industrial-production"));
        assert!(find(Bea, "Industrial production").is_none());
        assert!(find(Eurostat, "Industrial production (volume) index overview").is_none());
        assert!(find(Eurostat, "Industrialproduction").is_none());
    }

    #[test]
    fn slugs_are_unique_unless_the_source_renamed_the_release() {
        for (i, a) in RELEASES.iter().enumerate() {
            for b in &RELEASES[i + 1..] {
                let same_slug = a.source == b.source && a.slug == b.slug;
                assert!(!same_slug || a.title == b.title, "{} / {}", a.name, b.name);
            }
        }
    }
}
