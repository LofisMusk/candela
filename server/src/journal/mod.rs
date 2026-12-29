//! Trading journal: `/api/v1/journal/entries`.
//!
//! An entry may reference a paper account and some of its fills by
//! `(account, fill id)`; the engine never reuses fill ids, so the reference
//! stays valid across resets. Deleting the account keeps the entry but clears
//! both references.
//!
//! Entries carry image attachments ([`attachments`]), stored on the local data
//! volume ([`storage`]).

pub mod attachments;
pub mod orders;
pub mod storage;

use std::{cmp::Ordering, collections::HashSet};

use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Path, State},
    http::StatusCode,
    routing::get,
};
use candela_model::Symbol;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use crate::{
    AppState,
    auth::AuthUser,
    error::{ApiError, ApiResult, FieldError, Problem},
    extract::{ApiJson, ApiQuery},
    paper::handlers::ms,
};

pub const MAX_TITLE_CHARS: usize = 200;
pub const MAX_NOTES_CHARS: usize = 50_000;
pub const MAX_LABELS: usize = 20;
pub const MAX_LABEL_CHARS: usize = 40;
pub const MAX_SETUP_CHARS: usize = 100;
pub const MAX_FILLS: usize = 100;
pub const DEFAULT_LIMIT: i64 = 50;
pub const MAX_LIMIT: i64 = 200;
pub const MAX_OFFSET: i64 = 100_000;

/// Journal routes. `max_attachment_bytes` bounds upload request bodies.
pub fn router(max_attachment_bytes: u64) -> Router<AppState> {
    let upload_limit =
        usize::try_from(max_attachment_bytes.saturating_add(attachments::MULTIPART_OVERHEAD))
            .unwrap_or(usize::MAX);
    Router::new()
        .route("/journal/entries", get(list).post(create))
        .route(
            "/journal/entries/{id}",
            get(get_one).put(update).delete(delete),
        )
        .route(
            "/journal/entries/{id}/attachments",
            get(attachments::list)
                .post(attachments::upload)
                .layer(DefaultBodyLimit::max(upload_limit)),
        )
        .route(
            "/journal/entries/{id}/attachments/{attachment_id}",
            get(attachments::download).delete(attachments::delete),
        )
        .route("/journal/attachments/usage", get(attachments::usage_view))
}

/// Direction of the journalled trade.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = JournalSide)]
pub enum TradeSide {
    Long,
    Short,
}

impl TradeSide {
    fn as_str(self) -> &'static str {
        match self {
            Self::Long => "long",
            Self::Short => "short",
        }
    }

    fn opposite(self) -> Self {
        match self {
            Self::Long => Self::Short,
            Self::Short => Self::Long,
        }
    }

    fn parse(s: &str) -> Option<Self> {
        match s {
            "long" => Some(Self::Long),
            "short" => Some(Self::Short),
            _ => None,
        }
    }
}

/// A journal entry as stored.
#[derive(Debug, Serialize, ToSchema)]
#[schema(as = JournalEntry)]
pub struct Entry {
    pub id: Uuid,
    /// Paper account the entry refers to, if any.
    pub account_id: Option<Uuid>,
    /// Fill ids of `account_id`, ascending.
    pub fill_ids: Vec<u64>,
    /// `PROVIDER:TICKER`.
    #[schema(example = "BINANCE:BTCUSDT")]
    pub symbol: Option<String>,
    pub side: Option<TradeSide>,
    #[schema(example = "Breakout retest")]
    pub title: String,
    /// Markdown.
    pub notes: String,
    /// Lower-case, unique.
    #[schema(example = json!(["breakout", "btc"]))]
    pub tags: Vec<String>,
    /// 1–5.
    pub rating: Option<u8>,
    /// Setup label, e.g. `Bull flag`.
    pub setup: Option<String>,
    /// Mistake labels, e.g. `Moved stop`.
    pub mistakes: Vec<String>,
    /// UTC ms.
    pub created_at: i64,
    /// UTC ms.
    pub updated_at: i64,
    /// Image attachments, oldest first. Managed under `…/entries/{id}/attachments`.
    pub attachments: Vec<attachments::Attachment>,
}

/// A new entry, or the full replacement of one (`PUT`).
#[derive(Debug, Deserialize, ToSchema)]
#[schema(as = JournalEntryInput)]
pub struct EntryInput {
    /// One of your paper accounts. Required when `fill_ids` is not empty.
    pub account_id: Option<Uuid>,
    /// Up to 100 fill ids of `account_id`; each must exist.
    #[serde(default)]
    pub fill_ids: Vec<u64>,
    /// `PROVIDER:TICKER`. Default: the symbol of the first referenced fill.
    pub symbol: Option<String>,
    /// Default: from the first referenced fill (`buy` → `long`, `sell` → `short`).
    pub side: Option<TradeSide>,
    /// 1–200 characters.
    pub title: String,
    /// Markdown, up to 50 000 characters.
    #[serde(default)]
    pub notes: String,
    /// Up to 20 tags of 1–40 characters; stored lower-case, duplicates dropped.
    #[serde(default)]
    pub tags: Vec<String>,
    /// 1–5.
    pub rating: Option<i64>,
    /// Up to 100 characters.
    pub setup: Option<String>,
    /// Up to 20 labels of 1–40 characters; duplicates dropped.
    #[serde(default)]
    pub mistakes: Vec<String>,
}

/// Validated input, ready for SQL.
struct Clean {
    account_id: Option<Uuid>,
    fill_ids: Vec<i64>,
    symbol: Option<String>,
    side: Option<&'static str>,
    title: String,
    notes: String,
    tags: Vec<String>,
    rating: Option<i16>,
    setup: Option<String>,
    mistakes: Vec<String>,
}

struct EntryRow {
    id: Uuid,
    account_id: Option<Uuid>,
    fill_ids: Vec<i64>,
    symbol: Option<String>,
    side: Option<String>,
    title: String,
    notes: String,
    tags: Vec<String>,
    rating: Option<i16>,
    setup: Option<String>,
    mistakes: Vec<String>,
    created_at: OffsetDateTime,
    updated_at: OffsetDateTime,
}

impl From<EntryRow> for Entry {
    fn from(r: EntryRow) -> Self {
        Self {
            id: r.id,
            account_id: r.account_id,
            fill_ids: r
                .fill_ids
                .into_iter()
                .filter_map(|f| u64::try_from(f).ok())
                .collect(),
            symbol: r.symbol,
            side: r.side.as_deref().and_then(TradeSide::parse),
            title: r.title,
            notes: r.notes,
            tags: r.tags,
            rating: r.rating.and_then(|v| u8::try_from(v).ok()),
            setup: r.setup,
            mistakes: r.mistakes,
            created_at: ms(r.created_at),
            updated_at: ms(r.updated_at),
            attachments: Vec::new(),
        }
    }
}

/// Entries with their attachments filled in.
async fn with_attachments(
    state: &AppState,
    user: Uuid,
    rows: Vec<EntryRow>,
) -> ApiResult<Vec<Entry>> {
    let ids: Vec<Uuid> = rows.iter().map(|r| r.id).collect();
    let mut found = attachments::for_entries(&state.db, user, &ids).await?;
    Ok(rows
        .into_iter()
        .map(|r| {
            let mut e = Entry::from(r);
            e.attachments = found.remove(&e.id).unwrap_or_default();
            e
        })
        .collect())
}

async fn one_with_attachments(
    state: &AppState,
    user: Uuid,
    row: Option<EntryRow>,
) -> ApiResult<Json<Entry>> {
    let row = row.ok_or(ApiError::NotFound)?;
    with_attachments(state, user, vec![row])
        .await?
        .pop()
        .map(Json)
        .ok_or(ApiError::NotFound)
}

fn labels(
    field: &'static str,
    raw: Vec<String>,
    lowercase: bool,
    errors: &mut Vec<FieldError>,
) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for label in raw {
        let label = label.trim();
        let label = if lowercase {
            label.to_lowercase()
        } else {
            label.to_owned()
        };
        let chars = label.chars().count();
        if chars == 0 || chars > MAX_LABEL_CHARS || label.chars().any(char::is_control) {
            errors.push(FieldError {
                field,
                message: format!("each must be 1–{MAX_LABEL_CHARS} characters"),
            });
            return out;
        }
        if seen.insert(label.to_lowercase()) {
            out.push(label);
        }
    }
    if out.len() > MAX_LABELS {
        errors.push(FieldError {
            field,
            message: format!("at most {MAX_LABELS}"),
        });
    }
    out
}

async fn validate(state: &AppState, user: Uuid, input: EntryInput) -> ApiResult<Clean> {
    let mut errors = Vec::new();
    let mut err = |field: &'static str, message: String| errors.push(FieldError { field, message });

    let title = input.title.trim().to_owned();
    if title.is_empty() || title.chars().count() > MAX_TITLE_CHARS {
        err("title", format!("must be 1–{MAX_TITLE_CHARS} characters"));
    }
    if input.notes.chars().count() > MAX_NOTES_CHARS {
        err("notes", format!("at most {MAX_NOTES_CHARS} characters"));
    }
    let setup = input
        .setup
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty());
    if setup
        .as_ref()
        .is_some_and(|s| s.chars().count() > MAX_SETUP_CHARS)
    {
        err("setup", format!("at most {MAX_SETUP_CHARS} characters"));
    }
    let rating = match input.rating {
        None => None,
        Some(r @ 1..=5) => i16::try_from(r).ok(),
        Some(_) => {
            err("rating", "must be between 1 and 5".into());
            None
        }
    };
    let mut symbol = match input.symbol.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(raw) => match raw.parse::<Symbol>() {
            Ok(s) => Some(s.to_string()),
            Err(_) => {
                err("symbol", "expected PROVIDER:TICKER".into());
                None
            }
        },
    };
    let mut fill_ids: Vec<i64> = input
        .fill_ids
        .iter()
        .filter_map(|&f| i64::try_from(f).ok())
        .collect();
    fill_ids.sort_unstable();
    fill_ids.dedup();
    if fill_ids.len() > MAX_FILLS {
        err("fill_ids", format!("at most {MAX_FILLS}"));
    }
    if fill_ids.iter().any(|&f| f < 1) {
        err("fill_ids", "fill ids start at 1".into());
    }
    if !fill_ids.is_empty() && input.account_id.is_none() {
        err("fill_ids", "fills need an `account_id`".into());
    }
    let tags = labels("tags", input.tags, true, &mut errors);
    let mistakes = labels("mistakes", input.mistakes, false, &mut errors);
    if !errors.is_empty() {
        return Err(ApiError::Validation(errors));
    }

    let mut side = input.side;
    if let Some(account) = input.account_id {
        let owned = sqlx::query_scalar!(
            r#"SELECT EXISTS (SELECT 1 FROM paper_accounts WHERE id = $1 AND user_id = $2) AS "owned!""#,
            account,
            user
        )
        .fetch_one(&state.db)
        .await?;
        if !owned {
            return Err(ApiError::Validation(vec![FieldError {
                field: "account_id",
                message: "unknown paper account".into(),
            }]));
        }
        if !fill_ids.is_empty() {
            let found = sqlx::query!(
                r#"SELECT (event -> 'fill' ->> 'id')::bigint AS "id!",
                          event -> 'fill' ->> 'symbol' AS "symbol!",
                          event -> 'fill' ->> 'side' AS "side!",
                          event -> 'fill' ->> 'position_after' AS "position_after!"
                   FROM paper_events
                   WHERE account_id = $1 AND event ->> 'type' = 'filled'
                     AND (event -> 'fill' ->> 'id')::bigint = ANY($2)
                   ORDER BY 1"#,
                account,
                &fill_ids
            )
            .fetch_all(&state.db)
            .await?;
            if found.len() != fill_ids.len() {
                let known: HashSet<i64> = found.iter().map(|f| f.id).collect();
                let missing: Vec<String> = fill_ids
                    .iter()
                    .filter(|f| !known.contains(f))
                    .map(ToString::to_string)
                    .collect();
                return Err(ApiError::Validation(vec![FieldError {
                    field: "fill_ids",
                    message: format!("unknown fills: {}", missing.join(", ")),
                }]));
            }
            if let Some(first) = found.first() {
                symbol.get_or_insert_with(|| first.symbol.clone());
                side = side.or_else(|| trade_side(&first.side, &first.position_after));
            }
        }
    }

    Ok(Clean {
        account_id: input.account_id,
        fill_ids,
        symbol,
        side: side.map(TradeSide::as_str),
        title,
        notes: input.notes,
        tags,
        rating,
        setup,
        mistakes,
    })
}

/// The direction of the trade a fill belongs to, for an entry's default `side`.
///
/// It is the position's direction, not the fill's: a sell that closes (or
/// reduces) a long belongs to a long trade. A fill that leaves a position is
/// on that position's side (open, add, reduce, or the new side after a flip);
/// a fill that closes the position completely is on the side it closed, the
/// opposite of the fill's own side.
fn trade_side(fill_side: &str, position_after: &str) -> Option<TradeSide> {
    let fill = match fill_side {
        "buy" => TradeSide::Long,
        "sell" => TradeSide::Short,
        _ => return None,
    };
    let after: Decimal = position_after.parse().ok()?;
    Some(match after.cmp(&Decimal::ZERO) {
        Ordering::Greater => TradeSide::Long,
        Ordering::Less => TradeSide::Short,
        Ordering::Equal => fill.opposite(),
    })
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ListQuery {
    /// Only entries of this paper account.
    pub account_id: Option<Uuid>,
    /// Only entries of this symbol (`PROVIDER:TICKER`).
    pub symbol: Option<String>,
    /// Only entries with this tag (case-insensitive).
    pub tag: Option<String>,
    /// Created at or after (UTC ms).
    pub from: Option<i64>,
    /// Created before (UTC ms).
    pub to: Option<i64>,
    /// Page size, default 50, max 200.
    pub limit: Option<i64>,
    /// Entries to skip, default 0.
    pub offset: Option<i64>,
}

/// A page of entries, newest first.
#[derive(Debug, Serialize, ToSchema)]
#[schema(as = JournalPage)]
pub struct Page {
    pub entries: Vec<Entry>,
    /// Entries matching the filters (all pages).
    pub total: i64,
}

fn timestamp(field: &'static str, ms: Option<i64>) -> ApiResult<Option<OffsetDateTime>> {
    ms.map(|ms| {
        OffsetDateTime::from_unix_timestamp_nanos(i128::from(ms) * 1_000_000).map_err(|_| {
            ApiError::Validation(vec![FieldError {
                field,
                message: "timestamp out of range".into(),
            }])
        })
    })
    .transpose()
}

/// Your journal entries, newest first, with optional filters.
#[utoipa::path(get, path = "/api/v1/journal/entries", tag = "journal", operation_id = "list_journal_entries",
    security(("bearer" = [])),
    params(ListQuery),
    responses(
        (status = 200, description = "Entries", body = Page),
        (status = 400, description = "`bad_request`", body = Problem, content_type = "application/problem+json"),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "`validation_failed`", body = Problem, content_type = "application/problem+json"),
    ))]
pub async fn list(
    State(state): State<AppState>,
    user: AuthUser,
    ApiQuery(q): ApiQuery<ListQuery>,
) -> ApiResult<Json<Page>> {
    let limit = q.limit.unwrap_or(DEFAULT_LIMIT);
    let offset = q.offset.unwrap_or(0);
    let mut errors = Vec::new();
    if !(1..=MAX_LIMIT).contains(&limit) {
        errors.push(FieldError {
            field: "limit",
            message: format!("must be between 1 and {MAX_LIMIT}"),
        });
    }
    if !(0..=MAX_OFFSET).contains(&offset) {
        errors.push(FieldError {
            field: "offset",
            message: format!("must be between 0 and {MAX_OFFSET}"),
        });
    }
    let symbol = match q.symbol.as_deref() {
        None => None,
        Some(raw) => match raw.parse::<Symbol>() {
            Ok(s) => Some(s.to_string()),
            Err(_) => {
                errors.push(FieldError {
                    field: "symbol",
                    message: "expected PROVIDER:TICKER".into(),
                });
                None
            }
        },
    };
    if !errors.is_empty() {
        return Err(ApiError::Validation(errors));
    }
    let from = timestamp("from", q.from)?;
    let to = timestamp("to", q.to)?;
    let tag = q.tag.map(|t| t.trim().to_lowercase());

    let total = sqlx::query_scalar!(
        r#"SELECT count(*) AS "count!" FROM journal_entries
           WHERE user_id = $1
             AND ($2::uuid IS NULL OR account_id = $2)
             AND ($3::text IS NULL OR symbol = $3)
             AND ($4::text IS NULL OR tags @> ARRAY[$4])
             AND ($5::timestamptz IS NULL OR created_at >= $5)
             AND ($6::timestamptz IS NULL OR created_at < $6)"#,
        user.user_id,
        q.account_id,
        symbol,
        tag,
        from,
        to,
    )
    .fetch_one(&state.db)
    .await?;
    let rows = sqlx::query_as!(
        EntryRow,
        r#"SELECT id, account_id, fill_ids, symbol, side, title, notes, tags, rating, setup,
                  mistakes, created_at, updated_at
           FROM journal_entries
           WHERE user_id = $1
             AND ($2::uuid IS NULL OR account_id = $2)
             AND ($3::text IS NULL OR symbol = $3)
             AND ($4::text IS NULL OR tags @> ARRAY[$4])
             AND ($5::timestamptz IS NULL OR created_at >= $5)
             AND ($6::timestamptz IS NULL OR created_at < $6)
           ORDER BY created_at DESC, id DESC
           LIMIT $7 OFFSET $8"#,
        user.user_id,
        q.account_id,
        symbol,
        tag,
        from,
        to,
        limit,
        offset,
    )
    .fetch_all(&state.db)
    .await?;
    Ok(Json(Page {
        entries: with_attachments(&state, user.user_id, rows).await?,
        total,
    }))
}

/// Write a journal entry.
#[utoipa::path(post, path = "/api/v1/journal/entries", tag = "journal", operation_id = "create_journal_entry",
    security(("bearer" = [])),
    request_body = EntryInput,
    responses(
        (status = 201, description = "Created", body = Entry),
        (status = 400, description = "`bad_request`", body = Problem, content_type = "application/problem+json"),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "`validation_failed` (also for an unknown `account_id` or `fill_ids`)", body = Problem, content_type = "application/problem+json"),
    ))]
pub async fn create(
    State(state): State<AppState>,
    user: AuthUser,
    ApiJson(input): ApiJson<EntryInput>,
) -> ApiResult<(StatusCode, Json<Entry>)> {
    let c = validate(&state, user.user_id, input).await?;
    let row = sqlx::query_as!(
        EntryRow,
        r#"INSERT INTO journal_entries
             (user_id, account_id, fill_ids, symbol, side, title, notes, tags, rating, setup, mistakes)
           VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)
           RETURNING id, account_id, fill_ids, symbol, side, title, notes, tags, rating, setup,
                     mistakes, created_at, updated_at"#,
        user.user_id,
        c.account_id,
        &c.fill_ids,
        c.symbol,
        c.side,
        c.title,
        c.notes,
        &c.tags,
        c.rating,
        c.setup,
        &c.mistakes,
    )
    .fetch_one(&state.db)
    .await?;
    Ok((StatusCode::CREATED, Json(row.into())))
}

/// One journal entry.
#[utoipa::path(get, path = "/api/v1/journal/entries/{id}", tag = "journal", operation_id = "get_journal_entry",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Entry id")),
    responses(
        (status = 200, description = "Entry", body = Entry),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "`not_found`", body = Problem, content_type = "application/problem+json"),
    ))]
pub async fn get_one(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<Entry>> {
    let row = sqlx::query_as!(
        EntryRow,
        r#"SELECT id, account_id, fill_ids, symbol, side, title, notes, tags, rating, setup,
                  mistakes, created_at, updated_at
           FROM journal_entries WHERE id = $1 AND user_id = $2"#,
        id,
        user.user_id
    )
    .fetch_optional(&state.db)
    .await?;
    one_with_attachments(&state, user.user_id, row).await
}

/// Replace a journal entry (every field; omitted optional fields are cleared).
#[utoipa::path(put, path = "/api/v1/journal/entries/{id}", tag = "journal", operation_id = "update_journal_entry",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Entry id")),
    request_body = EntryInput,
    responses(
        (status = 200, description = "Updated", body = Entry),
        (status = 400, description = "`bad_request`", body = Problem, content_type = "application/problem+json"),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "`not_found`", body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "`validation_failed`", body = Problem, content_type = "application/problem+json"),
    ))]
pub async fn update(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    ApiJson(input): ApiJson<EntryInput>,
) -> ApiResult<Json<Entry>> {
    let c = validate(&state, user.user_id, input).await?;
    let row = sqlx::query_as!(
        EntryRow,
        r#"UPDATE journal_entries SET
             account_id = $3, fill_ids = $4, symbol = $5, side = $6, title = $7, notes = $8,
             tags = $9, rating = $10, setup = $11, mistakes = $12, updated_at = now()
           WHERE id = $1 AND user_id = $2
           RETURNING id, account_id, fill_ids, symbol, side, title, notes, tags, rating, setup,
                     mistakes, created_at, updated_at"#,
        id,
        user.user_id,
        c.account_id,
        &c.fill_ids,
        c.symbol,
        c.side,
        c.title,
        c.notes,
        &c.tags,
        c.rating,
        c.setup,
        &c.mistakes,
    )
    .fetch_optional(&state.db)
    .await?;
    one_with_attachments(&state, user.user_id, row).await
}

/// Delete a journal entry and its attachments.
#[utoipa::path(delete, path = "/api/v1/journal/entries/{id}", tag = "journal", operation_id = "delete_journal_entry",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Entry id")),
    responses(
        (status = 204, description = "Deleted"),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "`not_found`", body = Problem, content_type = "application/problem+json"),
    ))]
pub async fn delete(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> ApiResult<StatusCode> {
    let mut tx = state.db.begin().await?;
    // The row lock makes a concurrent upload to this entry finish first, so
    // its attachment is among those deleted (and its file removed) here.
    let locked = sqlx::query_scalar!(
        "SELECT id FROM journal_entries WHERE id = $1 AND user_id = $2 FOR UPDATE",
        id,
        user.user_id
    )
    .fetch_optional(&mut *tx)
    .await?;
    if locked.is_none() {
        return Err(ApiError::NotFound);
    }
    let files = sqlx::query_scalar!(
        "DELETE FROM journal_attachments WHERE entry_id = $1 RETURNING id",
        id
    )
    .fetch_all(&mut *tx)
    .await?;
    sqlx::query!("DELETE FROM journal_entries WHERE id = $1", id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    for file in files {
        state.attachments.remove(file).await;
    }
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trade_side_follows_the_position() {
        // Buy 2 from flat: opens a long.
        assert_eq!(trade_side("buy", "2"), Some(TradeSide::Long));
        // Buy 1 more: adds to the long.
        assert_eq!(trade_side("buy", "3"), Some(TradeSide::Long));
        // Sell 1 of a 3 long: reduces the long.
        assert_eq!(trade_side("sell", "2"), Some(TradeSide::Long));
        // Sell 2 of a 2 long: closes the long; the trade was long, not short.
        assert_eq!(trade_side("sell", "0"), Some(TradeSide::Long));
        // Sell 0.5 from flat: opens a short.
        assert_eq!(trade_side("sell", "-0.5"), Some(TradeSide::Short));
        // Buy 0.5 of a 0.5 short: covers the short.
        assert_eq!(trade_side("buy", "0"), Some(TradeSide::Short));
        // Sell 5 of a 2 long: flips to a 3 short; the trade it opens is short.
        assert_eq!(trade_side("sell", "-3"), Some(TradeSide::Short));
        // Buy 5 of a 3 short: flips to a 2 long.
        assert_eq!(trade_side("buy", "2.00"), Some(TradeSide::Long));
        // Decimal zero with a scale still counts as flat.
        assert_eq!(trade_side("sell", "0.000"), Some(TradeSide::Long));
        assert_eq!(trade_side("buy", "-0"), Some(TradeSide::Short));
    }

    #[test]
    fn trade_side_rejects_unknown_input() {
        assert_eq!(trade_side("hold", "1"), None);
        assert_eq!(trade_side("buy", "lots"), None);
    }
}
