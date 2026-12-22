//! Bringing in a trading history from another platform's order export.
//!
//! Two steps, both pure:
//!
//! 1. [`parse_order_history`] reads a CSV file. Columns are found by their
//!    header names, in any order. A line that cannot be read is reported with
//!    its number and never stops the others.
//! 2. [`plan`] replays the filled orders into an [`Engine`], usually a new
//!    account, and returns that engine with the events to persist.
//!
//! # What importing means
//!
//! * Every imported order becomes an accepted order and one fill, with the
//!   file's times, price, quantity and commission. Nothing is rounded, no
//!   margin is checked and no slippage or commission model is applied: the
//!   trade already happened. The fills carry [`Fill::imported`].
//! * Realized P&L is not read from the file. It follows from the same netting
//!   at the average price as every other fill.
//! * Orders without an execution (cancelled, rejected, expired, still working)
//!   never changed the balance. They are only counted.
//! * An execution that closes a position opened before the file starts has no
//!   known entry price, so its P&L is unknown. Files with a margin column show
//!   such orders (they have no margin of their own): they are reported and
//!   left out instead of opening a position that never existed.

mod csv;
mod value;

use std::collections::{BTreeMap, HashMap, HashSet};

use candela_model::{Symbol, TimestampMs, Timezone};
use rust_decimal::Decimal;

use crate::engine::Engine;
use crate::event::{Event, Fill};
use crate::order::{Order, OrderId, OrderKind, Side, SymbolSpec, TimeInForce};
use crate::position::fill_effect;
use crate::{MAX_AMOUNT, MAX_PRICE, MAX_QUANTITY};
use value::{DateEvidence, DateOrder, DecimalMark, NumberEvidence, When};

/// Largest accepted file, in bytes (5 MiB).
pub const MAX_FILE_BYTES: usize = 5 * 1024 * 1024;
/// Most rows read from one file, the header not counted.
pub const MAX_ROWS: usize = 20_000;

/// Longest symbol or order id taken from a file.
const MAX_ID_LEN: usize = 64;

/// Why a file cannot be read at all.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum HistoryError {
    /// Nothing in the file.
    #[error("the file is empty")]
    Empty,
    /// More than [`MAX_FILE_BYTES`].
    #[error("the file is larger than 5 MiB")]
    TooLarge,
    /// More than [`MAX_ROWS`].
    #[error("the file has more than 20,000 rows; export a shorter period")]
    TooManyRows,
    /// An export of something else than the order history.
    #[error("this is {0}, not the order history; export the order history instead")]
    OtherExport(&'static str),
    /// Columns that are needed are not there.
    #[error("not an order history: no column for {} (column names must be in English)", .0.join(", "))]
    MissingColumns(Vec<&'static str>),
}

/// A line that was not (fully) imported.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineIssue {
    /// 1-based line in the file.
    pub line: u32,
    /// The symbol of that line as written, if it could be read.
    pub symbol: String,
    /// What is wrong.
    pub reason: String,
}

/// An executed order as written in the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryOrder {
    /// 1-based line in the file.
    pub line: u32,
    /// Identifies the order across exports, whatever time zone or number
    /// format they use. Printable ASCII.
    pub key: String,
    /// The symbol as written (upper case).
    pub symbol: String,
    /// Direction.
    pub side: Side,
    /// Executed quantity.
    pub quantity: Decimal,
    /// Execution price.
    pub price: Decimal,
    /// Order type with its prices.
    pub kind: OrderKind,
    /// Commission of the order, zero when the file has none.
    pub commission: Decimal,
    /// When the order was placed.
    pub placed_at: TimestampMs,
    /// When it was executed.
    pub filled_at: TimestampMs,
    /// Margin of the order in the account currency, if the file has it.
    /// Closing orders usually have none.
    pub margin: Option<Decimal>,
    /// Leverage the margin was computed with.
    pub leverage: Decimal,
    /// The order id as a number, if it is one.
    sequence: Option<u64>,
}

/// Something the reader had to assume about the whole file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Assumption {
    /// Numbers such as the example (`1,234`) were read with a dot as decimal mark.
    DecimalDot(String),
    /// Numbers such as the example (`1.234`) were read with a comma as decimal mark.
    DecimalComma(String),
    /// Dates such as the example (`03/04/2026`) were read month first.
    MonthFirst(String),
}

/// A parsed order history.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OrderHistory {
    /// Executed orders, oldest first.
    pub orders: Vec<HistoryOrder>,
    /// Orders without an execution (cancelled, rejected, working, ...).
    pub not_executed: u32,
    /// Lines that could not be read.
    pub issues: Vec<LineIssue>,
    /// Account currency, if the file names one.
    pub currency: Option<String>,
    /// Highest leverage in the file.
    pub leverage: Option<Decimal>,
    /// Whether any order has a margin, so that a missing one means something.
    pub has_margins: bool,
    /// Whether any order has a commission.
    pub has_commissions: bool,
    /// What the reader assumed.
    pub assumptions: Vec<Assumption>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Column {
    Symbol,
    Side,
    Kind,
    Quantity,
    LimitPrice,
    StopPrice,
    OrderPrice,
    FillPrice,
    Status,
    Commission,
    Placed,
    Closed,
    Id,
    Leverage,
    Margin,
}

/// Header names, reduced to lower-case letters and digits.
fn column(header: &str) -> Option<Column> {
    let name: String = header
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect();
    Some(match name.as_str() {
        "symbol" | "instrument" | "ticker" => Column::Symbol,
        "side" | "direction" | "buysell" => Column::Side,
        "type" | "ordertype" => Column::Kind,
        "qty" | "quantity" | "filledqty" | "size" => Column::Quantity,
        "limitprice" => Column::LimitPrice,
        "stopprice" => Column::StopPrice,
        "price" | "orderprice" => Column::OrderPrice,
        "fillprice" | "avgfillprice" | "averagefillprice" | "filledprice" | "executionprice" => {
            Column::FillPrice
        }
        "status" => Column::Status,
        "commission" | "commissions" | "fee" | "fees" => Column::Commission,
        "placingtime" | "placedtime" | "placetime" | "timeplaced" | "createdtime" => Column::Placed,
        "closingtime" | "closetime" | "closedtime" | "filltime" | "filledtime"
        | "executiontime" | "time" | "datetime" => Column::Closed,
        "orderid" | "id" => Column::Id,
        "leverage" => Column::Leverage,
        "margin" => Column::Margin,
        _ => return None,
    })
}

/// Reads an order history. `timezone` is the zone the file's times are in:
/// exports do not say which one they use.
pub fn parse_order_history(text: &str, timezone: &Timezone) -> Result<OrderHistory, HistoryError> {
    if text.len() > MAX_FILE_BYTES {
        return Err(HistoryError::TooLarge);
    }
    let text = text.trim_start_matches('\u{feff}');
    if text.trim().is_empty() {
        return Err(HistoryError::Empty);
    }
    // The delimiter under which the first line has the most known columns.
    let known = |d: char| {
        let head = text.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
        let fields = csv::records(head, d);
        fields.first().map_or(0, |r| {
            r.fields.iter().filter(|f| column(f).is_some()).count()
        })
    };
    let delimiter = csv::DELIMITERS
        .into_iter()
        .rev()
        .max_by_key(|d| known(*d))
        .unwrap_or(',');
    let records = csv::records(text, delimiter);
    let Some((header, rows)) = records.split_first() else {
        return Err(HistoryError::Empty);
    };
    let mut columns = BTreeMap::new();
    for (i, name) in header.fields.iter().enumerate() {
        if let Some(c) = column(name) {
            columns.entry(c).or_insert(i);
        }
    }
    check_columns(&header.fields, &columns)?;
    if rows.len() > MAX_ROWS {
        return Err(HistoryError::TooManyRows);
    }
    Ok(Reader::new(&columns, rows, delimiter, timezone).read(rows))
}

fn check_columns(header: &[String], columns: &BTreeMap<Column, usize>) -> Result<(), HistoryError> {
    let has = |c| columns.contains_key(&c);
    let mut missing = Vec::new();
    for (c, name) in [
        (Column::Symbol, "Symbol"),
        (Column::Side, "Side"),
        (Column::Quantity, "Quantity"),
        (Column::FillPrice, "Fill price"),
    ] {
        if !has(c) {
            missing.push(name);
        }
    }
    if !has(Column::Placed) && !has(Column::Closed) {
        missing.push("Closing time");
    }
    if missing.is_empty() {
        return Ok(());
    }
    let named = |part: &str| header.iter().any(|h| h.to_ascii_lowercase().contains(part));
    if named("balance before") || named("balance after") {
        return Err(HistoryError::OtherExport("a balance history"));
    }
    if named("avg fill price") || named("unrealized") {
        return Err(HistoryError::OtherExport("a list of open positions"));
    }
    if named("text") && has(Column::Closed) {
        return Err(HistoryError::OtherExport("an account journal"));
    }
    Err(HistoryError::MissingColumns(missing))
}

enum Status {
    Filled,
    NotExecuted,
    Unknown,
}

fn status(cell: &str) -> Status {
    match cell.to_ascii_lowercase().as_str() {
        "filled" | "executed" | "" => Status::Filled,
        "cancelled" | "canceled" | "rejected" | "expired" | "inactive" | "working" | "placing"
        | "pending" | "open" => Status::NotExecuted,
        _ => Status::Unknown,
    }
}

struct Reader<'a> {
    columns: &'a BTreeMap<Column, usize>,
    timezone: &'a Timezone,
    mark: DecimalMark,
    dates: DateOrder,
    out: OrderHistory,
    /// How often a key was seen (orders without an id).
    seen: BTreeMap<String, u32>,
}

fn cell<'r>(columns: &BTreeMap<Column, usize>, row: &'r csv::Record, c: Column) -> &'r str {
    columns
        .get(&c)
        .and_then(|i| row.fields.get(*i))
        .map_or("", |s| s.trim())
}

impl<'a> Reader<'a> {
    fn new(
        columns: &'a BTreeMap<Column, usize>,
        rows: &[csv::Record],
        delimiter: char,
        timezone: &'a Timezone,
    ) -> Self {
        let mut numbers = NumberEvidence::default();
        let mut dates = DateEvidence::default();
        for row in rows {
            for c in [
                Column::Quantity,
                Column::LimitPrice,
                Column::StopPrice,
                Column::OrderPrice,
                Column::FillPrice,
                Column::Commission,
                Column::Margin,
            ] {
                numbers.add(cell(columns, row, c));
            }
            dates.add(cell(columns, row, Column::Placed));
            dates.add(cell(columns, row, Column::Closed));
        }
        let mut out = OrderHistory::default();
        let (mark, example) = numbers.decide(delimiter);
        if let Some(example) = example {
            out.assumptions.push(match mark {
                DecimalMark::Dot => Assumption::DecimalDot(example),
                DecimalMark::Comma => Assumption::DecimalComma(example),
            });
        }
        let (dates, example) = dates.decide();
        if let Some(example) = example {
            out.assumptions.push(Assumption::MonthFirst(example));
        }
        Self {
            columns,
            timezone,
            mark,
            dates,
            out,
            seen: BTreeMap::new(),
        }
    }

    fn read(mut self, rows: &[csv::Record]) -> OrderHistory {
        for row in rows {
            match self.order(row) {
                Ok(Some(order)) => self.out.orders.push(order),
                Ok(None) => self.out.not_executed += 1,
                Err(reason) => self.out.issues.push(LineIssue {
                    line: row.line,
                    symbol: shown(cell(self.columns, row, Column::Symbol)),
                    reason,
                }),
            }
        }
        // Files are usually newest first. For orders of the same second keep
        // the file's own order, read in the direction of time.
        let orders = &mut self.out.orders;
        if let (Some(first), Some(last)) = (orders.first(), orders.last())
            && first.filled_at > last.filled_at
        {
            orders.reverse();
        }
        orders.sort_by_key(|o| (o.filled_at, o.placed_at, o.sequence));
        self.out
    }

    /// The executed order of a row, `None` for an order without an execution.
    fn order(&mut self, row: &csv::Record) -> Result<Option<HistoryOrder>, String> {
        let columns = self.columns;
        let get = |c| cell(columns, row, c);
        let needed = [
            Column::Symbol,
            Column::Side,
            Column::Quantity,
            Column::FillPrice,
        ];
        if needed
            .iter()
            .any(|c| columns.get(c).is_some_and(|i| *i >= row.fields.len()))
        {
            return Err("the line is cut short".into());
        }
        let status_cell = get(Column::Status);
        match status(status_cell) {
            Status::NotExecuted => return Ok(None),
            Status::Unknown => {
                return Err(format!("unknown status \"{}\"", shown(status_cell)));
            }
            // Without a status, a row without a fill price did not execute.
            Status::Filled if status_cell.is_empty() && get(Column::FillPrice).is_empty() => {
                return Ok(None);
            }
            Status::Filled => {}
        }
        let symbol = get(Column::Symbol).to_ascii_uppercase();
        if !printable(&symbol) {
            return Err("no readable symbol".into());
        }
        let side = match get(Column::Side).to_ascii_lowercase().as_str() {
            "buy" | "long" => Side::Buy,
            "sell" | "short" => Side::Sell,
            other => return Err(format!("unknown side \"{}\"", shown(other))),
        };
        let quantity = self.positive("quantity", get(Column::Quantity), MAX_QUANTITY)?;
        let price = self.positive("fill price", get(Column::FillPrice), MAX_PRICE)?;
        let commission = match get(Column::Commission) {
            "" => Decimal::ZERO,
            c => match value::amount(c, self.mark) {
                Some(v) if v >= Decimal::ZERO && v <= MAX_AMOUNT => v.normalize(),
                _ => return Err(format!("commission \"{}\" is not usable", shown(c))),
            },
        };
        let time = |c| match get(c) {
            "" => Ok(None),
            t => value::when(t, self.dates, self.timezone)
                .map(Some)
                .ok_or_else(|| format!("time \"{}\" cannot be read", shown(t))),
        };
        let (placed, closed): (Option<When>, Option<When>) =
            (time(Column::Placed)?, time(Column::Closed)?);
        let filled = closed.or(placed).ok_or("no time")?;
        let placed = placed.unwrap_or(filled);

        let leverage = value::leverage(get(Column::Leverage), self.mark);
        let margin = value::amount(get(Column::Margin), self.mark).filter(|m| *m > Decimal::ZERO);
        let id = get(Column::Id);
        let size = quantity.normalize();
        let key = if printable(id) {
            let key = format!("id|{id}|{symbol}|{}|{size}", side_word(side));
            if self.seen.insert(key.clone(), 1).is_some() {
                return Err(format!("order {id} is in the file twice"));
            }
            key
        } else {
            // Two equal orders in the same second are two orders.
            let key = format!(
                "row|{symbol}|{}|{size}|{}|{}|{}",
                side_word(side),
                price.normalize(),
                placed.wall,
                filled.wall
            );
            let n = self.seen.entry(key.clone()).or_insert(0);
            *n += 1;
            format!("{key}|{n}")
        };

        if let Some(l) = leverage {
            self.out.leverage = Some(self.out.leverage.map_or(l, |x| x.max(l)));
        }
        if margin.is_some() {
            self.out.has_margins = true;
            if self.out.currency.is_none() {
                self.out.currency =
                    value::currency_suffix(get(Column::Margin)).map(ToOwned::to_owned);
            }
        }
        self.out.has_commissions |= !commission.is_zero();
        Ok(Some(HistoryOrder {
            line: row.line,
            key,
            symbol,
            side,
            quantity,
            price,
            kind: self.kind(&get),
            commission,
            placed_at: placed.utc.min(filled.utc),
            filled_at: filled.utc,
            margin,
            leverage: leverage.unwrap_or(Decimal::ONE),
            sequence: id.parse().ok(),
        }))
    }

    /// The order type with its prices; a market order when the file does not
    /// give the price that a limit or stop order needs.
    fn kind<'r>(&self, get: &impl Fn(Column) -> &'r str) -> OrderKind {
        let price = |c: Column| {
            value::number(get(c), self.mark).filter(|p| *p > Decimal::ZERO && *p <= MAX_PRICE)
        };
        let either = |c| price(c).or_else(|| price(Column::OrderPrice));
        let name = get(Column::Kind).to_ascii_lowercase();
        let (limit, stop) = (name.contains("limit"), name.contains("stop"));
        let kind = match (limit, stop) {
            (true, true) => price(Column::StopPrice)
                .zip(either(Column::LimitPrice))
                .map(|(stop_price, limit_price)| OrderKind::StopLimit {
                    stop_price,
                    limit_price,
                }),
            (true, false) => {
                either(Column::LimitPrice).map(|limit_price| OrderKind::Limit { limit_price })
            }
            (false, true) => {
                either(Column::StopPrice).map(|stop_price| OrderKind::Stop { stop_price })
            }
            (false, false) => None,
        };
        kind.unwrap_or(OrderKind::Market)
    }

    fn positive(&self, what: &str, cell: &str, max: Decimal) -> Result<Decimal, String> {
        if cell.is_empty() {
            return Err(format!("no {what}"));
        }
        value::number(cell, self.mark)
            .filter(|v| *v > Decimal::ZERO && *v <= max)
            .map(|v| v.normalize())
            .ok_or_else(|| format!("{what} \"{}\" is not usable", shown(cell)))
    }
}

fn side_word(side: Side) -> &'static str {
    match side {
        Side::Buy => "buy",
        Side::Sell => "sell",
    }
}

fn printable(s: &str) -> bool {
    !s.is_empty() && s.len() <= MAX_ID_LEN && s.bytes().all(|b| b.is_ascii_graphic())
}

/// Text from the file as shown in a message: one line, no control characters.
fn shown(s: &str) -> String {
    let mut out: String = s.chars().filter(|c| !c.is_control()).take(40).collect();
    if s.chars().count() > 40 {
        out.push('…');
    }
    out
}

/// Where a [`PointValue`] comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PointSource {
    /// The expected value: 1, or the contract's known size.
    Known,
    /// Computed from the margins in the file: a contract we do not know, or
    /// amounts converted to the account currency.
    File,
}

/// Value of one unit of a symbol per point of its price.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PointValue {
    /// The multiplier.
    pub value: Decimal,
    /// Where it comes from.
    pub source: PointSource,
}

/// Finds the point value of one symbol from its orders. `margin x leverage` is
/// the position value in the account currency, so dividing it by `quantity x
/// price` gives the contract size, and for symbols quoted in another currency
/// also the exchange rate at that moment.
///
/// `expected` wins while it agrees with the file (margins are rounded to cents
/// and taken at a price near the fill) or the file has no margins. Futures
/// (`contract`) are snapped to a whole number when they are close to one.
pub fn point_value<'o>(
    orders: impl IntoIterator<Item = &'o HistoryOrder>,
    expected: Decimal,
    contract: bool,
) -> PointValue {
    let known = PointValue {
        value: expected,
        source: PointSource::Known,
    };
    let largest = orders
        .into_iter()
        .filter_map(|o| o.margin.map(|m| (m, o)))
        .max_by_key(|(m, _)| *m);
    let Some((margin, o)) = largest else {
        return known;
    };
    let ratio = margin
        .checked_mul(o.leverage)
        .zip(o.quantity.checked_mul(o.price))
        .and_then(|(value, points)| value.checked_div(points))
        .and_then(|r| r.round_sf(6))
        .filter(|r| *r > Decimal::ZERO && *r <= MAX_AMOUNT);
    let Some(ratio) = ratio else {
        return known;
    };
    // 2 % for the price, half a cent of rounding in the margin.
    let tolerance = Decimal::new(2, 2) + Decimal::new(5, 3) / margin.max(Decimal::new(5, 3));
    let near = |v: Decimal| (ratio - v).abs() <= tolerance * v;
    if near(expected) {
        return known;
    }
    let whole = ratio.round();
    PointValue {
        value: if contract && whole >= Decimal::ONE && near(whole) {
            whole
        } else {
            ratio.normalize()
        },
        source: PointSource::File,
    }
}

/// An executed order with the symbol it has here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportOrder {
    /// The order from the file.
    pub order: HistoryOrder,
    /// Its symbol in this app.
    pub symbol: Symbol,
    /// Value of one unit per point (1 except for futures).
    pub multiplier: Decimal,
}

/// An order that [`plan`] put into the engine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Imported {
    /// [`HistoryOrder::key`].
    pub key: String,
    /// Its order id in the account.
    pub order_id: OrderId,
    /// Its fill in the account.
    pub fill: Fill,
    /// Time of the fill.
    pub filled_at: TimestampMs,
}

/// Result of [`plan`].
#[derive(Debug, Clone)]
pub struct ImportPlan {
    /// The account with the imported orders; the new events are pending.
    pub engine: Engine,
    /// Orders that were imported, oldest first.
    pub imported: Vec<Imported>,
    /// Orders that were left out or shortened.
    pub issues: Vec<LineIssue>,
}

/// Replays `orders` (oldest first) into `engine`.
///
/// * `has_margins`: an order without a margin cannot have opened a position
///   ([`OrderHistory::has_margins`]).
/// * `unpriced`: symbols without live prices. A position in one of them could
///   never be valued or closed, so if the file ends with one, its orders after
///   the last time the symbol was flat are left out.
pub fn plan(
    engine: Engine,
    orders: &[ImportOrder],
    has_margins: bool,
    unpriced: &HashSet<Symbol>,
) -> ImportPlan {
    // Where the last open stretch of each unpriced symbol starts.
    let mut open_from: HashMap<&Symbol, usize> = HashMap::new();
    if !unpriced.is_empty() {
        let mut probe = engine.clone();
        for (i, o) in orders.iter().enumerate() {
            if !unpriced.contains(&o.symbol) {
                continue;
            }
            if probe.account().position(&o.symbol).is_none() {
                open_from.insert(&o.symbol, i);
            }
            let _ = probe.import_order(o, has_margins);
            if probe.account().position(&o.symbol).is_none() {
                open_from.remove(&o.symbol);
            }
        }
    }
    let mut out = ImportPlan {
        engine,
        imported: Vec::new(),
        issues: Vec::new(),
    };
    for (i, o) in orders.iter().enumerate() {
        let mut issue = |reason: String| {
            out.issues.push(LineIssue {
                line: o.order.line,
                symbol: o.order.symbol.clone(),
                reason,
            });
        };
        if open_from.get(&o.symbol).is_some_and(|from| i >= *from) {
            issue(
                "belongs to a position that is still open in a symbol without live prices".into(),
            );
            continue;
        }
        match out.engine.import_order(o, has_margins) {
            Ok(fill) => {
                if fill.quantity < o.order.quantity {
                    issue(format!(
                        "imported {} of {}: the rest closes a position opened before the file starts",
                        fill.quantity, o.order.quantity
                    ));
                }
                out.imported.push(Imported {
                    key: o.order.key.clone(),
                    order_id: fill.order_id.unwrap_or(OrderId(0)),
                    filled_at: o.order.filled_at,
                    fill,
                });
            }
            Err(reason) => issue(reason.into()),
        }
    }
    out
}

/// Drops orders whose key is in `known`; returns how many there were.
pub fn remove_known(orders: &mut Vec<HistoryOrder>, known: &HashSet<String>) -> usize {
    let before = orders.len();
    orders.retain(|o| !known.contains(&o.key));
    before - orders.len()
}

impl Engine {
    /// Records an execution that happened elsewhere. The error is the reason
    /// why it cannot be recorded; nothing changes then.
    fn import_order(&mut self, o: &ImportOrder, has_margins: bool) -> Result<Fill, &'static str> {
        const TOO_LARGE: &str = "the order is too large";
        let h = &o.order;
        let position = self.account().position(&o.symbol);
        let (held, average) = position.map_or((Decimal::ZERO, Decimal::ZERO), |p| {
            (p.quantity, p.average_price)
        });
        let mut quantity = h.quantity;
        if has_margins && h.margin.is_none() {
            if held.is_zero() {
                return Err("closes a position opened before the file starts");
            }
            if held * h.side.sign() < Decimal::ZERO {
                quantity = quantity.min(held.abs());
            }
        }
        // The multiplier of a symbol that the account already knows stays:
        // its open position was valued with it.
        let known = self.account().knows(&o.symbol);
        let spec = if known {
            self.account().spec(&o.symbol)
        } else {
            SymbolSpec {
                tick_size: None,
                multiplier: o.multiplier,
            }
        };
        let notional = quantity
            .checked_mul(h.price)
            .and_then(|n| n.checked_mul(spec.multiplier))
            .filter(|n| *n <= MAX_AMOUNT)
            .ok_or(TOO_LARGE)?;
        let effect = fill_effect(held, average, h.side, quantity, h.price, spec.multiplier);
        let balance = self.account().balance() + effect.realized_pnl - h.commission;
        if effect.quantity.abs() > MAX_QUANTITY || balance.abs() > MAX_AMOUNT || notional.is_zero()
        {
            return Err(TOO_LARGE);
        }

        let order_id = self.account().next_order_id();
        let fill = Fill {
            id: self.account().next_fill_id(),
            order_id: Some(order_id),
            symbol: o.symbol.clone(),
            side: h.side,
            quantity,
            price: h.price,
            commission: h.commission,
            realized_pnl: effect.realized_pnl,
            position_after: effect.quantity,
            liquidation: false,
            imported: true,
        };
        let order = Order {
            id: order_id,
            symbol: o.symbol.clone(),
            side: h.side,
            quantity,
            filled_quantity: Decimal::ZERO,
            filled_notional: Decimal::ZERO,
            commission: Decimal::ZERO,
            kind: h.kind,
            triggered: false,
            time_in_force: TimeInForce::Gtc,
            reduce_only: false,
            bracket: None,
            tag: None,
            parent: None,
            leg: None,
            oco_group: None,
            created_at: h.placed_at,
        };
        let mut events = Vec::with_capacity(3);
        if !known {
            events.push(Event::SymbolRegistered {
                symbol: o.symbol.clone(),
                spec,
            });
        }
        events.push(Event::OrderAccepted { order });
        events.push(Event::Filled { fill: fill.clone() });
        for event in events {
            // All three always apply: the ids are fresh and the order is there.
            self.emit(h.filled_at, event)
                .map_err(|_| "the account cannot take this order")?;
        }
        Ok(fill)
    }
}

#[cfg(test)]
mod tests;
