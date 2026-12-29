//! Paper trading endpoints under `/api/v1/paper`.

use axum::{
    Json,
    body::Bytes,
    extract::{Path, State},
    http::StatusCode,
};
use candela_model::Symbol;
use candela_paper::{
    AccountConfig, Engine, EventRecord, Fill, Order, OrderModify, OrderRequest, PositionView,
    SymbolSpec, price_from_f64,
};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use super::{AccountView, MAX_ACCOUNTS_PER_USER, engine_error, persist, record, schema};
use crate::{
    AppState,
    auth::AuthUser,
    error::{ApiError, ApiResult, FieldError, Problem},
    extract::{ApiJson, ApiQuery},
    journal::orders as journal_orders,
    market::now_ms,
};

/// Longest account name.
pub const MAX_NAME_CHARS: usize = 64;
/// Longest order tag and deposit/withdrawal note.
pub const MAX_NOTE_CHARS: usize = 200;
/// Default and largest page of `/fills` and `/events`.
pub const DEFAULT_PAGE: i64 = 100;
pub const MAX_PAGE: i64 = 500;

/// UTC milliseconds of a database timestamp.
pub(crate) fn ms(t: time::OffsetDateTime) -> i64 {
    i64::try_from(t.unix_timestamp_nanos() / 1_000_000).unwrap_or(i64::MAX)
}

fn invalid(field: &'static str, message: impl Into<String>) -> ApiError {
    ApiError::Validation(vec![FieldError {
        field,
        message: message.into(),
    }])
}

pub(crate) fn validate_name(name: &str) -> ApiResult<String> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > MAX_NAME_CHARS {
        return Err(invalid(
            "name",
            format!("must be 1–{MAX_NAME_CHARS} characters"),
        ));
    }
    if name.chars().any(char::is_control) {
        return Err(invalid("name", "must not contain control characters"));
    }
    Ok(name.to_owned())
}

pub(crate) fn validate_config(config: &AccountConfig) -> ApiResult<()> {
    let c = &config.currency;
    if c.is_empty()
        || c.len() > 10
        || !c
            .chars()
            .all(|ch| ch.is_ascii_uppercase() || ch.is_ascii_digit())
    {
        return Err(invalid(
            "config.currency",
            "must be 1–10 characters A-Z or 0-9, e.g. USD",
        ));
    }
    config.validate().map_err(engine_error)
}

fn validate_note(field: &'static str, note: Option<&str>) -> ApiResult<()> {
    if note.is_some_and(|n| n.chars().count() > MAX_NOTE_CHARS) {
        return Err(invalid(
            field,
            format!("at most {MAX_NOTE_CHARS} characters"),
        ));
    }
    Ok(())
}

fn is_unique_violation(err: &sqlx::Error) -> bool {
    matches!(err, sqlx::Error::Database(e) if e.is_unique_violation())
}

// ---- Accounts ----

/// A new paper account.
#[derive(Debug, Deserialize, ToSchema)]
#[schema(as = PaperAccountCreate)]
pub struct CreateAccount {
    /// 1–64 characters, unique per user (case-insensitive).
    #[schema(example = "Swing")]
    pub name: String,
    #[schema(value_type = schema::AccountConfigSchema)]
    pub config: AccountConfig,
}

/// Your paper accounts with their current state, oldest first.
#[utoipa::path(get, path = "/api/v1/paper/accounts", tag = "paper", operation_id = "list_paper_accounts",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "Accounts", body = [AccountView]),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = "application/problem+json"),
    ))]
pub async fn list_accounts(
    State(state): State<AppState>,
    user: AuthUser,
) -> ApiResult<Json<Vec<AccountView>>> {
    Ok(Json(state.paper.list(user.user_id).await?))
}

/// Open a paper account.
#[utoipa::path(post, path = "/api/v1/paper/accounts", tag = "paper", operation_id = "create_paper_account",
    security(("bearer" = [])),
    request_body = CreateAccount,
    responses(
        (status = 201, description = "Created", body = AccountView),
        (status = 400, description = "`bad_request`", body = Problem, content_type = "application/problem+json"),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`name_taken`", body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "`validation_failed`, or `limit_reached` (20 accounts per user)", body = Problem, content_type = "application/problem+json"),
    ))]
pub async fn create_account(
    State(state): State<AppState>,
    user: AuthUser,
    ApiJson(req): ApiJson<CreateAccount>,
) -> ApiResult<(StatusCode, Json<AccountView>)> {
    let name = validate_name(&req.name)?;
    validate_config(&req.config)?;
    let mut engine = Engine::new(req.config, now_ms()).map_err(engine_error)?;

    let mut tx = state.db.begin().await?;
    let (id, created_at) = insert_account(&mut tx, user.user_id, &name).await?;
    persist(&mut *tx, id, &engine.take_events()).await?;
    tx.commit().await?;

    let view = AccountView {
        id,
        name: name.clone(),
        created_at,
        config: engine.account().config().clone(),
        summary: engine.summary(),
        positions: Vec::new(),
        orders: Vec::new(),
    };
    state
        .paper
        .insert(id, user.user_id, name, created_at, engine);
    Ok((StatusCode::CREATED, Json(view)))
}

/// Adds the row of a new account: its id and creation time. Fails with
/// `limit_reached` or `name_taken`; the caller persists the opening events in
/// the same transaction.
pub(crate) async fn insert_account(
    tx: &mut PgConnection,
    user: Uuid,
    name: &str,
) -> ApiResult<(Uuid, i64)> {
    // Serialises concurrent creations of one user, so the limit holds.
    sqlx::query!(
        "SELECT pg_advisory_xact_lock(hashtextextended($1::uuid::text, 7))",
        user
    )
    .execute(&mut *tx)
    .await?;
    let count = sqlx::query_scalar!(
        r#"SELECT count(*) AS "count!" FROM paper_accounts WHERE user_id = $1"#,
        user
    )
    .fetch_one(&mut *tx)
    .await?;
    if count >= MAX_ACCOUNTS_PER_USER {
        return Err(ApiError::LimitReached(format!(
            "at most {MAX_ACCOUNTS_PER_USER} paper accounts per user"
        )));
    }
    let row = sqlx::query!(
        "INSERT INTO paper_accounts (user_id, name) VALUES ($1, $2) RETURNING id, created_at",
        user,
        name
    )
    .fetch_one(&mut *tx)
    .await
    .map_err(|e| {
        if is_unique_violation(&e) {
            ApiError::NameTaken
        } else {
            e.into()
        }
    })?;
    Ok((row.id, ms(row.created_at)))
}

/// One paper account with its state (balance, equity, margin, P&L,
/// positions and open orders).
#[utoipa::path(get, path = "/api/v1/paper/accounts/{id}", tag = "paper", operation_id = "get_paper_account",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Account id")),
    responses(
        (status = 200, description = "Account", body = AccountView),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "`not_found`", body = Problem, content_type = "application/problem+json"),
    ))]
pub async fn get_account(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<AccountView>> {
    Ok(Json(state.paper.view(user.user_id, id).await?))
}

/// Rename and/or reconfigure.
#[derive(Debug, Deserialize, ToSchema)]
#[schema(as = PaperAccountUpdate)]
pub struct UpdateAccount {
    pub name: Option<String>,
    /// Replaces the whole configuration. Takes effect for the next fills and
    /// prices; `starting_balance` only matters for the next reset.
    #[schema(value_type = Option<schema::AccountConfigSchema>)]
    pub config: Option<AccountConfig>,
}

/// Rename an account and/or change its configuration.
#[utoipa::path(patch, path = "/api/v1/paper/accounts/{id}", tag = "paper", operation_id = "update_paper_account",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Account id")),
    request_body = UpdateAccount,
    responses(
        (status = 200, description = "Updated account", body = AccountView),
        (status = 400, description = "`bad_request`", body = Problem, content_type = "application/problem+json"),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "`not_found`", body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`name_taken`", body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "`validation_failed`", body = Problem, content_type = "application/problem+json"),
    ))]
pub async fn update_account(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    ApiJson(req): ApiJson<UpdateAccount>,
) -> ApiResult<Json<AccountView>> {
    let name = req.name.as_deref().map(validate_name).transpose()?;
    if let Some(config) = &req.config {
        validate_config(config)?;
    }
    let (slot, mut live) = state.paper.lock_account(user.user_id, id).await?;
    if let Some(name) = name {
        sqlx::query!(
            "UPDATE paper_accounts SET name = $2, updated_at = now() WHERE id = $1",
            id,
            name
        )
        .execute(&state.db)
        .await
        .map_err(|e| {
            if is_unique_violation(&e) {
                ApiError::NameTaken
            } else {
                e.into()
            }
        })?;
        live.name = name;
    }
    if let Some(config) = req.config {
        let now = live.clock();
        let result = live.engine.set_config(config, now);
        state.paper.commit(&slot, &mut live).await?;
        result.map_err(engine_error)?;
    }
    state.paper.push_state(&slot, &mut live, true);
    Ok(Json(live.view(slot.id)))
}

/// Delete an account and its history. Journal entries that reference it
/// are kept without the account and fill references.
#[utoipa::path(delete, path = "/api/v1/paper/accounts/{id}", tag = "paper", operation_id = "delete_paper_account",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Account id")),
    responses(
        (status = 204, description = "Deleted"),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "`not_found`", body = Problem, content_type = "application/problem+json"),
    ))]
pub async fn delete_account(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> ApiResult<StatusCode> {
    let (slot, mut live) = state.paper.lock_account(user.user_id, id).await?;
    let mut tx = state.db.begin().await?;
    sqlx::query!(
        "UPDATE journal_entries SET fill_ids = '{}', order_ids = '{}' WHERE account_id = $1",
        id
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query!(
        "DELETE FROM paper_accounts WHERE id = $1 AND user_id = $2",
        id,
        user.user_id
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    state.paper.remove(&slot, &mut live);
    Ok(StatusCode::NO_CONTENT)
}

/// Reset to a starting balance.
#[derive(Debug, Default, Deserialize, ToSchema)]
#[schema(as = PaperReset)]
pub struct ResetRequest {
    /// Default: the configured `starting_balance`.
    #[schema(value_type = Option<String>, example = "25000")]
    pub starting_balance: Option<Decimal>,
}

/// Reset an account: close nothing, just drop every position and open order
/// and set the balance. Fill and order ids keep counting up.
#[utoipa::path(post, path = "/api/v1/paper/accounts/{id}/reset", tag = "paper", operation_id = "reset_paper_account",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Account id")),
    request_body(content = ResetRequest, description = "Optional; an empty body resets to the configured starting balance"),
    responses(
        (status = 200, description = "Account after the reset", body = AccountView),
        (status = 400, description = "`bad_request`", body = Problem, content_type = "application/problem+json"),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "`not_found`", body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "`validation_failed`", body = Problem, content_type = "application/problem+json"),
    ))]
pub async fn reset_account(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    body: Bytes,
) -> ApiResult<Json<AccountView>> {
    let req: ResetRequest = if body.iter().all(u8::is_ascii_whitespace) {
        ResetRequest::default()
    } else {
        serde_json::from_slice(&body).map_err(|_| ApiError::BadRequest)?
    };
    let (slot, mut live) = state.paper.lock_account(user.user_id, id).await?;
    let now = live.clock();
    let result = live.engine.reset(req.starting_balance, now);
    state.paper.commit(&slot, &mut live).await?;
    result.map_err(engine_error)?;
    Ok(Json(live.view(slot.id)))
}

/// A deposit or withdrawal.
#[derive(Debug, Deserialize, ToSchema)]
#[schema(as = PaperBalanceChange)]
pub struct BalanceChange {
    /// Positive amount.
    #[schema(value_type = String, example = "1000")]
    pub amount: Decimal,
    /// Up to 200 characters.
    pub note: Option<String>,
}

/// Add money to an account.
#[utoipa::path(post, path = "/api/v1/paper/accounts/{id}/deposit", tag = "paper", operation_id = "deposit_paper_account",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Account id")),
    request_body = BalanceChange,
    responses(
        (status = 200, description = "Account after the deposit", body = AccountView),
        (status = 400, description = "`bad_request`", body = Problem, content_type = "application/problem+json"),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "`not_found`", body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "`validation_failed`", body = Problem, content_type = "application/problem+json"),
    ))]
pub async fn deposit(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    ApiJson(req): ApiJson<BalanceChange>,
) -> ApiResult<Json<AccountView>> {
    adjust(state, user, id, req, true).await
}

/// Take money out of an account: at most the balance and the free margin.
#[utoipa::path(post, path = "/api/v1/paper/accounts/{id}/withdraw", tag = "paper", operation_id = "withdraw_paper_account",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Account id")),
    request_body = BalanceChange,
    responses(
        (status = 200, description = "Account after the withdrawal", body = AccountView),
        (status = 400, description = "`bad_request`", body = Problem, content_type = "application/problem+json"),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "`not_found`", body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "`validation_failed` or `insufficient_funds`", body = Problem, content_type = "application/problem+json"),
    ))]
pub async fn withdraw(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    ApiJson(req): ApiJson<BalanceChange>,
) -> ApiResult<Json<AccountView>> {
    adjust(state, user, id, req, false).await
}

async fn adjust(
    state: AppState,
    user: AuthUser,
    id: Uuid,
    req: BalanceChange,
    deposit: bool,
) -> ApiResult<Json<AccountView>> {
    validate_note("note", req.note.as_deref())?;
    let note = req.note.filter(|n| !n.trim().is_empty());
    let (slot, mut live) = state.paper.lock_account(user.user_id, id).await?;
    let now = live.clock();
    let result = if deposit {
        live.engine.deposit(req.amount, note, now)
    } else {
        live.engine.withdraw(req.amount, note, now)
    };
    state.paper.commit(&slot, &mut live).await?;
    result.map_err(engine_error)?;
    Ok(Json(live.view(slot.id)))
}

// ---- Orders ----

/// Open orders of an account, oldest first.
#[utoipa::path(get, path = "/api/v1/paper/accounts/{id}/orders", tag = "paper", operation_id = "list_paper_orders",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Account id")),
    responses(
        (status = 200, description = "Open orders (filled and cancelled ones are in `/events`)", body = [schema::OrderSchema]),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "`not_found`", body = Problem, content_type = "application/problem+json"),
    ))]
pub async fn list_orders(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<Vec<Order>>> {
    let (_, live) = state.paper.lock_account(user.user_id, id).await?;
    Ok(Json(live.engine.account().orders().cloned().collect()))
}

/// Tick size of `symbol` as `user` trades it (multiplier 1: the gateway has
/// no contract multipliers yet; [`register`] keeps an imported one).
async fn spec_for(state: &AppState, user: Uuid, symbol: &Symbol) -> ApiResult<SymbolSpec> {
    let (_, instrument) = state.paper.instrument(user, symbol).await?;
    let tick_size = (instrument.tick_size.is_finite() && instrument.tick_size > 0.0)
        .then(|| price_from_f64(instrument.tick_size, None).ok())
        .flatten()
        .map(|t| t.normalize())
        .filter(|t| !t.is_zero());
    Ok(SymbolSpec {
        tick_size,
        multiplier: Decimal::ONE,
    })
}

/// Registers `spec` for `symbol` the first time the account trades it.
fn register(
    engine: &mut Engine,
    symbol: &Symbol,
    spec: SymbolSpec,
    time: i64,
) -> Result<(), candela_paper::Error> {
    let account = engine.account();
    let unused =
        account.position(symbol).is_none() && !account.orders().any(|o| o.symbol == *symbol);
    // A contract size the account already has came with imported trades; the
    // gateway knows none.
    let spec = SymbolSpec {
        multiplier: account.spec(symbol).multiplier,
        ..spec
    };
    if unused && account.spec(symbol) != spec {
        engine.register_symbol(symbol.clone(), spec, time)?;
    }
    Ok(())
}

fn check_request(req: &OrderRequest) -> ApiResult<()> {
    validate_note("tag", req.tag.as_deref())
}

/// Place an order. Market orders fill at the next trade the server sees;
/// other orders rest until the price reaches them. With a `bracket`, the
/// take-profit and stop-loss legs are created when the entry fills.
#[utoipa::path(post, path = "/api/v1/paper/accounts/{id}/orders", tag = "paper", operation_id = "place_paper_order",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Account id")),
    request_body = schema::PlaceOrderSchema,
    responses(
        (status = 201, description = "The accepted order", body = schema::OrderSchema),
        (status = 400, description = "`bad_request`", body = Problem, content_type = "application/problem+json"),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "`not_found` or `unknown_symbol`", body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "`validation_failed` (fields `quantity`, `price`, `bracket`, `tag`, `symbol`, `journal.title`, `journal.notes`) or `order_rejected` (e.g. reduce-only without a position, or not enough margin)", body = Problem, content_type = "application/problem+json"),
        (status = 502, description = "`provider_error` while looking up the symbol", body = Problem, content_type = "application/problem+json"),
    ))]
pub async fn place_order(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    ApiJson(body): ApiJson<PlaceOrder>,
) -> ApiResult<(StatusCode, Json<Order>)> {
    let PlaceOrder {
        order: req,
        journal,
    } = body;
    check_request(&req)?;
    if let Some(note) = &journal {
        journal_orders::check(note)?;
    }
    state.paper.slot(user.user_id, id).await?;
    let spec = spec_for(&state, user.user_id, &req.symbol).await?;
    let (slot, mut live) = state.paper.lock_account(user.user_id, id).await?;
    let now = live.clock();
    let symbol = req.symbol.clone();
    let result = register(&mut live.engine, &symbol, spec, now)
        .and_then(|()| live.engine.place_order(req, now));
    state.paper.commit(&slot, &mut live).await?;
    let order_id = result.map_err(engine_error)?;
    let order = live
        .engine
        .account()
        .order(order_id)
        .cloned()
        .ok_or_else(|| ApiError::internal(anyhow::anyhow!("order {order_id} vanished")))?;
    if let Some(note) = journal {
        // Before the account is unlocked, so no fill of the order can come first.
        journal_orders::create(&state.db, user.user_id, id, &order, note).await?;
    }
    Ok((StatusCode::CREATED, Json(order)))
}

/// An order, optionally with a journal note.
#[derive(Debug, Deserialize)]
pub struct PlaceOrder {
    #[serde(flatten)]
    order: OrderRequest,
    #[serde(default)]
    journal: Option<journal_orders::OrderNote>,
}

/// Two orders, one cancels (reduces) the other.
#[derive(Debug, Deserialize, ToSchema)]
#[schema(as = PaperOcoRequest)]
pub struct OcoRequest {
    /// Exactly two orders.
    #[schema(value_type = Vec<schema::OrderRequestSchema>, min_items = 2, max_items = 2)]
    pub orders: Vec<OrderRequest>,
}

/// Place an OCO pair: a fill of one order reduces the other by the filled
/// quantity (cancelling it when nothing is left).
#[utoipa::path(post, path = "/api/v1/paper/accounts/{id}/oco", tag = "paper", operation_id = "place_paper_oco",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Account id")),
    request_body = OcoRequest,
    responses(
        (status = 201, description = "Both accepted orders", body = [schema::OrderSchema]),
        (status = 400, description = "`bad_request`", body = Problem, content_type = "application/problem+json"),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "`not_found` or `unknown_symbol`", body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "`validation_failed` or `order_rejected`", body = Problem, content_type = "application/problem+json"),
        (status = 502, description = "`provider_error` while looking up a symbol", body = Problem, content_type = "application/problem+json"),
    ))]
pub async fn place_oco(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    ApiJson(req): ApiJson<OcoRequest>,
) -> ApiResult<(StatusCode, Json<Vec<Order>>)> {
    let Ok([first, second]) = <[OrderRequest; 2]>::try_from(req.orders) else {
        return Err(invalid("orders", "exactly two orders"));
    };
    check_request(&first)?;
    check_request(&second)?;
    state.paper.slot(user.user_id, id).await?;
    let spec_a = spec_for(&state, user.user_id, &first.symbol).await?;
    let spec_b = spec_for(&state, user.user_id, &second.symbol).await?;
    let (slot, mut live) = state.paper.lock_account(user.user_id, id).await?;
    let now = live.clock();
    let (sym_a, sym_b) = (first.symbol.clone(), second.symbol.clone());
    let result = register(&mut live.engine, &sym_a, spec_a, now)
        .and_then(|()| {
            if sym_b == sym_a {
                Ok(())
            } else {
                register(&mut live.engine, &sym_b, spec_b, now)
            }
        })
        .and_then(|()| live.engine.place_oco(first, second, now));
    state.paper.commit(&slot, &mut live).await?;
    let (a, b) = result.map_err(engine_error)?;
    let orders = [a, b]
        .iter()
        .filter_map(|id| live.engine.account().order(*id).cloned())
        .collect();
    Ok((StatusCode::CREATED, Json(orders)))
}

/// Change quantity and/or prices of an open order.
#[utoipa::path(patch, path = "/api/v1/paper/accounts/{id}/orders/{order_id}", tag = "paper", operation_id = "modify_paper_order",
    security(("bearer" = [])),
    params(
        ("id" = Uuid, Path, description = "Account id"),
        ("order_id" = u64, Path, description = "Order id"),
    ),
    request_body = schema::OrderModifySchema,
    responses(
        (status = 200, description = "The modified order", body = schema::OrderSchema),
        (status = 400, description = "`bad_request`", body = Problem, content_type = "application/problem+json"),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "`not_found`: no such account or open order", body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "`validation_failed` (fields `quantity`, `price`, `order`)", body = Problem, content_type = "application/problem+json"),
    ))]
pub async fn modify_order(
    State(state): State<AppState>,
    user: AuthUser,
    Path((id, order_id)): Path<(Uuid, u64)>,
    ApiJson(req): ApiJson<OrderModify>,
) -> ApiResult<Json<Order>> {
    let order_id = candela_paper::OrderId(order_id);
    let (slot, mut live) = state.paper.lock_account(user.user_id, id).await?;
    let now = live.clock();
    let result = live.engine.modify_order(order_id, req, now);
    state.paper.commit(&slot, &mut live).await?;
    result.map_err(engine_error)?;
    live.engine
        .account()
        .order(order_id)
        .cloned()
        .map(Json)
        .ok_or(ApiError::NotFound)
}

/// Cancel an open order. Bracket legs that already exist stay.
#[utoipa::path(delete, path = "/api/v1/paper/accounts/{id}/orders/{order_id}", tag = "paper", operation_id = "cancel_paper_order",
    security(("bearer" = [])),
    params(
        ("id" = Uuid, Path, description = "Account id"),
        ("order_id" = u64, Path, description = "Order id"),
    ),
    responses(
        (status = 204, description = "Cancelled"),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "`not_found`: no such account or open order", body = Problem, content_type = "application/problem+json"),
    ))]
pub async fn cancel_order(
    State(state): State<AppState>,
    user: AuthUser,
    Path((id, order_id)): Path<(Uuid, u64)>,
) -> ApiResult<StatusCode> {
    let (slot, mut live) = state.paper.lock_account(user.user_id, id).await?;
    let now = live.clock();
    let result = live
        .engine
        .cancel_order(candela_paper::OrderId(order_id), now);
    state.paper.commit(&slot, &mut live).await?;
    result.map_err(engine_error)?;
    Ok(StatusCode::NO_CONTENT)
}

// ---- Positions ----

/// Open positions valued at the last prices.
#[utoipa::path(get, path = "/api/v1/paper/accounts/{id}/positions", tag = "paper", operation_id = "list_paper_positions",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Account id")),
    responses(
        (status = 200, description = "Positions", body = [schema::PositionViewSchema]),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "`not_found`", body = Problem, content_type = "application/problem+json"),
    ))]
pub async fn list_positions(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<Vec<PositionView>>> {
    let (_, live) = state.paper.lock_account(user.user_id, id).await?;
    Ok(Json(live.engine.positions()))
}

/// Close a position with a reduce-only market order (fills at the next trade).
#[utoipa::path(post, path = "/api/v1/paper/accounts/{id}/positions/{symbol}/close", tag = "paper", operation_id = "close_paper_position",
    security(("bearer" = [])),
    params(
        ("id" = Uuid, Path, description = "Account id"),
        ("symbol" = String, Path, description = "`PROVIDER:TICKER`", example = "BINANCE:BTCUSDT"),
    ),
    responses(
        (status = 201, description = "The closing order", body = schema::OrderSchema),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "`not_found`: no such account or no position in the symbol", body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "`validation_failed`: bad symbol", body = Problem, content_type = "application/problem+json"),
    ))]
pub async fn close_position(
    State(state): State<AppState>,
    user: AuthUser,
    Path((id, symbol)): Path<(Uuid, String)>,
) -> ApiResult<(StatusCode, Json<Order>)> {
    let symbol: Symbol = symbol
        .parse()
        .map_err(|_| invalid("symbol", "expected PROVIDER:TICKER"))?;
    let (slot, mut live) = state.paper.lock_account(user.user_id, id).await?;
    let now = live.clock();
    let result = live.engine.close_position(&symbol, now);
    state.paper.commit(&slot, &mut live).await?;
    let order_id = result.map_err(engine_error)?.ok_or(ApiError::NotFound)?;
    live.engine
        .account()
        .order(order_id)
        .cloned()
        .map(|o| (StatusCode::CREATED, Json(o)))
        .ok_or_else(|| ApiError::internal(anyhow::anyhow!("order {order_id} vanished")))
}

// ---- History ----

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct PageQuery {
    /// Only entries with `seq` below this (the previous page's `next_before`).
    pub before: Option<i64>,
    /// Page size, default 100, max 500.
    pub limit: Option<i64>,
}

impl PageQuery {
    fn bounds(&self) -> ApiResult<(i64, i64)> {
        let limit = self.limit.unwrap_or(DEFAULT_PAGE);
        if !(1..=MAX_PAGE).contains(&limit) {
            return Err(invalid(
                "limit",
                format!("must be between 1 and {MAX_PAGE}"),
            ));
        }
        Ok((self.before.unwrap_or(i64::MAX), limit))
    }
}

fn next_before(len: usize, limit: i64, last_seq: Option<u64>) -> Option<u64> {
    (i64::try_from(len).unwrap_or(i64::MAX) == limit)
        .then_some(last_seq)
        .flatten()
}

/// A fill with its position in the log.
#[derive(Debug, Serialize, ToSchema)]
#[schema(as = PaperFill)]
pub struct FillRecord {
    /// Sequence number of the `filled` event.
    pub seq: u64,
    /// UTC ms (the trade time).
    pub time: i64,
    #[schema(value_type = schema::FillSchema)]
    pub fill: Fill,
}

/// A page of fills, newest first.
#[derive(Debug, Serialize, ToSchema)]
#[schema(as = PaperFillsPage)]
pub struct FillsPage {
    pub fills: Vec<FillRecord>,
    /// Pass as `before` for the next (older) page; absent on the last page.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_before: Option<u64>,
}

/// Fills of an account, newest first (also those before a reset).
#[utoipa::path(get, path = "/api/v1/paper/accounts/{id}/fills", tag = "paper", operation_id = "list_paper_fills",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Account id"), PageQuery),
    responses(
        (status = 200, description = "Fills", body = FillsPage),
        (status = 400, description = "`bad_request`", body = Problem, content_type = "application/problem+json"),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "`not_found`", body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "`validation_failed`", body = Problem, content_type = "application/problem+json"),
    ))]
pub async fn list_fills(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    ApiQuery(q): ApiQuery<PageQuery>,
) -> ApiResult<Json<FillsPage>> {
    let (before, limit) = q.bounds()?;
    state.paper.slot(user.user_id, id).await?;
    let rows = sqlx::query!(
        "SELECT seq, time, event FROM paper_events
         WHERE account_id = $1 AND event ->> 'type' = 'filled' AND seq < $2
         ORDER BY seq DESC LIMIT $3",
        id,
        before,
        limit
    )
    .fetch_all(&state.db)
    .await?;
    let mut fills = Vec::with_capacity(rows.len());
    for r in rows {
        let rec = record(r.seq, r.time, r.event)?;
        if let candela_paper::Event::Filled { fill } = rec.event {
            fills.push(FillRecord {
                seq: rec.seq,
                time: rec.time,
                fill,
            });
        }
    }
    let next_before = next_before(fills.len(), limit, fills.last().map(|f| f.seq));
    Ok(Json(FillsPage { fills, next_before }))
}

/// A page of the event log, newest first.
#[derive(Debug, Serialize, ToSchema)]
#[schema(as = PaperEventsPage)]
pub struct EventsPage {
    #[schema(value_type = Vec<schema::EventRecordSchema>)]
    pub events: Vec<EventRecord>,
    /// Pass as `before` for the next (older) page; absent on the last page.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_before: Option<u64>,
}

/// The account's event log, newest first: order history (accepted,
/// modified, cancelled with a reason), fills, deposits, resets, config
/// changes and liquidations.
#[utoipa::path(get, path = "/api/v1/paper/accounts/{id}/events", tag = "paper", operation_id = "list_paper_events",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Account id"), PageQuery),
    responses(
        (status = 200, description = "Events", body = EventsPage),
        (status = 400, description = "`bad_request`", body = Problem, content_type = "application/problem+json"),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "`not_found`", body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "`validation_failed`", body = Problem, content_type = "application/problem+json"),
    ))]
pub async fn list_events(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    ApiQuery(q): ApiQuery<PageQuery>,
) -> ApiResult<Json<EventsPage>> {
    let (before, limit) = q.bounds()?;
    state.paper.slot(user.user_id, id).await?;
    let events = sqlx::query!(
        "SELECT seq, time, event FROM paper_events
         WHERE account_id = $1 AND seq < $2
         ORDER BY seq DESC LIMIT $3",
        id,
        before,
        limit
    )
    .fetch_all(&state.db)
    .await?
    .into_iter()
    .map(|r| record(r.seq, r.time, r.event))
    .collect::<ApiResult<Vec<_>>>()?;
    let next_before = next_before(events.len(), limit, events.last().map(|e| e.seq));
    Ok(Json(EventsPage {
        events,
        next_before,
    }))
}
