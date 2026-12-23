//! Watchlists and chart layouts synced across a user's devices:
//! `/api/v1/watchlists` and `/api/v1/layouts`.
//!
//! Both are named, versioned JSON documents in one table and share the storage
//! code; only the check of the content differs ([`validate_items`],
//! [`validate_layout`]). The server keeps what it does not know, so an older
//! server never loses what a newer app wrote. Writes use the optimistic
//! concurrency of drawings (`If-Match`, `ETag`), deletes leave a tombstone as
//! for scripts.
//!
//! After a write, the user's WebSocket connections that sent
//! `workspace_subscribe` get a `workspace_changed` message ([`Notifier`]).
//! Client contract: `docs/api-workspace.md`.

use std::collections::HashSet;

use axum::{
    Json, Router,
    body::Body,
    extract::{Path, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    AppState,
    auth::AuthUser,
    drawings::{MAX_SYMBOL_CHARS, etag, if_match, if_none_match, short_text},
    error::{ApiError, ApiResult, Problem},
    notify,
    paper::handlers::ms,
    scripts::{parse_id, valid_name},
    templates::{has_nul, invalid},
};

/// The document every app shows today; it cannot be deleted.
pub const DEFAULT_ID: &str = "default";
/// Most watchlists per user, and most layouts (deleted ones do not count).
pub const MAX_DOCUMENTS: i64 = 50;
/// Most entries of a watchlist, sections included.
pub const MAX_ITEMS: usize = 5000;
/// Longest section title, in characters.
pub const MAX_TITLE_CHARS: usize = 100;
/// Most charts in a layout.
pub const MAX_CHARTS: usize = 16;
/// Most indicators on one chart.
pub const MAX_INDICATORS: usize = 100;
/// Newest layout format this server checks in detail. Newer ones (written by a
/// newer app) are stored after the basic checks only.
pub const LAYOUT_VERSION: u64 = 1;
/// Largest watchlist: its `items` as compact JSON.
pub const MAX_WATCHLIST_BYTES: usize = 512 * 1024;
/// Largest layout as compact JSON (indicators carry their script sources).
pub const MAX_LAYOUT_BYTES: usize = 4 * 1024 * 1024;
/// What a request body may have on top (whitespace, the wrapper).
const BODY_MARGIN: usize = 64 * 1024;
const PROBLEM: &str = "application/problem+json";

/// Watchlist and layout routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/watchlists", get(list_watchlists))
        .route(
            "/watchlists/{id}",
            get(get_watchlist)
                .put(put_watchlist)
                .delete(delete_watchlist),
        )
        .route("/layouts", get(list_layouts))
        .route(
            "/layouts/{id}",
            get(get_layout).put(put_layout).delete(delete_layout),
        )
}

/// What a document is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Watchlist,
    Layout,
}

impl Kind {
    /// The `kind` column.
    fn column(self) -> &'static str {
        match self {
            Self::Watchlist => "watchlist",
            Self::Layout => "layout",
        }
    }

    /// The content of a tombstone.
    fn empty(self) -> Value {
        match self {
            Self::Watchlist => json!([]),
            Self::Layout => json!({}),
        }
    }

    fn max_bytes(self) -> usize {
        match self {
            Self::Watchlist => MAX_WATCHLIST_BYTES,
            Self::Layout => MAX_LAYOUT_BYTES,
        }
    }
}

// ---- Wire types ----

/// A watchlist or layout without its content.
#[derive(Debug, Serialize, ToSchema)]
pub struct DocumentSummary {
    #[schema(example = "default")]
    pub id: String,
    pub name: String,
    pub version: i64,
    pub deleted: bool,
    /// UTC ms.
    pub updated_at: i64,
}

/// Every watchlist of the user, deleted ones included.
#[derive(Debug, Serialize, ToSchema)]
pub struct WatchlistList {
    /// Oldest first.
    pub watchlists: Vec<DocumentSummary>,
}

/// Every chart layout of the user, deleted ones included.
#[derive(Debug, Serialize, ToSchema)]
pub struct ChartLayoutList {
    /// Oldest first.
    pub layouts: Vec<DocumentSummary>,
}

/// A watchlist.
#[derive(Debug, Serialize, ToSchema)]
pub struct Watchlist {
    /// Chosen by the client: 1–64 of `A-Z a-z 0-9 _ -`. `default` is the one
    /// every app shows.
    #[schema(example = "default")]
    pub id: String,
    #[schema(example = "Watchlist")]
    pub name: String,
    /// Grows by one on every write. Also the `ETag`.
    pub version: i64,
    /// `items` is empty then.
    pub deleted: bool,
    /// UTC ms.
    pub updated_at: i64,
    /// Symbols and section headers, in order (`docs/api-workspace.md`).
    #[schema(value_type = Vec<Object>, example = json!([
        { "type": "section", "title": "Crypto" },
        { "type": "symbol", "symbol": "BINANCE:BTCUSDT" }
    ]))]
    pub items: Value,
}

/// A chart layout.
#[derive(Debug, Serialize, ToSchema)]
pub struct ChartLayout {
    /// Chosen by the client: 1–64 of `A-Z a-z 0-9 _ -`. `default` is the one
    /// every app shows.
    #[schema(example = "default")]
    pub id: String,
    #[schema(example = "Layout")]
    pub name: String,
    /// Grows by one on every write. Also the `ETag`. Not the format version,
    /// which is `layout.version`.
    pub version: i64,
    /// `layout` is `{}` then.
    pub deleted: bool,
    /// UTC ms.
    pub updated_at: i64,
    /// The grid and its charts (`docs/api-workspace.md`).
    #[schema(value_type = Object, example = json!({
        "version": 1,
        "grid": { "kind": "single", "charts": ["default"] },
        "sync": { "symbol": false, "interval": false, "crosshair": true, "time": false },
        "charts": [{ "id": "default", "symbol": "BINANCE:BTCUSDT", "timeframe": "1D" }]
    }))]
    pub layout: Value,
}

/// The new content of a watchlist (`PUT`).
#[derive(Debug, Deserialize, ToSchema)]
pub struct WatchlistInput {
    /// 1–100 characters. Absent keeps the stored one ("Default" for a new one).
    pub name: Option<String>,
    /// Up to 5000 entries, at most 512 KiB as compact JSON. Absent keeps the
    /// stored ones (rename); a new watchlist needs them.
    #[schema(value_type = Option<Vec<Object>>)]
    pub items: Option<Vec<Value>>,
}

/// The new content of a layout (`PUT`).
#[derive(Debug, Deserialize, ToSchema)]
pub struct ChartLayoutInput {
    /// 1–100 characters. Absent keeps the stored one ("Default" for a new one).
    pub name: Option<String>,
    /// At most 4 MiB as compact JSON. Absent keeps the stored one (rename); a
    /// new layout needs it.
    #[schema(value_type = Option<Object>)]
    pub layout: Option<Value>,
}

// ---- Notifications ----

/// What `workspace_changed` tells the user's connections.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WorkspaceChanged {
    pub kind: Kind,
    pub id: String,
    pub version: i64,
    pub deleted: bool,
}

/// Per-user fan-out of [`WorkspaceChanged`] to WebSocket connections.
pub type Notifier = notify::Notifier<WorkspaceChanged>;

// ---- Validation ----

fn check_size(kind: Kind, content: &Value) -> ApiResult<()> {
    let size = serde_json::to_vec(content)
        .map_err(ApiError::internal)?
        .len();
    if size > kind.max_bytes() {
        return Err(ApiError::TooLarge(format!(
            "the {} takes {size} bytes; at most {}",
            kind.column(),
            kind.max_bytes()
        )));
    }
    Ok(())
}

/// Checks a watchlist entry; returns its symbol, if it is one.
fn check_item(item: &Value) -> Result<Option<&str>, String> {
    let kind = short_text(item.get("type"), 64).map_err(|e| format!("`type` {e}"))?;
    if has_nul(item) {
        return Err("must not contain NUL characters".into());
    }
    match kind {
        "symbol" => short_text(item.get("symbol"), MAX_SYMBOL_CHARS)
            .map(Some)
            .map_err(|e| format!("`symbol` {e}")),
        "section" => match item.get("title").and_then(Value::as_str) {
            Some(t) if t.chars().count() <= MAX_TITLE_CHARS && !t.chars().any(char::is_control) => {
                Ok(None)
            }
            _ => Err(format!(
                "`title` must be a string of at most {MAX_TITLE_CHARS} characters"
            )),
        },
        // Written by a newer app.
        _ => Ok(None),
    }
}

/// Checks the entries of a watchlist: objects with a `type`. A symbol is
/// listed once. Unknown types and fields are kept.
pub fn validate_items(items: Vec<Value>) -> ApiResult<Value> {
    if items.len() > MAX_ITEMS {
        return Err(ApiError::LimitReached(format!(
            "at most {MAX_ITEMS} entries per watchlist"
        )));
    }
    let mut seen = HashSet::new();
    for (i, item) in items.iter().enumerate() {
        let problem = match check_item(item) {
            Ok(Some(symbol)) if !seen.insert(symbol) => format!("{symbol} is listed twice"),
            Ok(_) => continue,
            Err(e) => e,
        };
        return Err(invalid("items", format!("entry {i}: {problem}")));
    }
    let content = Value::Array(items);
    check_size(Kind::Watchlist, &content)?;
    Ok(content)
}

fn check_chart(chart: &Value) -> Result<&str, String> {
    let id = short_text(chart.get("id"), 64).map_err(|e| format!("`id` {e}"))?;
    short_text(chart.get("symbol"), MAX_SYMBOL_CHARS).map_err(|e| format!("`symbol` {e}"))?;
    short_text(chart.get("timeframe"), 16).map_err(|e| format!("`timeframe` {e}"))?;
    match chart.get("indicators") {
        None => {}
        Some(Value::Array(list))
            if list.len() <= MAX_INDICATORS && list.iter().all(Value::is_object) => {}
        Some(_) => {
            return Err(format!(
                "`indicators` must be an array of at most {MAX_INDICATORS} objects"
            ));
        }
    }
    Ok(id)
}

/// Format version 1: a grid, and charts with unique ids, one of them `default`.
fn check_layout_v1(layout: &Value) -> Result<(), String> {
    let grid = layout.get("grid");
    short_text(grid.and_then(|g| g.get("kind")), 64).map_err(|e| format!("`grid.kind` {e}"))?;
    let shown = grid.and_then(|g| g.get("charts")).and_then(Value::as_array);
    if !shown.is_some_and(|l| (1..=MAX_CHARTS).contains(&l.len()) && l.iter().all(Value::is_string))
    {
        return Err(format!("`grid.charts` must list 1–{MAX_CHARTS} chart ids"));
    }
    let charts = layout
        .get("charts")
        .and_then(Value::as_array)
        .filter(|c| (1..=MAX_CHARTS).contains(&c.len()))
        .ok_or_else(|| format!("`charts` must be an array of 1–{MAX_CHARTS} charts"))?;
    let mut ids = HashSet::new();
    for (i, chart) in charts.iter().enumerate() {
        let id = check_chart(chart).map_err(|e| format!("chart {i}: {e}"))?;
        if !ids.insert(id) {
            return Err(format!("chart {i}: duplicate id {id:?}"));
        }
    }
    if !ids.contains(DEFAULT_ID) {
        return Err(format!("one chart must have the id {DEFAULT_ID:?}"));
    }
    Ok(())
}

/// Checks a layout: an object with a format `version`, for version 1 also the
/// grid and what identifies each chart. Everything else is the client's.
pub fn validate_layout(layout: Value) -> ApiResult<Value> {
    let version = layout
        .get("version")
        .and_then(Value::as_u64)
        .filter(|v| (1..=u64::from(u32::MAX)).contains(v))
        .ok_or_else(|| invalid("layout", "`version` must be a positive integer"))?;
    if has_nul(&layout) {
        return Err(invalid("layout", "must not contain NUL characters"));
    }
    if version <= LAYOUT_VERSION {
        check_layout_v1(&layout).map_err(|e| invalid("layout", e))?;
    }
    check_size(Kind::Layout, &layout)?;
    Ok(layout)
}

/// Reads a JSON body of a document of `kind`.
async fn read_body<T: DeserializeOwned>(kind: Kind, body: Body) -> ApiResult<T> {
    let bytes = axum::body::to_bytes(body, kind.max_bytes() + BODY_MARGIN)
        .await
        .map_err(|_| {
            ApiError::TooLarge(format!(
                "a {} takes at most {} bytes",
                kind.column(),
                kind.max_bytes()
            ))
        })?;
    serde_json::from_slice(&bytes).map_err(|_| ApiError::BadRequest)
}

// ---- Storage ----

/// A row of `workspace_documents`.
struct Document {
    id: String,
    name: String,
    version: i64,
    content: Value,
    updated_at: time::OffsetDateTime,
    deleted: bool,
}

impl Document {
    fn respond(self, kind: Kind) -> ApiResult<Response> {
        let tag = HeaderValue::from_str(&etag(self.version)).map_err(ApiError::internal)?;
        let updated_at = ms(self.updated_at);
        let body = match kind {
            Kind::Watchlist => Json(Watchlist {
                id: self.id,
                name: self.name,
                version: self.version,
                deleted: self.deleted,
                updated_at,
                items: self.content,
            })
            .into_response(),
            Kind::Layout => Json(ChartLayout {
                id: self.id,
                name: self.name,
                version: self.version,
                deleted: self.deleted,
                updated_at,
                layout: self.content,
            })
            .into_response(),
        };
        Ok(([(header::ETAG, tag)], body).into_response())
    }
}

async fn list(state: &AppState, user: Uuid, kind: Kind) -> ApiResult<Vec<DocumentSummary>> {
    let rows = sqlx::query!(
        r#"SELECT id, name, version, updated_at, deleted_at IS NOT NULL AS "deleted!"
           FROM workspace_documents WHERE user_id = $1 AND kind = $2
           ORDER BY created_at, id"#,
        user,
        kind.column()
    )
    .fetch_all(&state.db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| DocumentSummary {
            id: r.id,
            name: r.name,
            version: r.version,
            deleted: r.deleted,
            updated_at: ms(r.updated_at),
        })
        .collect())
}

async fn load(state: &AppState, user: Uuid, kind: Kind, id: &str) -> ApiResult<Option<Document>> {
    Ok(sqlx::query_as!(
        Document,
        r#"SELECT id, name, version, content, updated_at, deleted_at IS NOT NULL AS "deleted!"
           FROM workspace_documents WHERE user_id = $1 AND kind = $2 AND id = $3"#,
        user,
        kind.column(),
        id
    )
    .fetch_optional(&state.db)
    .await?)
}

/// Why a write at version `expected` matched no row (current version 0 = there is none).
async fn conflict(state: &AppState, user: Uuid, kind: Kind, id: &str, expected: i64) -> ApiError {
    match load(state, user, kind, id).await {
        // The version is right, so it is deleted already.
        Ok(Some(row)) if row.version == expected => ApiError::NotFound,
        Ok(row) => ApiError::VersionConflict {
            current: row.map_or(0, |r| r.version),
        },
        Err(e) => e,
    }
}

fn announce(state: &AppState, user: Uuid, kind: Kind, doc: &Document) {
    state.workspace.notify(
        user,
        WorkspaceChanged {
            kind,
            id: doc.id.clone(),
            version: doc.version,
            deleted: doc.deleted,
        },
    );
}

/// Creates or replaces a document if its current version is `expected`.
async fn write(
    state: &AppState,
    user: Uuid,
    kind: Kind,
    id: &str,
    expected: i64,
    name: Option<String>,
    content: Option<Value>,
) -> ApiResult<Document> {
    if content.is_some() {
        let others = sqlx::query_scalar!(
            r#"SELECT count(*) AS "n!" FROM workspace_documents
               WHERE user_id = $1 AND kind = $2 AND id <> $3 AND deleted_at IS NULL"#,
            user,
            kind.column(),
            id
        )
        .fetch_one(&state.db)
        .await?;
        if others >= MAX_DOCUMENTS {
            return Err(ApiError::LimitReached(format!(
                "at most {MAX_DOCUMENTS} {}s",
                kind.column()
            )));
        }
    }
    let written = if expected == 0 {
        let Some(content) = content else {
            return Err(invalid("body", "a new document needs its content"));
        };
        sqlx::query_as!(
            Document,
            r#"INSERT INTO workspace_documents (user_id, kind, id, name, version, content)
               VALUES ($1, $2, $3, $4, 1, $5)
               ON CONFLICT (user_id, kind, id) DO NOTHING
               RETURNING id, name, version, content, updated_at, false AS "deleted!""#,
            user,
            kind.column(),
            id,
            name.as_deref().unwrap_or("Default"),
            content
        )
        .fetch_optional(&state.db)
        .await?
    } else {
        // Renaming alone does not bring a deleted document back.
        sqlx::query_as!(
            Document,
            r#"UPDATE workspace_documents
               SET name = COALESCE($5, name), content = COALESCE($6, content),
                   version = version + 1, updated_at = now(), deleted_at = NULL
               WHERE user_id = $1 AND kind = $2 AND id = $3 AND version = $4
                 AND ($6::jsonb IS NOT NULL OR deleted_at IS NULL)
               RETURNING id, name, version, content, updated_at, false AS "deleted!""#,
            user,
            kind.column(),
            id,
            expected,
            name,
            content
        )
        .fetch_optional(&state.db)
        .await?
    };
    let Some(doc) = written else {
        return Err(conflict(state, user, kind, id, expected).await);
    };
    announce(state, user, kind, &doc);
    Ok(doc)
}

// ---- Handlers ----

async fn get_one(
    state: &AppState,
    user: Uuid,
    kind: Kind,
    id: &str,
    headers: &HeaderMap,
) -> ApiResult<Response> {
    let id = parse_id(id)?;
    let doc = load(state, user, kind, &id)
        .await?
        .ok_or(ApiError::NotFound)?;
    if if_none_match(headers, doc.version) {
        let tag = HeaderValue::from_str(&etag(doc.version)).map_err(ApiError::internal)?;
        return Ok((StatusCode::NOT_MODIFIED, [(header::ETAG, tag)]).into_response());
    }
    doc.respond(kind)
}

async fn delete_one(
    state: &AppState,
    user: Uuid,
    kind: Kind,
    id: &str,
    headers: &HeaderMap,
) -> ApiResult<Response> {
    let id = parse_id(id)?;
    let expected = if_match(headers)?;
    if id == DEFAULT_ID {
        return Err(invalid("id", "`default` cannot be deleted"));
    }
    let deleted = sqlx::query_as!(
        Document,
        r#"UPDATE workspace_documents
           SET content = $5, version = version + 1, updated_at = now(), deleted_at = now()
           WHERE user_id = $1 AND kind = $2 AND id = $3 AND version = $4 AND deleted_at IS NULL
           RETURNING id, name, version, content, updated_at, true AS "deleted!""#,
        user,
        kind.column(),
        id,
        expected,
        kind.empty()
    )
    .fetch_optional(&state.db)
    .await?;
    let Some(doc) = deleted else {
        return Err(conflict(state, user, kind, &id, expected).await);
    };
    announce(state, user, kind, &doc);
    doc.respond(kind)
}

/// List the user's watchlists.
#[utoipa::path(get, path = "/api/v1/watchlists", tag = "workspace", operation_id = "list_watchlists",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "Every watchlist without its entries, deleted ones included", body = WatchlistList),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = PROBLEM),
    ))]
pub async fn list_watchlists(
    State(state): State<AppState>,
    user: AuthUser,
) -> ApiResult<Json<WatchlistList>> {
    let watchlists = list(&state, user.user_id, Kind::Watchlist).await?;
    Ok(Json(WatchlistList { watchlists }))
}

/// Get a watchlist.
#[utoipa::path(get, path = "/api/v1/watchlists/{id}", tag = "workspace", operation_id = "get_watchlist",
    security(("bearer" = [])),
    params(
        ("id" = String, Path, description = "Watchlist id", example = "default"),
        ("If-None-Match" = Option<String>, Header, description = "A version as sent in `ETag`: 304 if it is still current"),
    ),
    responses(
        (status = 200, description = "The watchlist; `ETag` = its version", body = Watchlist,
            headers(("ETag" = String, description = "The quoted version, e.g. `\"3\"`"))),
        (status = 304, description = "Not modified (`If-None-Match`)"),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = PROBLEM),
        (status = 404, description = "`not_found`: never stored", body = Problem, content_type = PROBLEM),
        (status = 422, description = "`validation_failed`: bad id", body = Problem, content_type = PROBLEM),
    ))]
pub async fn get_watchlist(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    get_one(&state, user.user_id, Kind::Watchlist, &id, &headers).await
}

/// Create, replace or rename a watchlist.
#[utoipa::path(put, path = "/api/v1/watchlists/{id}", tag = "workspace", operation_id = "put_watchlist",
    security(("bearer" = [])),
    params(
        ("id" = String, Path, description = "Watchlist id, chosen by the client", example = "default"),
        ("If-Match" = String, Header, description = "The version this write is based on, as sent in `ETag` (`\"0\"` creates it; a tombstone's version restores it)"),
    ),
    request_body = WatchlistInput,
    responses(
        (status = 200, description = "Stored; `version` (and `ETag`) is the new version", body = Watchlist,
            headers(("ETag" = String, description = "The new quoted version"))),
        (status = 400, description = "`bad_request`: malformed JSON", body = Problem, content_type = PROBLEM),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = PROBLEM),
        (status = 404, description = "`not_found`: renaming a deleted one", body = Problem, content_type = PROBLEM),
        (status = 412, description = "`version_conflict`: changed since that version; `ETag` = the current version. Fetch, merge and retry", body = Problem, content_type = PROBLEM,
            headers(("ETag" = String, description = "The current quoted version"))),
        (status = 413, description = "`too_large`: over 512 KiB", body = Problem, content_type = PROBLEM),
        (status = 422, description = "`validation_failed` (bad id, name, `If-Match` or entry) or `limit_reached` (5000 entries, 50 watchlists)", body = Problem, content_type = PROBLEM),
        (status = 428, description = "`precondition_required`: no `If-Match`", body = Problem, content_type = PROBLEM),
    ))]
pub async fn put_watchlist(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Body,
) -> ApiResult<Response> {
    let id = parse_id(&id)?;
    let expected = if_match(&headers)?;
    let input: WatchlistInput = read_body(Kind::Watchlist, body).await?;
    let name = input.name.map(|n| valid_name("name", &n)).transpose()?;
    let items = input.items.map(validate_items).transpose()?;
    write(
        &state,
        user.user_id,
        Kind::Watchlist,
        &id,
        expected,
        name,
        items,
    )
    .await?
    .respond(Kind::Watchlist)
}

/// Delete a watchlist.
#[utoipa::path(delete, path = "/api/v1/watchlists/{id}", tag = "workspace", operation_id = "delete_watchlist",
    security(("bearer" = [])),
    params(
        ("id" = String, Path, description = "Watchlist id; `default` cannot be deleted"),
        ("If-Match" = String, Header, description = "The version this delete is based on, as sent in `ETag`"),
    ),
    responses(
        (status = 200, description = "Deleted: the tombstone with its new version", body = Watchlist,
            headers(("ETag" = String, description = "The new quoted version"))),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = PROBLEM),
        (status = 404, description = "`not_found`: deleted already", body = Problem, content_type = PROBLEM),
        (status = 412, description = "`version_conflict`: changed since that version; `ETag` = the current version", body = Problem, content_type = PROBLEM,
            headers(("ETag" = String, description = "The current quoted version"))),
        (status = 422, description = "`validation_failed`: bad id or `If-Match`, or `default`", body = Problem, content_type = PROBLEM),
        (status = 428, description = "`precondition_required`: no `If-Match`", body = Problem, content_type = PROBLEM),
    ))]
pub async fn delete_watchlist(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    delete_one(&state, user.user_id, Kind::Watchlist, &id, &headers).await
}

/// List the user's chart layouts.
#[utoipa::path(get, path = "/api/v1/layouts", tag = "workspace", operation_id = "list_layouts",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "Every layout without its content, deleted ones included", body = ChartLayoutList),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = PROBLEM),
    ))]
pub async fn list_layouts(
    State(state): State<AppState>,
    user: AuthUser,
) -> ApiResult<Json<ChartLayoutList>> {
    let layouts = list(&state, user.user_id, Kind::Layout).await?;
    Ok(Json(ChartLayoutList { layouts }))
}

/// Get a chart layout.
#[utoipa::path(get, path = "/api/v1/layouts/{id}", tag = "workspace", operation_id = "get_layout",
    security(("bearer" = [])),
    params(
        ("id" = String, Path, description = "Layout id", example = "default"),
        ("If-None-Match" = Option<String>, Header, description = "A version as sent in `ETag`: 304 if it is still current"),
    ),
    responses(
        (status = 200, description = "The layout; `ETag` = its version", body = ChartLayout,
            headers(("ETag" = String, description = "The quoted version, e.g. `\"3\"`"))),
        (status = 304, description = "Not modified (`If-None-Match`)"),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = PROBLEM),
        (status = 404, description = "`not_found`: never stored", body = Problem, content_type = PROBLEM),
        (status = 422, description = "`validation_failed`: bad id", body = Problem, content_type = PROBLEM),
    ))]
pub async fn get_layout(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    get_one(&state, user.user_id, Kind::Layout, &id, &headers).await
}

/// Create, replace or rename a chart layout.
#[utoipa::path(put, path = "/api/v1/layouts/{id}", tag = "workspace", operation_id = "put_layout",
    security(("bearer" = [])),
    params(
        ("id" = String, Path, description = "Layout id, chosen by the client", example = "default"),
        ("If-Match" = String, Header, description = "The version this write is based on, as sent in `ETag` (`\"0\"` creates it; a tombstone's version restores it)"),
    ),
    request_body = ChartLayoutInput,
    responses(
        (status = 200, description = "Stored; `version` (and `ETag`) is the new version", body = ChartLayout,
            headers(("ETag" = String, description = "The new quoted version"))),
        (status = 400, description = "`bad_request`: malformed JSON", body = Problem, content_type = PROBLEM),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = PROBLEM),
        (status = 404, description = "`not_found`: renaming a deleted one", body = Problem, content_type = PROBLEM),
        (status = 412, description = "`version_conflict`: changed since that version; `ETag` = the current version. Fetch, merge and retry", body = Problem, content_type = PROBLEM,
            headers(("ETag" = String, description = "The current quoted version"))),
        (status = 413, description = "`too_large`: over 4 MiB", body = Problem, content_type = PROBLEM),
        (status = 422, description = "`validation_failed` (bad id, name, `If-Match` or layout) or `limit_reached` (50 layouts)", body = Problem, content_type = PROBLEM),
        (status = 428, description = "`precondition_required`: no `If-Match`", body = Problem, content_type = PROBLEM),
    ))]
pub async fn put_layout(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Body,
) -> ApiResult<Response> {
    let id = parse_id(&id)?;
    let expected = if_match(&headers)?;
    let input: ChartLayoutInput = read_body(Kind::Layout, body).await?;
    let name = input.name.map(|n| valid_name("name", &n)).transpose()?;
    let layout = input.layout.map(validate_layout).transpose()?;
    write(
        &state,
        user.user_id,
        Kind::Layout,
        &id,
        expected,
        name,
        layout,
    )
    .await?
    .respond(Kind::Layout)
}

/// Delete a chart layout.
#[utoipa::path(delete, path = "/api/v1/layouts/{id}", tag = "workspace", operation_id = "delete_layout",
    security(("bearer" = [])),
    params(
        ("id" = String, Path, description = "Layout id; `default` cannot be deleted"),
        ("If-Match" = String, Header, description = "The version this delete is based on, as sent in `ETag`"),
    ),
    responses(
        (status = 200, description = "Deleted: the tombstone with its new version", body = ChartLayout,
            headers(("ETag" = String, description = "The new quoted version"))),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = PROBLEM),
        (status = 404, description = "`not_found`: deleted already", body = Problem, content_type = PROBLEM),
        (status = 412, description = "`version_conflict`: changed since that version; `ETag` = the current version", body = Problem, content_type = PROBLEM,
            headers(("ETag" = String, description = "The current quoted version"))),
        (status = 422, description = "`validation_failed`: bad id or `If-Match`, or `default`", body = Problem, content_type = PROBLEM),
        (status = 428, description = "`precondition_required`: no `If-Match`", body = Problem, content_type = PROBLEM),
    ))]
pub async fn delete_layout(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    delete_one(&state, user.user_id, Kind::Layout, &id, &headers).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn symbol(s: &str) -> Value {
        json!({ "type": "symbol", "symbol": s })
    }

    fn layout() -> Value {
        json!({
            "version": 1,
            "grid": { "kind": "single", "charts": ["default"] },
            "charts": [{ "id": "default", "symbol": "BINANCE:BTCUSDT", "timeframe": "1D" }]
        })
    }

    #[test]
    fn watchlist_entries_keep_unknown_types_and_fields() {
        let items = vec![
            json!({ "type": "section", "title": "Crypto", "collapsed": true }),
            json!({ "type": "symbol", "symbol": "BINANCE:BTCUSDT", "color": "red" }),
            json!({ "type": "section", "title": "Crypto" }),
            json!({ "type": "note", "text": "from a newer app" }),
        ];
        assert_eq!(validate_items(items.clone()).unwrap(), json!(items));
        assert_eq!(validate_items(Vec::new()).unwrap(), json!([]));
    }

    #[test]
    fn bad_watchlist_entries_are_refused() {
        for bad in [
            json!("BINANCE:BTCUSDT"),
            json!({ "symbol": "BINANCE:BTCUSDT" }),
            json!({ "type": "symbol" }),
            json!({ "type": "symbol", "symbol": "" }),
            json!({ "type": "symbol", "symbol": "x".repeat(101) }),
            json!({ "type": "section" }),
            json!({ "type": "section", "title": "x".repeat(101) }),
            json!({ "type": "note", "text": "a\0b" }),
        ] {
            assert!(
                matches!(
                    validate_items(vec![bad.clone()]),
                    Err(ApiError::Validation(_))
                ),
                "{bad}"
            );
        }
        assert!(validate_items(vec![symbol("A:B"), symbol("A:B")]).is_err());
    }

    #[test]
    fn watchlists_are_limited() {
        let many = |n: usize| (0..n).map(|i| symbol(&format!("A:{i}"))).collect();
        assert!(validate_items(many(MAX_ITEMS)).is_ok());
        assert!(matches!(
            validate_items(many(MAX_ITEMS + 1)),
            Err(ApiError::LimitReached(_))
        ));
        let big = json!({ "type": "note", "text": "x".repeat(MAX_WATCHLIST_BYTES) });
        assert!(matches!(
            validate_items(vec![big]),
            Err(ApiError::TooLarge(_))
        ));
    }

    #[test]
    fn layouts_keep_unknown_fields_and_newer_versions() {
        let mut v1 = layout();
        v1["theme"] = json!("sepia");
        v1["grid"]["ratio"] = json!([0.3, 0.7]);
        assert_eq!(validate_layout(v1.clone()).unwrap(), v1);
        let v2 = json!({ "version": 2, "tabs": [] });
        assert_eq!(validate_layout(v2.clone()).unwrap(), v2);
    }

    #[test]
    fn bad_layouts_are_refused() {
        let with = |path: &str, v: Value| {
            let mut l = layout();
            *l.pointer_mut(path).unwrap() = v;
            l
        };
        let chart = layout()["charts"][0].clone();
        let mut odd_indicators = chart.clone();
        odd_indicators["indicators"] = json!([1]);
        for bad in [
            json!([]),
            json!({}),
            with("/version", json!(0)),
            with("/version", json!("1")),
            with("/grid", json!("single")),
            with("/grid/kind", json!(1)),
            with("/grid/charts", json!([])),
            with("/grid/charts", json!([1])),
            with("/charts", json!([])),
            with("/charts", json!([chart, chart])),
            with("/charts", json!(vec![chart.clone(); MAX_CHARTS + 1])),
            with("/charts/0/id", json!("chart-2")),
            with("/charts/0/symbol", json!(null)),
            with("/charts/0/timeframe", json!("a\0")),
            with("/charts/0", odd_indicators),
        ] {
            assert!(
                matches!(validate_layout(bad.clone()), Err(ApiError::Validation(_))),
                "{bad}"
            );
        }
        let mut big = layout();
        big["charts"][0]["indicators"] = json!([{ "source": "x".repeat(MAX_LAYOUT_BYTES) }]);
        assert!(matches!(validate_layout(big), Err(ApiError::TooLarge(_))));
    }
}
