//! Paper trading history: an order export replayed into a paper account.
//!
//! The rules of the ledger are in [`candela_paper::import`]; this module
//! decides which account the orders go to:
//!
//! - **Nothing new** when every order was imported before.
//! - **A new account** when none was. An account that is already in use is
//!   never touched.
//! - **The account of the earlier import** when the file continues it (a later
//!   export contains the old orders too), as long as that account holds
//!   nothing but imported trades.
//!
//! Preview and import run the same [`build`], so the preview shows what the
//! import does.

use std::collections::{HashMap, HashSet};

use axum::{Json, extract::State};
use candela_model::{Symbol, Timezone};
use candela_paper::{
    AccountConfig, Engine,
    import::{
        Assumption, HistoryError, HistoryOrder, ImportOrder, ImportPlan, LineIssue, OrderHistory,
        PointSource, PointValue, parse_order_history, plan, point_value, remove_known,
    },
};
use futures_util::{StreamExt, stream};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use super::{SkippedLine, shown, symbols};
use crate::{
    AppState,
    auth::AuthUser,
    error::{ApiError, ApiResult, FieldError, Problem},
    extract::ApiJson,
    market::now_ms,
    paper::{
        AccountView, engine_error,
        handlers::{insert_account, validate_config, validate_name},
        persist,
    },
};

/// Starting balance of a new account when the request names none.
const DEFAULT_BALANCE: Decimal = Decimal::from_parts(100_000, 0, 0, false, 0);
/// Highest leverage an account can have.
const MAX_LEVERAGE: Decimal = Decimal::ONE_THOUSAND;
/// Open positions whose symbols are checked for live prices.
const MAX_OPEN: usize = 50;
/// Skipped lines and symbols listed in a response; the counts are complete.
const MAX_LISTED: usize = 200;
/// Tries when the account changes while the import is prepared.
const TRIES: usize = 3;
/// How far a trade may lie ahead of the server's clock.
const CLOCK_SLACK_MS: i64 = 5 * 60_000;

/// An order history export.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct PaperImportRequest {
    /// The CSV file's text, at most 5 MiB and 20,000 rows.
    pub content: String,
    /// IANA time zone the file's times are in: exports do not name it.
    #[schema(example = "Europe/Warsaw")]
    pub timezone: String,
    /// Name of the new account, 1–64 characters. Needed for the import unless
    /// the orders go to the account of an earlier import.
    #[serde(default)]
    #[schema(example = "Imported history")]
    pub name: Option<String>,
    /// Balance before the first order of a new account. Default `"100000"`.
    #[serde(default)]
    #[schema(value_type = Option<String>, example = "100000")]
    pub starting_balance: Option<Decimal>,
}

/// Where the orders of a file go.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum PaperImportTarget {
    /// A new account.
    NewAccount,
    /// The account of an earlier import, which the file continues.
    ExistingAccount,
    /// There is nothing (new) to import.
    Nothing,
    /// Some orders were imported before, and the account that holds them
    /// cannot take the rest; see `conflict`.
    Conflict,
}

/// An account named in an import report.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct PaperImportAccount {
    pub id: Uuid,
    pub name: String,
}

/// One symbol of the file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct PaperImportSymbol {
    /// As written in the file.
    #[schema(example = "CME_MINI:MNQ1!")]
    pub source: String,
    /// In the account.
    #[schema(example = "CME:MNQ1!")]
    pub symbol: String,
    /// Another source of the same pair, not the venue in the file.
    pub substitute: bool,
    /// Imported orders.
    pub orders: u32,
    /// Sum of the realised P&L, before commission.
    #[schema(value_type = String)]
    pub realized_pnl: Decimal,
    /// Value of one unit per point of the price.
    #[schema(value_type = String, example = "2")]
    pub multiplier: Decimal,
    /// The multiplier was computed from the margins in the file: an unknown
    /// contract, or a symbol quoted in another currency than the account's.
    pub multiplier_from_file: bool,
}

/// A position that is open after the import.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct PaperImportPosition {
    pub symbol: String,
    /// Signed.
    #[schema(value_type = String)]
    pub quantity: Decimal,
    #[schema(value_type = String)]
    pub average_price: Decimal,
}

/// What an import does, or did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct PaperImportReport {
    pub target: PaperImportTarget,
    /// The account the orders go to or are in already; none for a new one
    /// that does not exist yet.
    pub account: Option<PaperImportAccount>,
    /// Why the file cannot be imported (`target` = `conflict`).
    pub conflict: Option<String>,
    /// Orders imported.
    pub orders: u32,
    /// Orders of the file that were imported before.
    pub already_imported: u32,
    /// Orders without an execution (cancelled, rejected, still working). They
    /// never changed the balance and are not imported.
    pub not_executed: u32,
    /// Orders and lines left out or shortened; `skipped` lists the first 200.
    pub skipped_total: u32,
    pub skipped: Vec<SkippedLine>,
    /// Things the reader had to assume, in English.
    pub warnings: Vec<String>,
    #[schema(example = "USD")]
    pub currency: String,
    /// The highest leverage in the file.
    #[schema(value_type = String)]
    pub leverage: Decimal,
    /// Balance before the first imported order.
    #[schema(value_type = String)]
    pub balance_before: Decimal,
    /// Balance after the last one.
    #[schema(value_type = String)]
    pub balance_after: Decimal,
    #[schema(value_type = String)]
    pub realized_pnl: Decimal,
    #[schema(value_type = String)]
    pub commission: Decimal,
    /// Execution time of the first and last imported order, UTC ms.
    pub first_at: Option<i64>,
    pub last_at: Option<i64>,
    /// Symbols with imported orders, most orders first (at most 200).
    pub symbols: Vec<PaperImportSymbol>,
    /// Positions open afterwards; they get live prices.
    pub positions: Vec<PaperImportPosition>,
}

/// Result of an import.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct PaperImportResult {
    pub report: PaperImportReport,
    /// The account with the imported orders; none when nothing was imported.
    pub account: Option<AccountView>,
}

/// Preview of an import: reads the file and says what importing it would do.
/// Changes nothing.
#[utoipa::path(post, path = "/api/v1/imports/paper/preview", tag = "imports", operation_id = "preview_paper_import",
    security(("bearer" = [])),
    request_body = PaperImportRequest,
    responses(
        (status = 200, description = "What the import would do", body = PaperImportReport),
        (status = 400, description = "`bad_request`", body = Problem, content_type = "application/problem+json"),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = "application/problem+json"),
        (status = 413, description = "`too_large`", body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "`validation_failed`: not an order history (field `content`), or a bad time zone or balance", body = Problem, content_type = "application/problem+json"),
    ))]
pub async fn preview(
    State(state): State<AppState>,
    user: AuthUser,
    ApiJson(req): ApiJson<PaperImportRequest>,
) -> ApiResult<Json<PaperImportReport>> {
    let file = read(req).await?;
    Ok(Json(build(&state, user.user_id, &file).await?.report))
}

/// Import a paper trading history. The orders go to a new account, or to the
/// account of an earlier import that the file continues; orders that were
/// imported before are never imported again.
#[utoipa::path(post, path = "/api/v1/imports/paper", tag = "imports", operation_id = "import_paper_history",
    security(("bearer" = [])),
    request_body = PaperImportRequest,
    responses(
        (status = 200, description = "What was imported. `account` is null when there was nothing to import or `report.target` is `conflict`", body = PaperImportResult),
        (status = 400, description = "`bad_request`", body = Problem, content_type = "application/problem+json"),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`name_taken`", body = Problem, content_type = "application/problem+json"),
        (status = 413, description = "`too_large`", body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "`validation_failed` as for the preview or for `name`, or `limit_reached` (20 accounts per user)", body = Problem, content_type = "application/problem+json"),
    ))]
pub async fn import(
    State(state): State<AppState>,
    user: AuthUser,
    ApiJson(req): ApiJson<PaperImportRequest>,
) -> ApiResult<Json<PaperImportResult>> {
    let file = read(req).await?;
    for _ in 0..TRIES {
        let built = build(&state, user.user_id, &file).await?;
        let view = match commit(&state, user.user_id, &file, &built).await? {
            Committed::Stale => continue,
            Committed::Nothing => None,
            Committed::Done(view) => Some(*view),
        };
        return Ok(Json(PaperImportResult {
            report: PaperImportReport {
                account: view
                    .as_ref()
                    .map(|v| PaperImportAccount {
                        id: v.id,
                        name: v.name.clone(),
                    })
                    .or(built.report.account),
                ..built.report
            },
            account: view,
        }));
    }
    Err(ApiError::internal(anyhow::anyhow!(
        "the paper account kept changing during the import"
    )))
}

/// A parsed request.
struct File {
    history: OrderHistory,
    name: Option<String>,
    starting_balance: Decimal,
}

async fn read(req: PaperImportRequest) -> ApiResult<File> {
    let timezone: Timezone = req
        .timezone
        .parse()
        .map_err(|_| invalid("timezone", "unknown time zone"))?;
    let content = req.content;
    // Up to 5 MiB: not on the async threads.
    let history = tokio::task::spawn_blocking(move || parse_order_history(&content, &timezone))
        .await
        .map_err(ApiError::internal)?;
    let mut history = history.map_err(|err| match err {
        HistoryError::TooLarge => ApiError::TooLarge(err.to_string()),
        err => invalid("content", err.to_string()),
    })?;
    let latest = now_ms() + CLOCK_SLACK_MS;
    let (orders, future): (Vec<_>, Vec<_>) = history
        .orders
        .into_iter()
        .partition(|o| o.filled_at <= latest);
    history.orders = orders;
    history.issues.extend(future.into_iter().map(|o| LineIssue {
        line: o.line,
        symbol: o.symbol,
        reason: "the time is in the future; check the time zone".into(),
    }));
    Ok(File {
        history,
        name: req.name,
        starting_balance: req.starting_balance.unwrap_or(DEFAULT_BALANCE),
    })
}

/// A prepared import.
struct Built {
    report: PaperImportReport,
    plan: Option<ImportPlan>,
    /// Source symbol of each imported order, in the plan's order.
    pairs: Vec<Pair>,
    /// The account to continue and the last event it had.
    existing: Option<(Uuid, u64)>,
}

#[derive(Clone)]
struct Pair {
    key: String,
    source: String,
}

/// An order imported before.
struct Known {
    account_id: Uuid,
    source_symbol: String,
    symbol: String,
}

async fn known_orders(
    state: &AppState,
    user: Uuid,
    orders: &[HistoryOrder],
) -> ApiResult<HashMap<String, Known>> {
    let keys: Vec<String> = orders.iter().map(|o| o.key.clone()).collect();
    let rows = sqlx::query!(
        "SELECT external_id, account_id, source_symbol, symbol FROM paper_imported_orders WHERE user_id = $1 AND external_id = ANY($2)",
        user,
        &keys
    )
    .fetch_all(&state.db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| {
            let known = Known {
                account_id: r.account_id,
                source_symbol: r.source_symbol,
                symbol: r.symbol,
            };
            (r.external_id, known)
        })
        .collect())
}

/// What the file does to the user's accounts. Changes nothing.
async fn build(state: &AppState, user: Uuid, file: &File) -> ApiResult<Built> {
    let history = &file.history;
    let mut config = AccountConfig::new(
        history.currency.clone().unwrap_or_else(|| "USD".into()),
        file.starting_balance.normalize(),
    );
    config.leverage = history
        .leverage
        .unwrap_or(Decimal::ONE)
        .clamp(Decimal::ONE, MAX_LEVERAGE);
    validate_config(&config)
        .map_err(|_| invalid("starting_balance", "must be between 0 and 1e15"))?;

    let known = known_orders(state, user, &history.orders).await?;
    let mut orders = history.orders.clone();
    let keys: HashSet<String> = known.keys().cloned().collect();
    let already_imported = remove_known(&mut orders, &keys);

    let mut report = PaperImportReport {
        target: PaperImportTarget::NewAccount,
        account: None,
        conflict: None,
        orders: 0,
        already_imported: count(already_imported),
        not_executed: history.not_executed,
        skipped_total: 0,
        skipped: Vec::new(),
        warnings: Vec::new(),
        currency: config.currency.clone(),
        leverage: config.leverage,
        balance_before: config.starting_balance,
        balance_after: config.starting_balance,
        realized_pnl: Decimal::ZERO,
        commission: Decimal::ZERO,
        first_at: None,
        last_at: None,
        symbols: Vec::new(),
        positions: Vec::new(),
    };

    // The account of the earlier import.
    let mut accounts: Vec<Uuid> = known.values().map(|k| k.account_id).collect();
    accounts.sort_unstable();
    accounts.dedup();
    let mut existing = None;
    let engine = if let [id] = accounts[..] {
        let (slot, live) = state.paper.lock_account(user, id).await?;
        report.account = Some(PaperImportAccount {
            id: slot.id,
            name: live.name.clone(),
        });
        existing = Some((id, live.engine.account().last_seq()));
        Some(live.engine.clone())
    } else {
        None
    };
    if orders.is_empty() {
        report.target = PaperImportTarget::Nothing;
        list_issues(&mut report, history.issues.clone());
        return Ok(Built {
            report,
            plan: None,
            pairs: Vec::new(),
            existing: None,
        });
    }
    let engine = match engine {
        Some(engine) => {
            let name = report.account.as_ref().map_or("", |a| a.name.as_str());
            let conflict = continues(state, accounts[0], &engine, &orders, name).await?;
            report.balance_before = engine.account().balance();
            report.balance_after = report.balance_before;
            report
                .currency
                .clone_from(&engine.account().config().currency);
            report.leverage = engine.account().config().leverage;
            report.target = PaperImportTarget::ExistingAccount;
            report.conflict = conflict;
            engine
        }
        None => {
            if accounts.len() > 1 {
                report.conflict = Some(
                    "its orders are spread over several accounts from earlier imports; \
                     delete those accounts and import the file again"
                        .into(),
                );
            }
            Engine::new(config, orders[0].placed_at).map_err(engine_error)?
        }
    };
    if report.conflict.is_some() {
        report.target = PaperImportTarget::Conflict;
        list_issues(&mut report, history.issues.clone());
        return Ok(Built {
            report,
            plan: None,
            pairs: Vec::new(),
            existing: None,
        });
    }

    let symbols = map_symbols(&history.orders, &known, state.market.databento.is_some());
    let mut issues = history.issues.clone();
    let mut mapped = Vec::with_capacity(orders.len());
    for order in orders {
        match symbols.get(&order.symbol) {
            Some(Ok(target)) => mapped.push(ImportOrder {
                symbol: target.symbol.clone(),
                multiplier: target.point.value,
                order,
            }),
            _ => issues.push(LineIssue {
                line: order.line,
                symbol: order.symbol,
                reason: "not a symbol with an exchange (EXCHANGE:TICKER)".into(),
            }),
        }
    }

    let first = plan(
        engine.clone(),
        &mapped,
        history.has_margins,
        &HashSet::new(),
    );
    let unpriced = unpriced(state, user, &first.engine).await;
    let plan = if unpriced.is_empty() {
        first
    } else {
        plan(engine.clone(), &mapped, history.has_margins, &unpriced)
    };
    issues.extend(plan.issues.iter().cloned());

    summarise(&mut report, &engine, &plan, &mapped, &symbols);
    report.warnings = warnings(history, &symbols, &report, &plan.engine);
    list_issues(&mut report, issues);
    if plan.imported.is_empty() {
        report.target = PaperImportTarget::Nothing;
    }
    let sources: HashMap<&str, &str> = mapped
        .iter()
        .map(|o| (o.order.key.as_str(), o.order.symbol.as_str()))
        .collect();
    let pairs = plan
        .imported
        .iter()
        .map(|i| Pair {
            key: i.key.clone(),
            source: (*sources.get(i.key.as_str()).unwrap_or(&"")).to_owned(),
        })
        .collect();
    Ok(Built {
        report,
        plan: Some(plan),
        pairs,
        existing,
    })
}

/// Whether `orders` can follow what `account` holds; the reason if not.
async fn continues(
    state: &AppState,
    account: Uuid,
    engine: &Engine,
    orders: &[HistoryOrder],
    name: &str,
) -> ApiResult<Option<String>> {
    let imported = sqlx::query_scalar!(
        r#"SELECT count(*) AS "count!" FROM paper_imported_orders WHERE account_id = $1"#,
        account
    )
    .fetch_one(&state.db)
    .await?;
    let fills = i64::try_from(engine.account().stats().fills).unwrap_or(i64::MAX);
    if fills != imported {
        return Ok(Some(format!(
            "part of this file is in the account \"{name}\", which was used or reset since; \
             importing the rest would mix with that. Delete the account to import the whole file"
        )));
    }
    let last = sqlx::query_scalar!(
        r#"SELECT max(time) AS "time" FROM paper_events WHERE account_id = $1 AND event ->> 'type' = 'filled'"#,
        account
    )
    .fetch_one(&state.db)
    .await?;
    if orders.first().map(|o| o.filled_at) < last {
        return Ok(Some(format!(
            "the file has orders from before the last one in the account \"{name}\"; check the \
             time zone, or delete the account to import the whole file"
        )));
    }
    Ok(None)
}

/// A symbol of the file here.
struct Target {
    symbol: Symbol,
    substitute: bool,
    point: PointValue,
    contract: bool,
}

/// The symbol of every source symbol in the file. Two source symbols never
/// share a substitute: their positions are separate and must not net out.
/// Symbols without a counterpart keep their name.
fn map_symbols(
    orders: &[HistoryOrder],
    known: &HashMap<String, Known>,
    databento: bool,
) -> HashMap<String, Result<Target, ()>> {
    let mut by_source: HashMap<&str, Vec<&HistoryOrder>> = HashMap::new();
    let mut sources: Vec<&str> = Vec::new();
    for o in orders {
        let list = by_source.entry(&o.symbol).or_default();
        if list.is_empty() {
            sources.push(&o.symbol);
        }
        list.push(o);
    }
    let earlier: HashMap<&str, &str> = known
        .values()
        .map(|k| (k.source_symbol.as_str(), k.symbol.as_str()))
        .collect();
    let mut taken: HashSet<String> = sources
        .iter()
        .filter_map(|s| symbols::map(s, databento).ok())
        .filter(|m| !m.substitute)
        .map(|m| m.symbol.to_string())
        .chain(earlier.values().map(|s| (*s).to_owned()))
        .collect();
    let mut out = HashMap::with_capacity(sources.len());
    for source in sources {
        let mapped = symbols::map(source, databento).ok();
        let substitute = mapped.as_ref().is_some_and(|m| m.substitute);
        let own = || source.parse::<Symbol>().map_err(|_| ());
        let symbol = match (earlier.get(source), mapped) {
            (Some(symbol), _) => symbol.parse().map_err(|_| ()),
            (None, Some(m)) if !m.substitute || taken.insert(m.symbol.to_string()) => Ok(m.symbol),
            _ => own(),
        };
        let contract = symbols::contract(source);
        let target = symbol.map(|symbol| Target {
            substitute: substitute && symbol.to_string() != source,
            symbol,
            point: point_value(
                by_source[source].iter().copied(),
                contract.flatten().unwrap_or(Decimal::ONE),
                contract.is_some(),
            ),
            contract: contract.is_some(),
        });
        out.insert(source.to_owned(), target);
    }
    out
}

/// The symbols of open positions that get no live prices.
async fn unpriced(state: &AppState, user: Uuid, engine: &Engine) -> HashSet<Symbol> {
    let open: Vec<Symbol> = engine
        .account()
        .positions()
        .map(|p| p.symbol.clone())
        .collect();
    let checked = open.iter().take(MAX_OPEN).cloned();
    let mut out: HashSet<Symbol> = stream::iter(checked)
        .map(|symbol| async move {
            let priced = state.paper.instrument(user, &symbol).await.is_ok();
            (!priced).then_some(symbol)
        })
        .buffer_unordered(8)
        .filter_map(|s| async move { s })
        .collect()
        .await;
    out.extend(open.into_iter().skip(MAX_OPEN));
    out
}

fn summarise(
    report: &mut PaperImportReport,
    before: &Engine,
    plan: &ImportPlan,
    mapped: &[ImportOrder],
    symbols: &HashMap<String, Result<Target, ()>>,
) {
    let after = plan.engine.account();
    report.orders = count(plan.imported.len());
    report.balance_before = before.account().balance().normalize();
    report.balance_after = after.balance().normalize();
    report.realized_pnl =
        (after.stats().realized_pnl - before.account().stats().realized_pnl).normalize();
    report.commission =
        (after.stats().commission - before.account().stats().commission).normalize();
    report.first_at = plan.imported.first().map(|i| i.filled_at);
    report.last_at = plan.imported.last().map(|i| i.filled_at);
    report.positions = after
        .positions()
        .map(|p| PaperImportPosition {
            symbol: p.symbol.to_string(),
            quantity: p.quantity.normalize(),
            average_price: p.average_price.normalize(),
        })
        .collect();

    let source_of: HashMap<&str, &str> = mapped
        .iter()
        .map(|o| (o.order.key.as_str(), o.order.symbol.as_str()))
        .collect();
    let mut rows: HashMap<&str, PaperImportSymbol> = HashMap::new();
    for i in &plan.imported {
        let Some(source) = source_of.get(i.key.as_str()) else {
            continue;
        };
        let Some(Ok(target)) = symbols.get(*source) else {
            continue;
        };
        let row = rows.entry(source).or_insert_with(|| PaperImportSymbol {
            source: (*source).to_owned(),
            symbol: target.symbol.to_string(),
            substitute: target.substitute,
            orders: 0,
            realized_pnl: Decimal::ZERO,
            multiplier: after.spec(&target.symbol).multiplier.normalize(),
            multiplier_from_file: target.point.source == PointSource::File,
        });
        row.orders += 1;
        row.realized_pnl += i.fill.realized_pnl;
    }
    let mut rows: Vec<_> = rows.into_values().collect();
    rows.sort_by(|a, b| {
        b.orders
            .cmp(&a.orders)
            .then_with(|| a.source.cmp(&b.source))
    });
    rows.truncate(MAX_LISTED);
    for row in &mut rows {
        row.realized_pnl = row.realized_pnl.normalize();
    }
    report.symbols = rows;
}

/// What the user should know before confirming.
fn warnings(
    history: &OrderHistory,
    symbols: &HashMap<String, Result<Target, ()>>,
    report: &PaperImportReport,
    engine: &Engine,
) -> Vec<String> {
    let mut out = Vec::new();
    for assumption in &history.assumptions {
        out.push(match assumption {
            Assumption::DecimalDot(n) => {
                format!("Numbers such as {n} were read with a dot before the decimals.")
            }
            Assumption::DecimalComma(n) => {
                format!("Numbers such as {n} were read with a comma before the decimals.")
            }
            Assumption::MonthFirst(d) => {
                format!("Dates such as {d} were read as month/day/year.")
            }
        });
    }
    let imported = |pick: &dyn Fn(&PaperImportSymbol, &Target) -> bool| {
        let names: Vec<&str> = report
            .symbols
            .iter()
            .filter(|s| {
                symbols
                    .get(&s.source)
                    .and_then(|t| t.as_ref().ok())
                    .is_some_and(|t| pick(s, t))
            })
            .map(|s| s.source.as_str())
            .collect();
        match names.len() {
            0 => None,
            1..=5 => Some(names.join(", ")),
            n => Some(format!("{} and {} more", names[..5].join(", "), n - 5)),
        }
    };
    if let Some(names) = imported(&|s, t| s.multiplier_from_file && !t.contract) {
        out.push(format!(
            "{names}: quoted in another currency. Amounts are converted at one rate taken from the \
             file, so profits can differ a little from the original."
        ));
    }
    if let Some(names) = imported(&|s, t| s.multiplier_from_file && t.contract) {
        out.push(format!(
            "{names}: the contract value was computed from the margins in the file."
        ));
    }
    if let Some(names) = imported(&|s, t| {
        t.contract && !s.multiplier_from_file && symbols::contract(&s.source) == Some(None)
    }) {
        out.push(format!(
            "{names}: the contract value is unknown; one point counts as 1 {}.",
            report.currency
        ));
    }
    if !history.has_margins {
        out.push(
            "The file has no margins, so a position opened before its first line cannot be told \
             apart: its closing order is read as opening a new position."
                .into(),
        );
    }
    if engine.account().should_liquidate(engine.marks()) {
        out.push(
            "The open positions need more margin than this balance covers: the account would be \
             liquidated with the next price. Raise the starting balance."
                .into(),
        );
    }
    out
}

fn list_issues(report: &mut PaperImportReport, mut issues: Vec<LineIssue>) {
    issues.sort_by_key(|i| i.line);
    report.skipped_total = count(issues.len());
    report.skipped = issues
        .into_iter()
        .take(MAX_LISTED)
        .map(|i| SkippedLine {
            line: i.line,
            text: shown(&i.symbol),
            reason: i.reason,
        })
        .collect();
}

enum Committed {
    /// There was nothing to import.
    Nothing,
    /// The user's accounts changed since the import was prepared.
    Stale,
    Done(Box<AccountView>),
}

/// Persists a prepared import.
async fn commit(state: &AppState, user: Uuid, file: &File, built: &Built) -> ApiResult<Committed> {
    let Some(plan) = built.plan.as_ref().filter(|p| !p.imported.is_empty()) else {
        return Ok(Committed::Nothing);
    };
    let mut engine = plan.engine.clone();
    let events = engine.take_events();

    if let Some((id, seq)) = built.existing {
        let (slot, mut live) = state.paper.lock_account(user, id).await?;
        if live.engine.account().last_seq() != seq {
            return Ok(Committed::Stale);
        }
        let mut tx = state.db.begin().await?;
        if !insert_orders(&mut tx, user, id, built, plan).await? {
            return Ok(Committed::Stale);
        }
        persist(&mut *tx, id, &events).await?;
        tx.commit().await?;
        state.paper.replace_engine(&slot, &mut live, engine);
        drop(live);
        let view = state.paper.view(user, id).await?;
        return Ok(Committed::Done(Box::new(view)));
    }

    let name = validate_name(file.name.as_deref().unwrap_or_default())?;
    let mut tx = state.db.begin().await?;
    let (id, created_at) = insert_account(&mut tx, user, &name).await?;
    if !insert_orders(&mut tx, user, id, built, plan).await? {
        return Ok(Committed::Stale);
    }
    persist(&mut *tx, id, &events).await?;
    tx.commit().await?;
    state.paper.insert(id, user, name, created_at, engine);
    let view = state.paper.start_account(user, id).await?;
    Ok(Committed::Done(Box::new(view)))
}

/// Remembers the imported orders. `false`: another import was faster.
async fn insert_orders(
    tx: &mut sqlx::PgConnection,
    user: Uuid,
    account: Uuid,
    built: &Built,
    plan: &ImportPlan,
) -> ApiResult<bool> {
    let mut keys = Vec::with_capacity(plan.imported.len());
    let mut sources = Vec::with_capacity(plan.imported.len());
    let mut symbols = Vec::with_capacity(plan.imported.len());
    let mut ids = Vec::with_capacity(plan.imported.len());
    for (i, pair) in plan.imported.iter().zip(&built.pairs) {
        keys.push(pair.key.clone());
        sources.push(pair.source.clone());
        symbols.push(i.fill.symbol.to_string());
        ids.push(i64::try_from(i.order_id.0).map_err(ApiError::internal)?);
    }
    let inserted = sqlx::query!(
        "INSERT INTO paper_imported_orders (user_id, account_id, external_id, source_symbol, symbol, order_id) SELECT $1, $2, * FROM UNNEST($3::text[], $4::text[], $5::text[], $6::bigint[]) ON CONFLICT DO NOTHING",
        user,
        account,
        &keys,
        &sources,
        &symbols,
        &ids,
    )
    .execute(tx)
    .await?
    .rows_affected();
    Ok(inserted == keys.len() as u64)
}

fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

fn invalid(field: &'static str, message: impl Into<String>) -> ApiError {
    ApiError::Validation(vec![FieldError {
        field,
        message: message.into(),
    }])
}
