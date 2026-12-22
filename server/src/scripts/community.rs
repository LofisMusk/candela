//! Community scripts: indicators and strategies a user publishes to everyone
//! on this server. Always open source: every signed-in user can list them,
//! read the source, put one on a chart and copy it. (Libraries have their own
//! flow, [`super::libraries`].)
//!
//! A publication is a copy of the script's source with a title and a
//! description, one per (author, script id). Publishing again replaces it and
//! bumps `version` when the source changed; unpublishing clears the source
//! but keeps the row, so versions never repeat. Only the author can do
//! either: both are addressed by the author's own script id. Responses name
//! the author by username only.

use axum::{
    Json,
    extract::{Path, State},
    http::HeaderMap,
};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use super::{
    PROBLEM, ScriptKind, invalid,
    libraries::{diag_errors, resolve_closure, source_imports},
    load, parse_id, valid_name,
};
use crate::{
    AppState,
    auth::AuthUser,
    drawings::if_match,
    error::{ApiError, ApiResult, Problem},
    extract::{ApiJson, ApiQuery},
    paper::handlers::ms,
};

/// Most scripts a user has published at the same time.
pub const MAX_PUBLISHED: i64 = 100;
/// Longest description, in characters.
pub const MAX_DESCRIPTION_CHARS: usize = 2000;
/// Longest search text, in characters.
pub const MAX_QUERY_CHARS: usize = 100;
/// Most ids in one `ids` filter.
pub const MAX_IDS: usize = 100;
const DEFAULT_LIMIT: i64 = 30;
const MAX_LIMIT: i64 = 100;
const MAX_OFFSET: i64 = 100_000;

// ---- Wire types ----

/// A published indicator or strategy, without its source.
#[derive(Debug, Serialize, ToSchema)]
pub struct CommunityScriptSummary {
    pub id: Uuid,
    #[schema(example = "Range Filter")]
    pub title: String,
    /// Plain text, possibly empty; may contain line breaks.
    pub description: String,
    /// The author's username.
    #[schema(example = "alice")]
    pub author: String,
    /// `indicator` or `strategy`.
    pub kind: ScriptKind,
    /// Grows by one whenever the author publishes changed source.
    pub version: i32,
    /// First published, UTC ms.
    pub created_at: i64,
    /// Last published, UTC ms.
    pub updated_at: i64,
    /// The user is the author.
    pub mine: bool,
    /// The author's script it was published from; only sent to the author.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub script_id: Option<String>,
}

/// A published indicator or strategy with its source.
#[derive(Debug, Serialize, ToSchema)]
pub struct CommunityScript {
    pub id: Uuid,
    #[schema(example = "Range Filter")]
    pub title: String,
    /// Plain text, possibly empty; may contain line breaks.
    pub description: String,
    /// The author's username.
    #[schema(example = "alice")]
    pub author: String,
    /// `indicator` or `strategy`.
    pub kind: ScriptKind,
    /// Grows by one whenever the author publishes changed source.
    pub version: i32,
    /// First published, UTC ms.
    pub created_at: i64,
    /// Last published, UTC ms.
    pub updated_at: i64,
    /// The user is the author.
    pub mine: bool,
    /// The author's script it was published from; only sent to the author.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub script_id: Option<String>,
    /// `false` only for the author, after unpublishing.
    pub published: bool,
    /// The published source; empty when not published.
    pub source: String,
}

/// A page of published scripts.
#[derive(Debug, Serialize, ToSchema)]
pub struct CommunityPage {
    /// Last published first; with `query`, title matches before the others.
    pub scripts: Vec<CommunityScriptSummary>,
    /// Scripts matching the filters (all pages).
    pub total: i64,
}

/// How a script is presented to others.
#[derive(Debug, Deserialize, ToSchema)]
pub struct PublicationInput {
    /// 1–100 characters.
    #[schema(example = "Range Filter")]
    pub title: String,
    /// Plain text, at most 2000 characters.
    #[serde(default)]
    pub description: String,
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct CommunityQuery {
    /// Text to find in the title, description or author's username
    /// (case-insensitive, at most 100 characters).
    pub query: Option<String>,
    /// Only these scripts: comma-separated ids, at most 100 (e.g. to look for
    /// newer versions of the ones on a chart). Unpublished ones are left out.
    pub ids: Option<String>,
    /// Page size, default 30, max 100.
    pub limit: Option<i64>,
    /// Scripts to skip, default 0.
    pub offset: Option<i64>,
}

// ---- Validation ----

/// Checks a publication's texts; returns them trimmed.
fn validate(input: &PublicationInput) -> ApiResult<(String, String)> {
    let title = valid_name("title", &input.title)?;
    let description = input.description.trim().replace("\r\n", "\n");
    if description.chars().count() > MAX_DESCRIPTION_CHARS
        || description
            .chars()
            .any(|c| c.is_control() && c != '\n' && c != '\t')
    {
        return Err(invalid(
            "description",
            format!("at most {MAX_DESCRIPTION_CHARS} characters, no control characters"),
        ));
    }
    Ok((title, description))
}

/// The search text, trimmed and lowercased; `None` when there is none.
fn search_text(raw: Option<&str>) -> ApiResult<Option<String>> {
    let Some(q) = raw.map(str::trim).filter(|q| !q.is_empty()) else {
        return Ok(None);
    };
    if q.chars().count() > MAX_QUERY_CHARS || q.contains('\0') {
        return Err(invalid(
            "query",
            format!("at most {MAX_QUERY_CHARS} characters"),
        ));
    }
    Ok(Some(q.to_lowercase()))
}

fn parse_ids(raw: Option<&str>) -> ApiResult<Option<Vec<Uuid>>> {
    let Some(raw) = raw else { return Ok(None) };
    let ids = raw
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(Uuid::parse_str)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| invalid("ids", "expected comma-separated ids"))?;
    if ids.len() > MAX_IDS {
        return Err(invalid("ids", format!("at most {MAX_IDS} ids")));
    }
    Ok(Some(ids))
}

/// What `source` declares, if it may be published here.
fn publishable_kind(source: &str) -> ApiResult<ScriptKind> {
    match candela_pine::script_kind(source) {
        Some(candela_pine::ScriptKind::Indicator) => Ok(ScriptKind::Indicator),
        Some(candela_pine::ScriptKind::Strategy) => Ok(ScriptKind::Strategy),
        Some(candela_pine::ScriptKind::Library) => Err(invalid(
            "source",
            "libraries are published as library versions",
        )),
        None => Err(invalid(
            "source",
            "only scripts declared with indicator() or strategy() can be published",
        )),
    }
}

// ---- Storage ----

struct SummaryRow {
    id: Uuid,
    script_id: String,
    title: String,
    description: String,
    kind: String,
    version: i32,
    created_at: time::OffsetDateTime,
    updated_at: time::OffsetDateTime,
    author: String,
    mine: bool,
}

impl From<SummaryRow> for CommunityScriptSummary {
    fn from(r: SummaryRow) -> Self {
        Self {
            id: r.id,
            title: r.title,
            description: r.description,
            author: r.author,
            kind: ScriptKind::parse(&r.kind),
            version: r.version,
            created_at: ms(r.created_at),
            updated_at: ms(r.updated_at),
            mine: r.mine,
            script_id: r.mine.then_some(r.script_id),
        }
    }
}

struct FullRow {
    id: Uuid,
    script_id: String,
    title: String,
    description: String,
    kind: String,
    source: String,
    version: i32,
    published: bool,
    created_at: time::OffsetDateTime,
    updated_at: time::OffsetDateTime,
    author: String,
    mine: bool,
}

impl From<FullRow> for CommunityScript {
    fn from(r: FullRow) -> Self {
        Self {
            id: r.id,
            title: r.title,
            description: r.description,
            author: r.author,
            kind: ScriptKind::parse(&r.kind),
            version: r.version,
            created_at: ms(r.created_at),
            updated_at: ms(r.updated_at),
            mine: r.mine,
            script_id: r.mine.then_some(r.script_id),
            published: r.published,
            source: r.source,
        }
    }
}

/// The user's own publication of script `script_id`, unpublished ones included.
async fn load_own(state: &AppState, user: Uuid, script_id: &str) -> ApiResult<CommunityScript> {
    let row = sqlx::query_as!(
        FullRow,
        r#"SELECT p.id, p.script_id, p.title, p.description, p.kind, p.source, p.version,
                  p.published, p.created_at, p.updated_at, u.username AS author,
                  p.author_id = $1 AS "mine!"
           FROM pine_publications p
           JOIN users u ON u.id = p.author_id
           WHERE p.author_id = $1 AND p.script_id = $2"#,
        user,
        script_id
    )
    .fetch_optional(&state.db)
    .await?
    .ok_or(ApiError::NotFound)?;
    Ok(row.into())
}

// ---- Handlers ----

/// Publish a script to everyone on this server, or publish it again.
#[utoipa::path(put, path = "/api/v1/scripts/{id}/publication", tag = "community", operation_id = "publish_script",
    security(("bearer" = [])),
    params(
        ("id" = String, Path, description = "An indicator or strategy script of the user"),
        ("If-Match" = String, Header, description = "The script version to publish, as sent in `ETag`"),
    ),
    request_body = PublicationInput,
    responses(
        (status = 200, description = "Published: the source is readable by every user of this server. `version` grows by one when the source changed or the script was not published; otherwise only the title and description change", body = CommunityScript),
        (status = 400, description = "`bad_request`: malformed JSON", body = Problem, content_type = PROBLEM),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = PROBLEM),
        (status = 404, description = "`not_found`: no such script, or it was deleted", body = Problem, content_type = PROBLEM),
        (status = 412, description = "`version_conflict`: the script changed since that version; `ETag` = the current version", body = Problem, content_type = PROBLEM),
        (status = 422, description = "`validation_failed` (`field` `title` or `description`; `source`: not an indicator or strategy, imports a library that is not published, or does not compile — one error per diagnostic with `line:column`) or `limit_reached` (100 published scripts)", body = Problem, content_type = PROBLEM),
        (status = 428, description = "`precondition_required`: no `If-Match`", body = Problem, content_type = PROBLEM),
    ))]
pub async fn publish_script(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
    headers: HeaderMap,
    ApiJson(input): ApiJson<PublicationInput>,
) -> ApiResult<Json<CommunityScript>> {
    let id = parse_id(&id)?;
    let expected = if_match(&headers)?;
    let (title, description) = validate(&input)?;
    let script = load(&state, user.user_id, &id)
        .await?
        .filter(|r| !r.deleted)
        .ok_or(ApiError::NotFound)?;
    if script.version != expected {
        return Err(ApiError::VersionConflict {
            current: script.version,
        });
    }
    let source = script.source;
    let kind = publishable_kind(&source)?;
    // Imports are resolved as nobody (no user has the nil id): the author's own
    // unpublished libraries would not load for the people who add the script.
    let resolved = resolve_closure(&state.db, Uuid::nil(), source_imports(&source)).await?;
    if let Some((path, why)) = resolved.errors.first() {
        return Err(invalid("source", format!("cannot import '{path}': {why}")));
    }
    candela_pine::compile_with(&source, &resolved.resolver())
        .map_err(|d| ApiError::Validation(diag_errors("source", &source, &d)))?;

    let others = sqlx::query_scalar!(
        r#"SELECT count(*) AS "n!" FROM pine_publications
           WHERE author_id = $1 AND script_id <> $2 AND published"#,
        user.user_id,
        id
    )
    .fetch_one(&state.db)
    .await?;
    if others >= MAX_PUBLISHED {
        return Err(ApiError::LimitReached(format!(
            "at most {MAX_PUBLISHED} published scripts"
        )));
    }
    // An unpublished row has an empty source, so publishing it again always
    // counts as a change.
    sqlx::query!(
        r#"INSERT INTO pine_publications AS p
             (author_id, script_id, title, description, kind, source)
           VALUES ($1, $2, $3, $4, $5, $6)
           ON CONFLICT (author_id, script_id) DO UPDATE
           SET title = EXCLUDED.title, description = EXCLUDED.description,
               kind = EXCLUDED.kind, source = EXCLUDED.source,
               version = p.version + CASE WHEN p.source = EXCLUDED.source THEN 0 ELSE 1 END,
               published = true, updated_at = now()"#,
        user.user_id,
        id,
        title,
        description,
        kind.as_str(),
        source
    )
    .execute(&state.db)
    .await?;
    Ok(Json(load_own(&state, user.user_id, &id).await?))
}

/// The user's publication of a script.
#[utoipa::path(get, path = "/api/v1/scripts/{id}/publication", tag = "community", operation_id = "get_publication",
    security(("bearer" = [])),
    params(("id" = String, Path, description = "Script id (the script may be deleted since)")),
    responses(
        (status = 200, description = "What is published; after unpublishing, `published` is `false` and `source` empty", body = CommunityScript),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = PROBLEM),
        (status = 404, description = "`not_found`: never published", body = Problem, content_type = PROBLEM),
        (status = 422, description = "`validation_failed`: bad id", body = Problem, content_type = PROBLEM),
    ))]
pub async fn get_publication(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
) -> ApiResult<Json<CommunityScript>> {
    let id = parse_id(&id)?;
    Ok(Json(load_own(&state, user.user_id, &id).await?))
}

/// Unpublish a script.
#[utoipa::path(delete, path = "/api/v1/scripts/{id}/publication", tag = "community", operation_id = "unpublish_script",
    security(("bearer" = [])),
    params(("id" = String, Path, description = "Script id (the script may be deleted since)")),
    responses(
        (status = 200, description = "No longer listed or readable by others. Charts and alerts that use it keep their own copy of the source. Repeating the request changes nothing", body = CommunityScript),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = PROBLEM),
        (status = 404, description = "`not_found`: never published", body = Problem, content_type = PROBLEM),
        (status = 422, description = "`validation_failed`: bad id", body = Problem, content_type = PROBLEM),
    ))]
pub async fn unpublish_script(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
) -> ApiResult<Json<CommunityScript>> {
    let id = parse_id(&id)?;
    sqlx::query!(
        r#"UPDATE pine_publications SET published = false, source = ''
           WHERE author_id = $1 AND script_id = $2 AND published"#,
        user.user_id,
        id
    )
    .execute(&state.db)
    .await?;
    Ok(Json(load_own(&state, user.user_id, &id).await?))
}

/// List and search the scripts published on this server.
#[utoipa::path(get, path = "/api/v1/community/scripts", tag = "community", operation_id = "list_community_scripts",
    security(("bearer" = [])),
    params(CommunityQuery),
    responses(
        (status = 200, description = "Published scripts without their sources, the user's own included", body = CommunityPage),
        (status = 400, description = "`bad_request`: malformed parameters", body = Problem, content_type = PROBLEM),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = PROBLEM),
        (status = 422, description = "`validation_failed`: bad `query`, `ids`, `limit` or `offset`", body = Problem, content_type = PROBLEM),
    ))]
pub async fn list_community_scripts(
    State(state): State<AppState>,
    user: AuthUser,
    ApiQuery(q): ApiQuery<CommunityQuery>,
) -> ApiResult<Json<CommunityPage>> {
    let limit = q.limit.unwrap_or(DEFAULT_LIMIT);
    if !(1..=MAX_LIMIT).contains(&limit) {
        return Err(invalid(
            "limit",
            format!("must be between 1 and {MAX_LIMIT}"),
        ));
    }
    let offset = q.offset.unwrap_or(0);
    if !(0..=MAX_OFFSET).contains(&offset) {
        return Err(invalid(
            "offset",
            format!("must be between 0 and {MAX_OFFSET}"),
        ));
    }
    let text = search_text(q.query.as_deref())?;
    let ids = parse_ids(q.ids.as_deref())?;

    let total = sqlx::query_scalar!(
        r#"SELECT count(*) AS "n!" FROM pine_publications p
           JOIN users u ON u.id = p.author_id
           WHERE p.published
             AND ($1::uuid[] IS NULL OR p.id = ANY($1))
             AND ($2::text IS NULL OR strpos(lower(p.title), $2) > 0
                  OR strpos(lower(p.description), $2) > 0
                  OR strpos(lower(u.username), $2) > 0)"#,
        ids.as_deref() as Option<&[Uuid]>,
        text.as_deref() as Option<&str>
    )
    .fetch_one(&state.db)
    .await?;
    let rows = sqlx::query_as!(
        SummaryRow,
        r#"SELECT p.id, p.script_id, p.title, p.description, p.kind, p.version,
                  p.created_at, p.updated_at, u.username AS author,
                  p.author_id = $3 AS "mine!"
           FROM pine_publications p
           JOIN users u ON u.id = p.author_id
           WHERE p.published
             AND ($1::uuid[] IS NULL OR p.id = ANY($1))
             AND ($2::text IS NULL OR strpos(lower(p.title), $2) > 0
                  OR strpos(lower(p.description), $2) > 0
                  OR strpos(lower(u.username), $2) > 0)
           ORDER BY coalesce(strpos(lower(p.title), $2) = 0, false), p.updated_at DESC, p.id
           LIMIT $4 OFFSET $5"#,
        ids.as_deref() as Option<&[Uuid]>,
        text.as_deref() as Option<&str>,
        user.user_id,
        limit,
        offset
    )
    .fetch_all(&state.db)
    .await?;
    Ok(Json(CommunityPage {
        scripts: rows.into_iter().map(Into::into).collect(),
        total,
    }))
}

/// Get a published script with its source.
#[utoipa::path(get, path = "/api/v1/community/scripts/{id}", tag = "community", operation_id = "get_community_script",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Published script id")),
    responses(
        (status = 200, description = "The script as last published", body = CommunityScript),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = PROBLEM),
        (status = 404, description = "`not_found`: no such script, or not published any more", body = Problem, content_type = PROBLEM),
    ))]
pub async fn get_community_script(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<CommunityScript>> {
    let row = sqlx::query_as!(
        FullRow,
        r#"SELECT p.id, p.script_id, p.title, p.description, p.kind, p.source, p.version,
                  p.published, p.created_at, p.updated_at, u.username AS author,
                  p.author_id = $2 AS "mine!"
           FROM pine_publications p
           JOIN users u ON u.id = p.author_id
           WHERE p.id = $1 AND p.published"#,
        id,
        user.user_id
    )
    .fetch_optional(&state.db)
    .await?
    .ok_or(ApiError::NotFound)?;
    Ok(Json(row.into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(title: &str, description: &str) -> PublicationInput {
        PublicationInput {
            title: title.into(),
            description: description.into(),
        }
    }

    fn field(e: ApiError) -> &'static str {
        match e {
            ApiError::Validation(errors) => errors[0].field,
            other => panic!("expected a validation error, got {other:?}"),
        }
    }

    #[test]
    fn texts() {
        assert_eq!(
            validate(&input("  Range Filter ", " One\r\nTwo\n")).unwrap(),
            ("Range Filter".into(), "One\nTwo".into())
        );
        assert_eq!(field(validate(&input(" ", "")).unwrap_err()), "title");
        assert_eq!(field(validate(&input("a\nb", "")).unwrap_err()), "title");
        assert_eq!(
            field(validate(&input(&"x".repeat(101), "")).unwrap_err()),
            "title"
        );
        assert!(validate(&input("x", &"ż".repeat(2000))).is_ok());
        for bad in ["x".repeat(2001), "a\u{0}b".into()] {
            assert_eq!(
                field(validate(&input("x", &bad)).unwrap_err()),
                "description"
            );
        }
    }

    #[test]
    fn filters() {
        assert_eq!(search_text(None).unwrap(), None);
        assert_eq!(search_text(Some("  ")).unwrap(), None);
        assert_eq!(
            search_text(Some(" RSI % ")).unwrap().as_deref(),
            Some("rsi %")
        );
        assert!(search_text(Some(&"x".repeat(101))).is_err());

        let id = Uuid::from_u128(7);
        assert_eq!(parse_ids(None).unwrap(), None);
        assert_eq!(parse_ids(Some("")).unwrap(), Some(vec![]));
        assert_eq!(
            parse_ids(Some(&format!("{id}, {id}"))).unwrap(),
            Some(vec![id, id])
        );
        assert!(parse_ids(Some("nope")).is_err());
        let many = vec![id.to_string(); MAX_IDS + 1].join(",");
        assert!(parse_ids(Some(&many)).is_err());
    }

    #[test]
    fn only_indicators_and_strategies() {
        assert_eq!(
            publishable_kind("//@version=6\nindicator(\"x\")\nplot(close)\n").unwrap(),
            ScriptKind::Indicator
        );
        assert_eq!(
            publishable_kind("//@version=6\nstrategy(\"x\")\n").unwrap(),
            ScriptKind::Strategy
        );
        for bad in ["//@version=6\nlibrary(\"L\")\n", "plot(close)", ""] {
            assert_eq!(field(publishable_kind(bad).unwrap_err()), "source");
        }
    }
}
