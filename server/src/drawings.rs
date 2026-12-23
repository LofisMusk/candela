//! Chart drawings synced across a user's devices: `/api/v1/drawings`.
//!
//! Each `(user, symbol)` has one document: the symbol's drawings on the price
//! pane as a JSON array of candela-wasm drawing objects (`crates/AGENTS.md`,
//! "TypeScript contract: drawings"), stored as JSON values (key order is not
//! kept) after a structural check ([`validate`]). Every write bumps the document's `version`; writes must name
//! the version they are based on in `If-Match` (optimistic concurrency), and
//! the `ETag` of every response is the new version. Version 0 is the empty
//! document of a symbol that never had drawings (it has no row).
//!
//! After a write, the user's WebSocket connections that sent
//! `drawings_subscribe` get a `drawings_changed` message ([`Notifier`]).
//! Client contract: `docs/api-drawings.md`.

use std::{
    collections::{HashMap, HashSet},
    sync::{Mutex, MutexGuard, PoisonError},
};

use axum::{
    Json, Router,
    body::Body,
    extract::{Path, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use candela_model::Symbol;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::broadcast;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    AppState,
    auth::AuthUser,
    error::{ApiError, ApiResult, FieldError, Problem},
    paper::handlers::ms,
};

/// Most drawings per symbol.
pub const MAX_DRAWINGS: usize = 1000;
/// Largest stored document: the `drawings` array serialised compactly.
pub const MAX_DOCUMENT_BYTES: usize = 512 * 1024;
/// Largest request body (the document plus whitespace and the wrapper).
pub const MAX_BODY_BYTES: usize = MAX_DOCUMENT_BYTES + 64 * 1024;
/// Most symbols with drawings per user (empty documents do not count).
pub const MAX_SYMBOLS: i64 = 2000;
/// Longest drawing `id`, in characters.
pub const MAX_ID_CHARS: usize = 128;
/// Longest drawing `kind`, in characters.
pub const MAX_KIND_CHARS: usize = 64;
/// Longest stored symbol (the `CHECK` in `0006_drawings.sql`).
pub const MAX_SYMBOL_CHARS: usize = 100;
/// Most points of a drawing whose kind this server does not know.
pub const MAX_POINTS: usize = 64;
/// Newest drawing format version this server checks in detail. Newer ones
/// (written by a newer app) are stored after the basic checks only.
pub const FORMAT_VERSION: u64 = 1;
/// Most validation errors reported for one request.
const MAX_ERRORS: usize = 20;
/// Buffered notifications per user before a slow connection lags.
const NOTIFY_CAPACITY: usize = 64;

/// The kinds of format version 1 with the fewest and most points each has (the same list
/// as `DrawingKind` in `candela-chart`; a test in `candela-wasm` compares them).
const KINDS: &[(&str, usize, usize)] = &[
    ("trend_line", 2, 2),
    ("ray", 2, 2),
    ("extended_line", 2, 2),
    ("horizontal_line", 1, 1),
    ("horizontal_ray", 1, 1),
    ("vertical_line", 1, 1),
    ("fib_retracement", 2, 2),
    ("rectangle", 2, 2),
    ("text", 1, 1),
    ("arrow_line", 2, 2),
    ("info_line", 2, 2),
    ("trend_angle", 2, 2),
    ("cross_line", 1, 1),
    ("parallel_channel", 3, 3),
    ("flat_channel", 3, 3),
    ("regression_trend", 2, 2),
    ("pitchfork", 3, 3),
    ("schiff_pitchfork", 3, 3),
    ("modified_schiff_pitchfork", 3, 3),
    ("inside_pitchfork", 3, 3),
    ("long_position", 3, 3),
    ("short_position", 3, 3),
    ("fib_extension", 3, 3),
    ("fib_channel", 3, 3),
    ("fib_time_zones", 2, 2),
    ("fib_fan", 2, 2),
    ("fib_circles", 2, 2),
    ("gann_box", 2, 2),
    ("gann_fan", 2, 2),
    ("ellipse", 2, 2),
    ("circle", 2, 2),
    ("triangle", 3, 3),
    ("rotated_rectangle", 3, 3),
    ("path", 2, MAX_POINTS),
    ("polyline", 2, MAX_POINTS),
    ("arc", 3, 3),
    ("curve", 3, 3),
    ("brush", 2, MAX_POINTS),
    ("highlighter", 2, MAX_POINTS),
    ("arrow_up", 1, 1),
    ("arrow_down", 1, 1),
    ("callout", 2, 2),
    ("price_label", 1, 1),
    ("note", 1, 1),
    ("date_range", 2, 2),
    ("price_range", 2, 2),
    ("date_price_range", 2, 2),
    ("xabcd", 5, 5),
    ("abcd", 4, 4),
    ("head_shoulders", 7, 7),
    ("three_drives", 7, 7),
    ("triangle_pattern", 4, 4),
    ("elliott_impulse", 6, 6),
    ("elliott_correction", 4, 4),
];

/// Drawings routes.
pub fn router() -> Router<AppState> {
    Router::new().route("/drawings", get(list_symbols)).route(
        "/drawings/{symbol}",
        get(get_symbol).put(put_symbol).delete(delete_symbol),
    )
}

// ---- Wire types ----

/// The drawings of one symbol.
#[derive(Debug, Serialize, ToSchema)]
pub struct SymbolDrawings {
    /// Canonical `PROVIDER:TICKER`.
    #[schema(example = "BINANCE:BTCUSDT")]
    pub symbol: String,
    /// Grows by one on every write; 0 = never had drawings. Also the `ETag`.
    pub version: i64,
    /// Last write (UTC ms); `null` at version 0.
    pub updated_at: Option<i64>,
    /// candela-wasm drawing objects (`crates/AGENTS.md`, "TypeScript contract:
    /// drawings") as stored; compare them deeply (key order is not kept).
    #[schema(value_type = Vec<Object>, example = json!([{
        "version": 1, "id": "a1b2c3d4-1", "kind": "trend_line",
        "points": [{ "time": 1765152000000_i64, "price": 101.5 }, { "time": 1765173600000_i64, "price": 104.0 }],
        "style": {}, "locked": false, "visible": true
    }]))]
    pub drawings: Value,
}

/// A symbol's document without its drawings.
#[derive(Debug, Serialize, ToSchema)]
pub struct SymbolSummary {
    #[schema(example = "BINANCE:BTCUSDT")]
    pub symbol: String,
    pub version: i64,
    /// Number of drawings; 0 after the symbol was cleared.
    pub count: i64,
    /// UTC ms.
    pub updated_at: i64,
}

/// Every symbol the user has stored drawings for.
#[derive(Debug, Serialize, ToSchema)]
pub struct SymbolList {
    /// Sorted by symbol. Cleared symbols stay listed with `count` 0.
    pub symbols: Vec<SymbolSummary>,
}

/// The new drawings of a symbol (`PUT`).
#[derive(Debug, Deserialize, ToSchema)]
pub struct DrawingsInput {
    /// Up to 1000 drawing objects with unique ids, at most 512 KiB as compact JSON.
    #[schema(value_type = Vec<Object>)]
    pub drawings: Vec<Value>,
}

// ---- Notifications ----

/// What `drawings_changed` tells the user's other connections.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DrawingsChanged {
    pub symbol: String,
    pub version: i64,
    pub count: i64,
}

/// Per-user fan-out of [`DrawingsChanged`] to WebSocket connections.
#[derive(Default)]
pub struct Notifier {
    channels: Mutex<HashMap<Uuid, broadcast::Sender<DrawingsChanged>>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    // Every critical section leaves the map consistent.
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Notifier {
    /// A receiver of every change to `user`'s drawings.
    pub fn subscribe(&self, user: Uuid) -> broadcast::Receiver<DrawingsChanged> {
        lock(&self.channels)
            .entry(user)
            .or_insert_with(|| broadcast::channel(NOTIFY_CAPACITY).0)
            .subscribe()
    }

    /// Sends `change` to `user`'s receivers; forgets the channel once nobody listens.
    pub fn notify(&self, user: Uuid, change: DrawingsChanged) {
        let mut channels = lock(&self.channels);
        if let Some(tx) = channels.get(&user)
            && tx.send(change).is_err()
        {
            channels.remove(&user);
        }
    }
}

// ---- Validation ----

/// The canonical symbol of a path segment.
fn parse_symbol(raw: &str) -> ApiResult<String> {
    let invalid = |message: &str| {
        ApiError::Validation(vec![FieldError {
            field: "symbol",
            message: message.into(),
        }])
    };
    let symbol = raw
        .parse::<Symbol>()
        .map_err(|_| invalid("expected PROVIDER:TICKER"))?
        .to_string();
    if symbol.chars().count() > MAX_SYMBOL_CHARS || symbol.chars().any(char::is_control) {
        return Err(invalid("at most 100 characters, no control characters"));
    }
    Ok(symbol)
}

fn short_text(v: Option<&Value>, max: usize) -> Result<&str, String> {
    match v {
        Some(Value::String(s))
            if !s.is_empty() && s.chars().count() <= max && !s.chars().any(char::is_control) =>
        {
            Ok(s)
        }
        _ => Err(format!("must be a string of 1–{max} characters")),
    }
}

/// Checks one drawing; returns its id.
///
/// All versions: a JSON object with a string `id` (1–128 characters) and, if
/// present, a positive integer `version`. Version 1 (or none) also needs a
/// string `kind`; for the kinds this server knows, `points` must have the
/// kind's number of `{time, price}` points (integer time, numeric price),
/// `style` must be an object and `locked`/`visible` booleans when present.
/// Unknown kinds and newer versions are kept as sent, so an older server does
/// not lose drawings written by a newer app.
fn check_drawing(d: &Value) -> Result<&str, String> {
    let Value::Object(obj) = d else {
        return Err("must be a JSON object".into());
    };
    let version = match obj.get("version") {
        None | Some(Value::Null) => 1,
        Some(v) => v
            .as_u64()
            .filter(|v| (1..=u64::from(u32::MAX)).contains(v))
            .ok_or("`version` must be a positive integer")?,
    };
    let id = short_text(obj.get("id"), MAX_ID_CHARS).map_err(|e| format!("`id` {e}"))?;
    if version > FORMAT_VERSION {
        return Ok(id);
    }
    let kind = short_text(obj.get("kind"), MAX_KIND_CHARS).map_err(|e| format!("`kind` {e}"))?;
    let expected_points = KINDS
        .iter()
        .find(|(k, ..)| *k == kind)
        .map(|&(_, min, max)| (min, max));
    match (obj.get("points"), expected_points) {
        (Some(Value::Array(points)), Some((min, max))) => {
            if !(min..=max).contains(&points.len()) {
                let n = if min == max {
                    min.to_string()
                } else {
                    format!("{min} to {max}")
                };
                return Err(format!("a {kind} has {n} point(s), got {}", points.len()));
            }
            for p in points {
                let time_ok = p.get("time").is_some_and(|t| t.as_i64().is_some());
                let price_ok = p.get("price").is_some_and(Value::is_number);
                if !(time_ok && price_ok) {
                    return Err(
                        "each point needs an integer `time` (UTC ms) and a numeric `price`".into(),
                    );
                }
            }
        }
        (Some(Value::Array(points)), None) if points.len() <= MAX_POINTS => {}
        (Some(Value::Array(_)), None) => return Err(format!("at most {MAX_POINTS} points")),
        _ => return Err("`points` must be an array".into()),
    }
    if obj
        .get("style")
        .is_some_and(|s| !s.is_object() && !s.is_null())
    {
        return Err("`style` must be an object".into());
    }
    for flag in ["locked", "visible"] {
        if obj.get(flag).is_some_and(|v| !v.is_boolean()) {
            return Err(format!("`{flag}` must be a boolean"));
        }
    }
    Ok(id)
}

/// Checks a symbol's new drawings; returns them as one JSON array.
pub fn validate(drawings: Vec<Value>) -> ApiResult<Value> {
    if drawings.len() > MAX_DRAWINGS {
        return Err(ApiError::LimitReached(format!(
            "at most {MAX_DRAWINGS} drawings per symbol"
        )));
    }
    let mut errors = Vec::new();
    let mut ids = HashSet::new();
    for (i, d) in drawings.iter().enumerate() {
        let problem = match check_drawing(d) {
            Ok(id) if !ids.insert(id) => Some(format!("duplicate id {id:?}")),
            Ok(_) => None,
            Err(e) => Some(e),
        };
        if let Some(message) = problem {
            errors.push(FieldError {
                field: "drawings",
                message: format!("drawing {i}: {message}"),
            });
            if errors.len() == MAX_ERRORS {
                break;
            }
        }
    }
    if !errors.is_empty() {
        return Err(ApiError::Validation(errors));
    }
    let doc = Value::Array(drawings);
    let size = serde_json::to_vec(&doc).map_err(ApiError::internal)?.len();
    if size > MAX_DOCUMENT_BYTES {
        return Err(ApiError::TooLarge(format!(
            "the drawings of one symbol take {size} bytes; at most {MAX_DOCUMENT_BYTES}"
        )));
    }
    Ok(doc)
}

// ---- Conditional requests ----

pub(crate) fn etag(version: i64) -> String {
    format!("\"{version}\"")
}

/// The version named by `If-Match` (one quoted version, as sent in `ETag`).
pub(crate) fn if_match(headers: &HeaderMap) -> ApiResult<i64> {
    let raw = headers
        .get(header::IF_MATCH)
        .ok_or(ApiError::PreconditionRequired)?;
    raw.to_str()
        .ok()
        .map(str::trim)
        .and_then(|v| v.strip_prefix('"')?.strip_suffix('"'))
        .filter(|v| !v.is_empty() && v.len() <= 18 && v.bytes().all(|b| b.is_ascii_digit()))
        .and_then(|v| v.parse::<i64>().ok())
        .ok_or_else(|| {
            ApiError::Validation(vec![FieldError {
                field: "If-Match",
                message: "expected one version as sent in ETag, e.g. \"3\"".into(),
            }])
        })
}

pub(crate) fn if_none_match(headers: &HeaderMap, version: i64) -> bool {
    let tag = etag(version);
    headers
        .get_all(header::IF_NONE_MATCH)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .map(|t| t.trim().trim_start_matches("W/"))
        .any(|t| t == tag)
}

fn respond(doc: SymbolDrawings) -> ApiResult<Response> {
    let tag = HeaderValue::from_str(&etag(doc.version)).map_err(ApiError::internal)?;
    Ok(([(header::ETAG, tag)], Json(doc)).into_response())
}

// ---- Storage ----

fn empty(symbol: String) -> SymbolDrawings {
    SymbolDrawings {
        symbol,
        version: 0,
        updated_at: None,
        drawings: Value::Array(Vec::new()),
    }
}

async fn load(state: &AppState, user: Uuid, symbol: String) -> ApiResult<SymbolDrawings> {
    let row = sqlx::query!(
        r#"SELECT version, drawings, updated_at FROM chart_drawings
           WHERE user_id = $1 AND symbol = $2"#,
        user,
        symbol
    )
    .fetch_optional(&state.db)
    .await?;
    Ok(match row {
        Some(r) => SymbolDrawings {
            symbol,
            version: r.version,
            updated_at: Some(ms(r.updated_at)),
            drawings: r.drawings,
        },
        None => empty(symbol),
    })
}

async fn current_version(state: &AppState, user: Uuid, symbol: &str) -> ApiResult<i64> {
    Ok(sqlx::query_scalar!(
        "SELECT version FROM chart_drawings WHERE user_id = $1 AND symbol = $2",
        user,
        symbol
    )
    .fetch_optional(&state.db)
    .await?
    .unwrap_or(0))
}

/// Replaces `symbol`'s drawings if its current version is `expected`.
async fn write(
    state: &AppState,
    user: Uuid,
    symbol: String,
    expected: i64,
    drawings: Value,
) -> ApiResult<SymbolDrawings> {
    let count = drawings.as_array().map_or(0, Vec::len);
    if count > 0 {
        let others = sqlx::query_scalar!(
            r#"SELECT count(*) AS "n!" FROM chart_drawings
               WHERE user_id = $1 AND symbol <> $2 AND jsonb_array_length(drawings) > 0"#,
            user,
            symbol
        )
        .fetch_one(&state.db)
        .await?;
        if others >= MAX_SYMBOLS {
            return Err(ApiError::LimitReached(format!(
                "drawings on at most {MAX_SYMBOLS} symbols"
            )));
        }
    }

    let written = if expected == 0 {
        if count == 0 {
            // Nothing to store: version 0 already is the empty document.
            return match current_version(state, user, &symbol).await? {
                0 => Ok(empty(symbol)),
                current => Err(ApiError::VersionConflict { current }),
            };
        }
        sqlx::query!(
            r#"INSERT INTO chart_drawings (user_id, symbol, version, drawings)
               VALUES ($1, $2, 1, $3)
               ON CONFLICT (user_id, symbol) DO NOTHING
               RETURNING version, updated_at"#,
            user,
            symbol,
            drawings
        )
        .fetch_optional(&state.db)
        .await?
        .map(|r| (r.version, r.updated_at))
    } else {
        sqlx::query!(
            r#"UPDATE chart_drawings
               SET drawings = $3, version = version + 1, updated_at = now()
               WHERE user_id = $1 AND symbol = $2 AND version = $4
               RETURNING version, updated_at"#,
            user,
            symbol,
            drawings,
            expected
        )
        .fetch_optional(&state.db)
        .await?
        .map(|r| (r.version, r.updated_at))
    };
    let Some((version, updated_at)) = written else {
        let current = current_version(state, user, &symbol).await?;
        return Err(ApiError::VersionConflict { current });
    };
    state.drawings.notify(
        user,
        DrawingsChanged {
            symbol: symbol.clone(),
            version,
            count: i64::try_from(count).unwrap_or(i64::MAX),
        },
    );
    Ok(SymbolDrawings {
        symbol,
        version,
        updated_at: Some(ms(updated_at)),
        drawings,
    })
}

// ---- Handlers ----

const PROBLEM: &str = "application/problem+json";

/// List the symbols with stored drawings.
#[utoipa::path(get, path = "/api/v1/drawings", tag = "drawings", operation_id = "list_drawing_symbols",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "Every stored symbol with its version and drawing count", body = SymbolList),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = PROBLEM),
    ))]
pub async fn list_symbols(
    State(state): State<AppState>,
    user: AuthUser,
) -> ApiResult<Json<SymbolList>> {
    let rows = sqlx::query!(
        r#"SELECT symbol, version, jsonb_array_length(drawings) AS "count!", updated_at
           FROM chart_drawings WHERE user_id = $1 ORDER BY symbol"#,
        user.user_id
    )
    .fetch_all(&state.db)
    .await?;
    Ok(Json(SymbolList {
        symbols: rows
            .into_iter()
            .map(|r| SymbolSummary {
                symbol: r.symbol,
                version: r.version,
                count: i64::from(r.count),
                updated_at: ms(r.updated_at),
            })
            .collect(),
    }))
}

/// Get a symbol's drawings.
#[utoipa::path(get, path = "/api/v1/drawings/{symbol}", tag = "drawings", operation_id = "get_symbol_drawings",
    security(("bearer" = [])),
    params(
        ("symbol" = String, Path, description = "`PROVIDER:TICKER` (URL-encode it)", example = "BINANCE:BTCUSDT"),
        ("If-None-Match" = Option<String>, Header, description = "A version as sent in `ETag`: 304 if it is still current"),
    ),
    responses(
        (status = 200, description = "The drawings (version 0 and `[]` if the symbol has none); `ETag` = the version", body = SymbolDrawings,
            headers(("ETag" = String, description = "The quoted version, e.g. `\"3\"`"))),
        (status = 304, description = "Not modified (`If-None-Match`)"),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = PROBLEM),
        (status = 422, description = "`validation_failed`: not `PROVIDER:TICKER`", body = Problem, content_type = PROBLEM),
    ))]
pub async fn get_symbol(
    State(state): State<AppState>,
    user: AuthUser,
    Path(symbol): Path<String>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let symbol = parse_symbol(&symbol)?;
    let doc = load(&state, user.user_id, symbol).await?;
    if if_none_match(&headers, doc.version) {
        let tag = HeaderValue::from_str(&etag(doc.version)).map_err(ApiError::internal)?;
        return Ok((StatusCode::NOT_MODIFIED, [(header::ETAG, tag)]).into_response());
    }
    respond(doc)
}

/// Replace a symbol's drawings.
#[utoipa::path(put, path = "/api/v1/drawings/{symbol}", tag = "drawings", operation_id = "put_symbol_drawings",
    security(("bearer" = [])),
    params(
        ("symbol" = String, Path, description = "`PROVIDER:TICKER` (URL-encode it)", example = "BINANCE:BTCUSDT"),
        ("If-Match" = String, Header, description = "The version this write is based on, as sent in `ETag` (`\"0\"` for a symbol without drawings)"),
    ),
    request_body = DrawingsInput,
    responses(
        (status = 200, description = "Stored; `version` (and `ETag`) is the new version", body = SymbolDrawings,
            headers(("ETag" = String, description = "The new quoted version"))),
        (status = 400, description = "`bad_request`: malformed JSON", body = Problem, content_type = PROBLEM),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = PROBLEM),
        (status = 412, description = "`version_conflict`: the drawings changed since that version; `ETag` = the current version. Fetch, merge and retry", body = Problem, content_type = PROBLEM,
            headers(("ETag" = String, description = "The current quoted version"))),
        (status = 413, description = "`too_large`: over 512 KiB", body = Problem, content_type = PROBLEM),
        (status = 422, description = "`validation_failed` (bad symbol, `If-Match` or drawing; `errors` name each drawing by index) or `limit_reached` (1000 drawings per symbol, 2000 symbols)", body = Problem, content_type = PROBLEM),
        (status = 428, description = "`precondition_required`: no `If-Match`", body = Problem, content_type = PROBLEM),
    ))]
pub async fn put_symbol(
    State(state): State<AppState>,
    user: AuthUser,
    Path(symbol): Path<String>,
    headers: HeaderMap,
    body: Body,
) -> ApiResult<Response> {
    let symbol = parse_symbol(&symbol)?;
    let expected = if_match(&headers)?;
    let bytes = axum::body::to_bytes(body, MAX_BODY_BYTES)
        .await
        .map_err(|_| {
            ApiError::TooLarge(format!(
                "the request body is over {MAX_BODY_BYTES} bytes; drawings of one symbol take at most {MAX_DOCUMENT_BYTES}"
            ))
        })?;
    let input: DrawingsInput = serde_json::from_slice(&bytes).map_err(|_| ApiError::BadRequest)?;
    let drawings = validate(input.drawings)?;
    respond(write(&state, user.user_id, symbol, expected, drawings).await?)
}

/// Remove all of a symbol's drawings.
#[utoipa::path(delete, path = "/api/v1/drawings/{symbol}", tag = "drawings", operation_id = "delete_symbol_drawings",
    security(("bearer" = [])),
    params(
        ("symbol" = String, Path, description = "`PROVIDER:TICKER` (URL-encode it)", example = "BINANCE:BTCUSDT"),
        ("If-Match" = String, Header, description = "The version this delete is based on, as sent in `ETag`"),
    ),
    responses(
        (status = 200, description = "Cleared: the empty document with its new version (the version keeps growing)", body = SymbolDrawings,
            headers(("ETag" = String, description = "The new quoted version"))),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = PROBLEM),
        (status = 412, description = "`version_conflict`: the drawings changed since that version; `ETag` = the current version", body = Problem, content_type = PROBLEM,
            headers(("ETag" = String, description = "The current quoted version"))),
        (status = 422, description = "`validation_failed`: bad symbol or `If-Match`", body = Problem, content_type = PROBLEM),
        (status = 428, description = "`precondition_required`: no `If-Match`", body = Problem, content_type = PROBLEM),
    ))]
pub async fn delete_symbol(
    State(state): State<AppState>,
    user: AuthUser,
    Path(symbol): Path<String>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let symbol = parse_symbol(&symbol)?;
    let expected = if_match(&headers)?;
    respond(
        write(
            &state,
            user.user_id,
            symbol,
            expected,
            Value::Array(Vec::new()),
        )
        .await?,
    )
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn trend(id: &str) -> Value {
        json!({
            "version": 1, "id": id, "kind": "trend_line",
            "points": [{ "time": 1, "price": 1.5 }, { "time": 2, "price": 2 }],
            "style": { "color": "#FF0000FF" }, "locked": false, "visible": true
        })
    }

    fn messages(err: ApiError) -> Vec<String> {
        match err {
            ApiError::Validation(errors) => errors.into_iter().map(|e| e.message).collect(),
            other => panic!("expected validation_failed, got {other:?}"),
        }
    }

    #[test]
    fn accepts_every_kind_and_keeps_entries_as_sent() {
        let mut list = Vec::new();
        for (kind, min, max) in KINDS {
            for n in [min, max] {
                let points: Vec<Value> = (0..*n)
                    .map(|p| json!({ "time": 1_765_152_000_000_i64 + p as i64, "price": 100.25 }))
                    .collect();
                let id = format!("d{}", list.len());
                list.push(
                    json!({ "id": id, "kind": kind, "points": points, "future": { "x": 1 } }),
                );
            }
        }
        let doc = validate(list.clone()).unwrap();
        assert_eq!(doc, Value::Array(list));
    }

    #[test]
    fn newer_versions_and_unknown_kinds_are_kept() {
        let newer = json!({ "version": 2, "id": "n1", "shape": "anything" });
        let unknown = json!({ "id": "u1", "kind": "speed_lines", "points": [{ "time": 1, "price": 1 }, { "time": 2, "price": 1 }, { "time": 3, "price": 1 }] });
        assert!(validate(vec![newer, unknown]).is_ok());
    }

    #[test]
    fn rejects_bad_drawings_by_index() {
        let errors = messages(
            validate(vec![
                trend("a"),
                json!("not an object"),
                json!({ "kind": "ray", "points": [] }),
                json!({ "id": "b", "kind": "ray", "points": [{ "time": 1, "price": 1 }] }),
                json!({ "id": "c", "kind": "text", "points": [{ "time": 1.5, "price": 1 }] }),
                json!({ "id": "d", "kind": "text", "points": [{ "time": 1, "price": "1" }] }),
                json!({ "id": "e", "version": 0, "kind": "text" }),
                json!({ "id": "f", "kind": "text", "points": [{ "time": 1, "price": 1 }], "locked": "no" }),
                json!({ "id": "g", "kind": "text", "points": [{ "time": 1, "price": 1 }], "style": [] }),
                json!({ "id": "p", "kind": "path", "points": vec![json!({ "time": 1, "price": 1 }); 65] }),
                json!({ "id": "", "kind": "text" }),
                json!({ "id": "h" }),
                trend("a"),
            ])
            .unwrap_err(),
        );
        let at: Vec<&str> = errors
            .iter()
            .map(|m| m.split(':').next().unwrap())
            .collect();
        assert_eq!(
            at,
            [
                "drawing 1",
                "drawing 2",
                "drawing 3",
                "drawing 4",
                "drawing 5",
                "drawing 6",
                "drawing 7",
                "drawing 8",
                "drawing 9",
                "drawing 10",
                "drawing 11",
                "drawing 12"
            ]
        );
        assert!(errors[2].contains("2 point(s), got 1"), "{}", errors[2]);
        assert!(errors[8].contains("2 to 64 point(s), got 65"));
        assert!(errors[11].contains("duplicate id \"a\""), "{}", errors[11]);
    }

    #[test]
    fn limits() {
        let many: Vec<Value> = (0..=MAX_DRAWINGS)
            .map(|i| trend(&format!("d{i}")))
            .collect();
        assert!(matches!(validate(many), Err(ApiError::LimitReached(_))));

        let big = "x".repeat(MAX_DOCUMENT_BYTES);
        let mut d = trend("big");
        d["style"]["text"] = json!(big);
        assert!(matches!(validate(vec![d]), Err(ApiError::TooLarge(_))));

        let long_id = "i".repeat(MAX_ID_CHARS + 1);
        assert_eq!(
            messages(validate(vec![trend(&long_id)]).unwrap_err()).len(),
            1
        );
    }

    #[test]
    fn symbols_are_canonical() {
        assert_eq!(parse_symbol("binance:BTCUSDT").unwrap(), "BINANCE:BTCUSDT");
        assert!(parse_symbol("BTCUSDT").is_err());
        assert!(parse_symbol(&format!("X:{}", "T".repeat(100))).is_err());
    }

    #[test]
    fn conditional_headers() {
        let mut h = HeaderMap::new();
        assert!(matches!(if_match(&h), Err(ApiError::PreconditionRequired)));
        for (raw, ok) in [
            ("\"3\"", Some(3)),
            (" \"0\" ", Some(0)),
            ("3", None),
            ("*", None),
            ("W/\"3\"", None),
            ("\"-1\"", None),
            ("\"1\", \"2\"", None),
        ] {
            h.insert(header::IF_MATCH, HeaderValue::from_static(raw));
            assert_eq!(if_match(&h).ok(), ok, "{raw}");
        }
        h.insert(
            header::IF_NONE_MATCH,
            HeaderValue::from_static("\"2\", W/\"5\""),
        );
        assert!(if_none_match(&h, 5));
        assert!(if_none_match(&h, 2));
        assert!(!if_none_match(&h, 3));
    }
}
