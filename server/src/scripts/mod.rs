//! Pine scripts synced across a user's devices (`/api/v1/scripts`), Pine
//! libraries (`/api/v1/libraries`, [`libraries`]) and the scripts published to
//! everyone on this server (`/api/v1/community/scripts`, [`community`]).
//!
//! Scripts work like drawings: every write bumps the script's `version`,
//! writes must name the version they are based on in `If-Match`, and the
//! `ETag` of every response is the new version. Script ids are chosen by the
//! client (a write at version 0 creates the script), so the web app keeps the
//! ids of its `localStorage` scripts and a migration can be retried. Deleting
//! leaves a tombstone (empty source, next version), so other devices learn
//! about it from `GET /scripts` and a stale device cannot resurrect it.
//!
//! After a write, the user's WebSocket connections that sent
//! `scripts_subscribe` get a `scripts_changed` message ([`Notifier`]).
//! Client contract: `docs/api-scripts.md`.

pub mod community;
pub mod libraries;

use std::{
    collections::HashMap,
    sync::{Mutex, MutexGuard, PoisonError},
};

use axum::{
    Json, Router,
    body::Body,
    extract::{Path, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use tokio::sync::broadcast;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    AppState,
    auth::AuthUser,
    drawings::{etag, if_match, if_none_match},
    error::{ApiError, ApiResult, FieldError, Problem},
    paper::handlers::ms,
};

/// Largest script source, in bytes.
pub const MAX_SOURCE_BYTES: usize = 256 * 1024;
/// Largest request body.
pub const MAX_BODY_BYTES: usize = MAX_SOURCE_BYTES + 16 * 1024;
/// Most scripts per user (deleted ones do not count).
pub const MAX_SCRIPTS: i64 = 500;
/// Longest script name, in characters.
pub const MAX_NAME_CHARS: usize = 100;
/// Longest script id (`[A-Za-z0-9_-]`).
pub const MAX_ID_CHARS: usize = 64;
/// Buffered notifications per user before a slow connection lags.
const NOTIFY_CAPACITY: usize = 64;
const PROBLEM: &str = "application/problem+json";

/// Script and library routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/scripts", get(list_scripts))
        .route(
            "/scripts/{id}",
            get(get_script).put(put_script).delete(delete_script),
        )
        .route(
            "/scripts/{id}/library-versions",
            post(libraries::publish_version),
        )
        .route(
            "/scripts/{id}/publication",
            get(community::get_publication)
                .put(community::publish_script)
                .delete(community::unpublish_script),
        )
        .route("/community/scripts", get(community::list_community_scripts))
        .route(
            "/community/scripts/{id}",
            get(community::get_community_script),
        )
        .route("/libraries", get(libraries::list_libraries))
        .route("/libraries/resolve", post(libraries::resolve))
        .route(
            "/libraries/{owner}/{name}",
            get(libraries::get_library).patch(libraries::update_library),
        )
        .route(
            "/libraries/{owner}/{name}/{version}",
            get(libraries::get_version),
        )
}

// ---- Wire types ----

/// What a script declares itself to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ScriptKind {
    Indicator,
    Strategy,
    Library,
}

impl ScriptKind {
    /// From the source's declaration statement; `indicator` without one.
    pub fn of(source: &str) -> Self {
        match candela_pine::script_kind(source) {
            Some(candela_pine::ScriptKind::Strategy) => Self::Strategy,
            Some(candela_pine::ScriptKind::Library) => Self::Library,
            _ => Self::Indicator,
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Indicator => "indicator",
            Self::Strategy => "strategy",
            Self::Library => "library",
        }
    }

    fn parse(s: &str) -> Self {
        match s {
            "strategy" => Self::Strategy,
            "library" => Self::Library,
            _ => Self::Indicator,
        }
    }
}

/// The library a library script publishes to.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct ScriptLibrary {
    /// The `library()` title: the `<Name>` in `import <you>/<Name>/<version>`.
    #[schema(example = "Geo")]
    pub name: String,
    /// The newest published version; `null` before the first.
    pub latest_version: Option<i32>,
    /// Whether other users may import it.
    pub published: bool,
}

/// A Pine script.
#[derive(Debug, Serialize, ToSchema)]
pub struct Script {
    /// Chosen by the client: 1–64 of `A-Z a-z 0-9 _ -`.
    #[schema(example = "6f1c2a7e-3b9d-4d55-9a49-0d1e6c1b2f10")]
    pub id: String,
    pub name: String,
    pub kind: ScriptKind,
    /// Empty for deleted scripts.
    pub source: String,
    /// Grows by one on every write (deletes too). Also the `ETag`.
    pub version: i64,
    /// UTC ms.
    pub created_at: i64,
    /// UTC ms.
    pub updated_at: i64,
    /// A tombstone: the script was deleted (on any device).
    pub deleted: bool,
    /// For library scripts with a valid title: the library it publishes to.
    pub library: Option<ScriptLibrary>,
}

/// A script without its source.
#[derive(Debug, Serialize, ToSchema)]
pub struct ScriptSummary {
    pub id: String,
    pub name: String,
    pub kind: ScriptKind,
    pub version: i64,
    /// UTC ms.
    pub updated_at: i64,
    pub deleted: bool,
    pub library: Option<ScriptLibrary>,
}

/// Every script of the user, deleted ones included (as tombstones).
#[derive(Debug, Serialize, ToSchema)]
pub struct ScriptList {
    /// Sorted by name, then id.
    pub scripts: Vec<ScriptSummary>,
}

/// The new content of a script (`PUT`).
#[derive(Debug, Deserialize, ToSchema)]
pub struct ScriptInput {
    /// 1–100 characters.
    pub name: String,
    /// Pine source, at most 256 KiB. The kind is read from its declaration.
    pub source: String,
}

// ---- Notifications ----

/// What `scripts_changed` tells the user's connections.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ScriptsChanged {
    pub id: String,
    pub version: i64,
    pub deleted: bool,
}

/// Per-user fan-out of [`ScriptsChanged`] to WebSocket connections.
#[derive(Default)]
pub struct Notifier {
    channels: Mutex<HashMap<Uuid, broadcast::Sender<ScriptsChanged>>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    // Every critical section leaves the map consistent.
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Notifier {
    /// A receiver of every change to `user`'s scripts.
    pub fn subscribe(&self, user: Uuid) -> broadcast::Receiver<ScriptsChanged> {
        lock(&self.channels)
            .entry(user)
            .or_insert_with(|| broadcast::channel(NOTIFY_CAPACITY).0)
            .subscribe()
    }

    /// Sends `change` to `user`'s receivers; forgets the channel once nobody listens.
    pub fn notify(&self, user: Uuid, change: ScriptsChanged) {
        let mut channels = lock(&self.channels);
        if let Some(tx) = channels.get(&user)
            && tx.send(change).is_err()
        {
            channels.remove(&user);
        }
    }
}

// ---- Validation ----

fn invalid(field: &'static str, message: impl Into<String>) -> ApiError {
    ApiError::Validation(vec![FieldError {
        field,
        message: message.into(),
    }])
}

/// A script id from a path segment.
pub(crate) fn parse_id(raw: &str) -> ApiResult<String> {
    let ok = !raw.is_empty()
        && raw.len() <= MAX_ID_CHARS
        && raw
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    if ok {
        Ok(raw.to_owned())
    } else {
        Err(invalid("id", "1–64 characters of A-Z, a-z, 0-9, _ and -"))
    }
}

/// A script name or title: 1–100 characters without control characters, trimmed.
pub(crate) fn valid_name(field: &'static str, raw: &str) -> ApiResult<String> {
    let name = raw.trim();
    if name.is_empty()
        || name.chars().count() > MAX_NAME_CHARS
        || name.chars().any(char::is_control)
    {
        return Err(invalid(
            field,
            format!("1–{MAX_NAME_CHARS} characters, no control characters"),
        ));
    }
    Ok(name.to_owned())
}

/// Checks a `PUT` body; returns the trimmed name.
pub fn validate(input: &ScriptInput) -> ApiResult<String> {
    let name = valid_name("name", &input.name)?;
    if input.source.len() > MAX_SOURCE_BYTES {
        return Err(ApiError::TooLarge(format!(
            "a script source takes at most {} KiB",
            MAX_SOURCE_BYTES / 1024
        )));
    }
    if input.source.contains('\0') {
        return Err(invalid("source", "must not contain NUL characters"));
    }
    Ok(name)
}

// ---- Storage ----

struct Row {
    id: String,
    name: String,
    kind: String,
    source: String,
    version: i64,
    created_at: time::OffsetDateTime,
    updated_at: time::OffsetDateTime,
    deleted: bool,
}

/// The user's library row for a library script's title.
async fn script_library(
    state: &AppState,
    user: Uuid,
    kind: ScriptKind,
    source: &str,
) -> ApiResult<Option<ScriptLibrary>> {
    if kind != ScriptKind::Library {
        return Ok(None);
    }
    let Some(name) = candela_pine::libraries::library_title(source)
        .filter(|t| candela_pine::libraries::valid_title(t))
    else {
        return Ok(None);
    };
    let row = sqlx::query!(
        "SELECT latest, published FROM pine_libraries WHERE owner_id = $1 AND name = $2",
        user,
        name
    )
    .fetch_optional(&state.db)
    .await?;
    Ok(Some(ScriptLibrary {
        name,
        latest_version: row.as_ref().map(|r| r.latest),
        published: row.is_some_and(|r| r.published),
    }))
}

async fn to_script(state: &AppState, user: Uuid, r: Row) -> ApiResult<Script> {
    let kind = ScriptKind::parse(&r.kind);
    let library = if r.deleted {
        None
    } else {
        script_library(state, user, kind, &r.source).await?
    };
    Ok(Script {
        id: r.id,
        name: r.name,
        kind,
        source: r.source,
        version: r.version,
        created_at: ms(r.created_at),
        updated_at: ms(r.updated_at),
        deleted: r.deleted,
        library,
    })
}

async fn load(state: &AppState, user: Uuid, id: &str) -> ApiResult<Option<Row>> {
    Ok(sqlx::query_as!(
        Row,
        r#"SELECT id, name, kind, source, version, created_at, updated_at,
                  deleted_at IS NOT NULL AS "deleted!"
           FROM pine_scripts WHERE user_id = $1 AND id = $2"#,
        user,
        id
    )
    .fetch_optional(&state.db)
    .await?)
}

async fn current_version(state: &AppState, user: Uuid, id: &str) -> ApiResult<i64> {
    Ok(sqlx::query_scalar!(
        "SELECT version FROM pine_scripts WHERE user_id = $1 AND id = $2",
        user,
        id
    )
    .fetch_optional(&state.db)
    .await?
    .unwrap_or(0))
}

fn respond(script: Script) -> ApiResult<Response> {
    let tag = HeaderValue::from_str(&etag(script.version)).map_err(ApiError::internal)?;
    Ok(([(header::ETAG, tag)], Json(script)).into_response())
}

// ---- Handlers ----

/// List the user's scripts.
#[utoipa::path(get, path = "/api/v1/scripts", tag = "scripts", operation_id = "list_scripts",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "Every script without its source, deleted ones as tombstones", body = ScriptList),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = PROBLEM),
    ))]
pub async fn list_scripts(
    State(state): State<AppState>,
    user: AuthUser,
) -> ApiResult<Json<ScriptList>> {
    let rows = sqlx::query_as!(
        Row,
        // Only library sources are needed (for the title): skip the rest.
        r#"SELECT id, name, kind,
                  CASE WHEN kind = 'library' AND deleted_at IS NULL THEN source ELSE '' END AS "source!",
                  version, created_at, updated_at, deleted_at IS NOT NULL AS "deleted!"
           FROM pine_scripts WHERE user_id = $1 ORDER BY name, id"#,
        user.user_id
    )
    .fetch_all(&state.db)
    .await?;
    let libs = sqlx::query!(
        "SELECT name, latest, published FROM pine_libraries WHERE owner_id = $1",
        user.user_id
    )
    .fetch_all(&state.db)
    .await?;
    let libs: HashMap<String, (i32, bool)> = libs
        .into_iter()
        .map(|l| (l.name, (l.latest, l.published)))
        .collect();
    let scripts = rows
        .into_iter()
        .map(|r| {
            let kind = ScriptKind::parse(&r.kind);
            let library = (kind == ScriptKind::Library && !r.deleted)
                .then(|| candela_pine::libraries::library_title(&r.source))
                .flatten()
                .filter(|t| candela_pine::libraries::valid_title(t))
                .map(|name| {
                    let row = libs.get(&name);
                    ScriptLibrary {
                        latest_version: row.map(|l| l.0),
                        published: row.is_some_and(|l| l.1),
                        name,
                    }
                });
            ScriptSummary {
                id: r.id,
                name: r.name,
                kind,
                version: r.version,
                updated_at: ms(r.updated_at),
                deleted: r.deleted,
                library,
            }
        })
        .collect();
    Ok(Json(ScriptList { scripts }))
}

/// Get a script.
#[utoipa::path(get, path = "/api/v1/scripts/{id}", tag = "scripts", operation_id = "get_script",
    security(("bearer" = [])),
    params(
        ("id" = String, Path, description = "Script id"),
        ("If-None-Match" = Option<String>, Header, description = "A version as sent in `ETag`: 304 if it is still current"),
    ),
    responses(
        (status = 200, description = "The script (a tombstone if deleted); `ETag` = the version", body = Script,
            headers(("ETag" = String, description = "The quoted version, e.g. `\"3\"`"))),
        (status = 304, description = "Not modified (`If-None-Match`)"),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = PROBLEM),
        (status = 404, description = "`not_found`: no script with this id (version 0)", body = Problem, content_type = PROBLEM),
        (status = 422, description = "`validation_failed`: bad id", body = Problem, content_type = PROBLEM),
    ))]
pub async fn get_script(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let id = parse_id(&id)?;
    let row = load(&state, user.user_id, &id)
        .await?
        .ok_or(ApiError::NotFound)?;
    if if_none_match(&headers, row.version) {
        let tag = HeaderValue::from_str(&etag(row.version)).map_err(ApiError::internal)?;
        return Ok((StatusCode::NOT_MODIFIED, [(header::ETAG, tag)]).into_response());
    }
    respond(to_script(&state, user.user_id, row).await?)
}

/// Create or replace a script.
#[utoipa::path(put, path = "/api/v1/scripts/{id}", tag = "scripts", operation_id = "put_script",
    security(("bearer" = [])),
    params(
        ("id" = String, Path, description = "Script id, chosen by the client when creating"),
        ("If-Match" = String, Header, description = "The version this write is based on, as sent in `ETag` (`\"0\"` creates the script; a tombstone's version restores it)"),
    ),
    request_body = ScriptInput,
    responses(
        (status = 200, description = "Stored; `version` (and `ETag`) is the new version", body = Script,
            headers(("ETag" = String, description = "The new quoted version"))),
        (status = 400, description = "`bad_request`: malformed JSON", body = Problem, content_type = PROBLEM),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = PROBLEM),
        (status = 412, description = "`version_conflict`: the script changed since that version; `ETag` = the current version. Fetch, merge and retry", body = Problem, content_type = PROBLEM,
            headers(("ETag" = String, description = "The current quoted version"))),
        (status = 413, description = "`too_large`: source over 256 KiB", body = Problem, content_type = PROBLEM),
        (status = 422, description = "`validation_failed` (bad id, name, source or `If-Match`) or `limit_reached` (500 scripts)", body = Problem, content_type = PROBLEM),
        (status = 428, description = "`precondition_required`: no `If-Match`", body = Problem, content_type = PROBLEM),
    ))]
pub async fn put_script(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Body,
) -> ApiResult<Response> {
    let id = parse_id(&id)?;
    let expected = if_match(&headers)?;
    let bytes = axum::body::to_bytes(body, MAX_BODY_BYTES)
        .await
        .map_err(|_| {
            ApiError::TooLarge(format!(
                "the request body is over {MAX_BODY_BYTES} bytes; a script source takes at most {MAX_SOURCE_BYTES}"
            ))
        })?;
    let input: ScriptInput = serde_json::from_slice(&bytes).map_err(|_| ApiError::BadRequest)?;
    let name = validate(&input)?;
    let kind = ScriptKind::of(&input.source);
    let user_id = user.user_id;

    let written = if expected == 0 {
        let count = sqlx::query_scalar!(
            r#"SELECT count(*) AS "n!" FROM pine_scripts WHERE user_id = $1 AND deleted_at IS NULL"#,
            user_id
        )
        .fetch_one(&state.db)
        .await?;
        if count >= MAX_SCRIPTS {
            return Err(ApiError::LimitReached(format!(
                "at most {MAX_SCRIPTS} scripts"
            )));
        }
        sqlx::query_as!(
            Row,
            r#"INSERT INTO pine_scripts (user_id, id, name, kind, source, version)
               VALUES ($1, $2, $3, $4, $5, 1)
               ON CONFLICT (user_id, id) DO NOTHING
               RETURNING id, name, kind, source, version, created_at, updated_at,
                         deleted_at IS NOT NULL AS "deleted!""#,
            user_id,
            id,
            name,
            kind.as_str(),
            input.source
        )
        .fetch_optional(&state.db)
        .await?
    } else {
        // Restoring a tombstone counts as a new script for the limit.
        let restoring = sqlx::query_scalar!(
            r#"SELECT deleted_at IS NOT NULL AS "d!" FROM pine_scripts
               WHERE user_id = $1 AND id = $2 AND version = $3"#,
            user_id,
            id,
            expected
        )
        .fetch_optional(&state.db)
        .await?
        .unwrap_or(false);
        if restoring {
            let count = sqlx::query_scalar!(
                r#"SELECT count(*) AS "n!" FROM pine_scripts WHERE user_id = $1 AND deleted_at IS NULL"#,
                user_id
            )
            .fetch_one(&state.db)
            .await?;
            if count >= MAX_SCRIPTS {
                return Err(ApiError::LimitReached(format!(
                    "at most {MAX_SCRIPTS} scripts"
                )));
            }
        }
        sqlx::query_as!(
            Row,
            r#"UPDATE pine_scripts
               SET name = $3, kind = $4, source = $5, version = version + 1,
                   updated_at = now(), deleted_at = NULL
               WHERE user_id = $1 AND id = $2 AND version = $6
               RETURNING id, name, kind, source, version, created_at, updated_at,
                         deleted_at IS NOT NULL AS "deleted!""#,
            user_id,
            id,
            name,
            kind.as_str(),
            input.source,
            expected
        )
        .fetch_optional(&state.db)
        .await?
    };
    let Some(row) = written else {
        let current = current_version(&state, user_id, &id).await?;
        return Err(ApiError::VersionConflict { current });
    };
    state.scripts.notify(
        user_id,
        ScriptsChanged {
            id: row.id.clone(),
            version: row.version,
            deleted: false,
        },
    );
    respond(to_script(&state, user_id, row).await?)
}

/// Delete a script (it stays listed as a tombstone).
#[utoipa::path(delete, path = "/api/v1/scripts/{id}", tag = "scripts", operation_id = "delete_script",
    security(("bearer" = [])),
    params(
        ("id" = String, Path, description = "Script id"),
        ("If-Match" = String, Header, description = "The version this delete is based on, as sent in `ETag`"),
    ),
    responses(
        (status = 200, description = "Deleted: the tombstone with its new version. Published library versions stay", body = Script,
            headers(("ETag" = String, description = "The new quoted version"))),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = PROBLEM),
        (status = 404, description = "`not_found`", body = Problem, content_type = PROBLEM),
        (status = 412, description = "`version_conflict`: the script changed since that version; `ETag` = the current version", body = Problem, content_type = PROBLEM,
            headers(("ETag" = String, description = "The current quoted version"))),
        (status = 422, description = "`validation_failed`: bad id or `If-Match`", body = Problem, content_type = PROBLEM),
        (status = 428, description = "`precondition_required`: no `If-Match`", body = Problem, content_type = PROBLEM),
    ))]
pub async fn delete_script(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let id = parse_id(&id)?;
    let expected = if_match(&headers)?;
    let row = sqlx::query_as!(
        Row,
        r#"UPDATE pine_scripts
           SET source = '', version = version + 1, updated_at = now(),
               deleted_at = coalesce(deleted_at, now())
           WHERE user_id = $1 AND id = $2 AND version = $3
           RETURNING id, name, kind, source, version, created_at, updated_at,
                     deleted_at IS NOT NULL AS "deleted!""#,
        user.user_id,
        id,
        expected
    )
    .fetch_optional(&state.db)
    .await?;
    let Some(row) = row else {
        return match current_version(&state, user.user_id, &id).await? {
            0 => Err(ApiError::NotFound),
            current => Err(ApiError::VersionConflict { current }),
        };
    };
    state.scripts.notify(
        user.user_id,
        ScriptsChanged {
            id: row.id.clone(),
            version: row.version,
            deleted: true,
        },
    );
    respond(to_script(&state, user.user_id, row).await?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids() {
        assert!(parse_id("6f1c2a7e-3b9d_X").is_ok());
        assert!(parse_id("").is_err());
        assert!(parse_id("a/b").is_err());
        assert!(parse_id(&"a".repeat(65)).is_err());
    }

    #[test]
    fn names_and_sources() {
        let ok = ScriptInput {
            name: "  RSI  ".into(),
            source: "//@version=6\nindicator(\"x\")\n".into(),
        };
        assert_eq!(validate(&ok).unwrap(), "RSI");
        let bad = ScriptInput {
            name: " ".into(),
            source: String::new(),
        };
        assert!(matches!(validate(&bad), Err(ApiError::Validation(_))));
        let big = ScriptInput {
            name: "x".into(),
            source: "a".repeat(MAX_SOURCE_BYTES + 1),
        };
        assert!(matches!(validate(&big), Err(ApiError::TooLarge(_))));
    }

    #[test]
    fn kinds() {
        assert_eq!(
            ScriptKind::of("//@version=6\nstrategy(\"s\")\n"),
            ScriptKind::Strategy
        );
        assert_eq!(
            ScriptKind::of("//@version=6\nlibrary(\"L\")\n"),
            ScriptKind::Library
        );
        assert_eq!(ScriptKind::of("plot(close)"), ScriptKind::Indicator);
    }
}
