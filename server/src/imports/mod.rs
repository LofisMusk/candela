//! Bringing data over from files a user exported from another platform:
//! watchlists and paper trading history. Pine scripts need no endpoint of
//! their own, they are saved like any other script.
//!
//! The server only reads what it is sent. It never contacts the other
//! platform. File contents are untrusted: they are parsed into checked values,
//! and what a message quotes from them is shortened and stripped of control
//! characters.
//!
//! Client contract: docs/api-paper.md ("Import").

pub mod paper;
pub mod symbols;
pub mod watchlist;

use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, State},
    routing::post,
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::{
    AppState,
    auth::AuthUser,
    error::{ApiResult, Problem},
    extract::ApiJson,
};

/// Request bodies hold the file as a JSON string, whose escapes (quotes, line
/// breaks) can make it longer than the file.
const PAPER_BODY: usize = 2 * candela_paper::import::MAX_FILE_BYTES;
const WATCHLIST_BODY: usize = 2 * watchlist::MAX_BYTES;

pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/imports/watchlist",
            post(preview_watchlist).layer(DefaultBodyLimit::max(WATCHLIST_BODY)),
        )
        .route(
            "/imports/paper/preview",
            post(paper::preview).layer(DefaultBodyLimit::max(PAPER_BODY)),
        )
        .route(
            "/imports/paper",
            post(paper::import).layer(DefaultBodyLimit::max(PAPER_BODY)),
        )
}

/// Part of a file that was left out, with the reason.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[schema(as = ImportSkippedLine)]
pub struct SkippedLine {
    /// 1-based line in the file.
    pub line: u32,
    /// The entry or the symbol on that line, shortened. Untrusted text.
    pub text: String,
    /// Why, in English.
    pub reason: String,
}

/// Untrusted text as quoted in a response: no control characters, shortened.
fn shown(text: &str) -> String {
    let clean: String = text.chars().filter(|c| !c.is_control()).collect();
    if clean.chars().count() <= 80 {
        return clean;
    }
    clean.chars().take(79).chain(['…']).collect()
}

/// A watchlist file.
#[derive(Debug, Deserialize, ToSchema)]
pub struct WatchlistFile {
    /// The file's text, at most 1 MiB and 2,000 entries.
    #[schema(example = "###Indices,CME_MINI:NQ1!,NASDAQ:AAPL")]
    pub content: String,
}

/// Read a watchlist file: which entries have a symbol here. Changes nothing;
/// the client edits the watchlist. Symbols are mapped by name only, the data
/// provider is not asked whether it knows them.
#[utoipa::path(post, path = "/api/v1/imports/watchlist", tag = "imports", operation_id = "preview_watchlist_import",
    security(("bearer" = [])),
    request_body = WatchlistFile,
    responses(
        (status = 200, description = "Entries of the file", body = watchlist::WatchlistImport),
        (status = 400, description = "`bad_request`", body = Problem, content_type = "application/problem+json"),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = "application/problem+json"),
        (status = 413, description = "`too_large`", body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "`validation_failed`: more than 2,000 entries", body = Problem, content_type = "application/problem+json"),
    ))]
pub async fn preview_watchlist(
    State(state): State<AppState>,
    _user: AuthUser,
    ApiJson(req): ApiJson<WatchlistFile>,
) -> ApiResult<Json<watchlist::WatchlistImport>> {
    watchlist::parse(&req.content, state.market.databento.is_some()).map(Json)
}
