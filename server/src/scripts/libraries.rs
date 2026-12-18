//! Pine libraries: publishing immutable versions from a library script,
//! the `published` flag, listing what a user may import and resolving
//! `import <owner>/<Name>/<version>` paths (transitively) to sources.
//!
//! Who may import: the owner always; everyone else only while the library
//! is published. Versions never change once written (a database trigger
//! refuses updates), so an import path always means the same source.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

use axum::{
    Json,
    extract::{Path, State},
    http::HeaderMap,
};
use candela_pine::{LibraryPath, LineIndex};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use utoipa::ToSchema;
use uuid::Uuid;

use super::{PROBLEM, parse_id};
use crate::{
    AppState,
    auth::AuthUser,
    drawings::if_match,
    error::{ApiError, ApiResult, FieldError, Problem},
    paper::handlers::ms,
};

/// Most libraries per user.
pub const MAX_LIBRARIES: i64 = 100;
/// Most versions per library.
pub const MAX_VERSIONS: i32 = 1000;
/// Most paths in one resolve request.
pub const MAX_RESOLVE: usize = 32;
/// Most diagnostics reported when a library does not compile.
const MAX_DIAGNOSTICS: usize = 5;

// ---- Wire types ----

/// One exported item of a library version.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct LibraryExport {
    /// `function`, `method`, `type`, `enum` or `constant`.
    #[schema(example = "function")]
    pub kind: String,
    #[schema(example = "mid")]
    pub name: String,
    /// One line, e.g. `mid(float a, float b)`.
    #[schema(example = "mid(float a, float b)")]
    pub signature: String,
    /// The `//@function` (`@type`, `@enum`, `@variable`) text above it.
    pub doc: String,
}

/// A library the user may import.
#[derive(Debug, Serialize, ToSchema)]
pub struct Library {
    /// The owner's username: the first part of the import path.
    #[schema(example = "alice")]
    pub owner: String,
    /// The library title.
    #[schema(example = "Geo")]
    pub name: String,
    /// Importable by every user of this server.
    pub published: bool,
    /// The newest version (versions are 1, 2, … and all stay importable).
    pub latest_version: i32,
    /// The user owns it.
    pub mine: bool,
    /// UTC ms of the last publish or visibility change.
    pub updated_at: i64,
    /// Exports of the newest version.
    pub exports: Vec<LibraryExport>,
}

/// Libraries the user may import: their own and other users' published ones.
#[derive(Debug, Serialize, ToSchema)]
pub struct LibraryList {
    /// Sorted by owner, then name.
    pub libraries: Vec<Library>,
}

/// One version of a library, without its source.
#[derive(Debug, Serialize, ToSchema)]
pub struct LibraryVersionSummary {
    pub version: i32,
    /// UTC ms.
    pub created_at: i64,
    pub exports: Vec<LibraryExport>,
}

/// A library with all its versions.
#[derive(Debug, Serialize, ToSchema)]
pub struct LibraryDetail {
    pub library: Library,
    /// Newest first.
    pub versions: Vec<LibraryVersionSummary>,
}

/// One immutable library version.
#[derive(Debug, Serialize, ToSchema)]
pub struct LibraryVersion {
    #[schema(example = "alice")]
    pub owner: String,
    #[schema(example = "Geo")]
    pub name: String,
    pub version: i32,
    /// `owner/name/version`, as written after `import`.
    #[schema(example = "alice/Geo/3")]
    pub path: String,
    pub source: String,
    /// UTC ms.
    pub created_at: i64,
    pub exports: Vec<LibraryExport>,
}

/// Changes to a library (owner only).
#[derive(Debug, Deserialize, ToSchema)]
pub struct LibraryUpdate {
    /// Let other users import every version.
    pub published: bool,
}

/// What to resolve: import paths and/or a source whose imports to resolve.
#[derive(Debug, Deserialize, ToSchema)]
pub struct ResolveInput {
    /// `owner/Name/version` paths (at most 32).
    #[serde(default)]
    #[schema(example = json!(["alice/Geo/3"]))]
    pub imports: Vec<String>,
    /// A Pine source; its `import` statements are resolved too.
    #[serde(default)]
    pub source: Option<String>,
}

/// One resolved library.
#[derive(Debug, Serialize, ToSchema)]
pub struct ResolvedLibrary {
    #[schema(example = "alice/Geo/3")]
    pub path: String,
    pub source: String,
}

/// A path that could not be resolved.
#[derive(Debug, Serialize, ToSchema)]
pub struct ResolveError {
    pub path: String,
    #[schema(example = "not found, or not published by its owner")]
    pub message: String,
}

/// Every library the request needs, the libraries they import included.
#[derive(Debug, Serialize, ToSchema)]
pub struct ResolveResult {
    /// Dependencies before the libraries that import them.
    pub libraries: Vec<ResolvedLibrary>,
    pub errors: Vec<ResolveError>,
}

// ---- Resolution ----

/// Library sources found for a set of imports.
#[derive(Debug, Default)]
pub struct Resolved {
    /// By path, as written in the imports.
    pub sources: BTreeMap<LibraryPath, String>,
    /// Paths that could not be imported, with the reason.
    pub errors: Vec<(LibraryPath, String)>,
    /// Paths in resolution order (dependencies last).
    order: Vec<LibraryPath>,
}

impl Resolved {
    /// The sources as `"owner/Name/version" -> source` (alerts store this).
    pub fn to_map(&self) -> BTreeMap<String, String> {
        self.sources
            .iter()
            .map(|(p, s)| (p.to_string(), s.clone()))
            .collect()
    }

    /// The sources as a [`candela_pine::LibraryResolver`].
    pub fn resolver(&self) -> HashMap<LibraryPath, String> {
        self.sources
            .iter()
            .map(|(p, s)| (p.clone(), s.clone()))
            .collect()
    }
}

const NOT_VISIBLE: &str = "not found, or not published by its owner";

/// The source of `path` if `user` may import it.
async fn visible_source(db: &PgPool, user: Uuid, path: &LibraryPath) -> ApiResult<Option<String>> {
    let Ok(version) = i32::try_from(path.version) else {
        return Ok(None);
    };
    Ok(sqlx::query_scalar!(
        r#"SELECT v.source FROM pine_library_versions v
           JOIN pine_libraries l ON l.owner_id = v.owner_id AND l.name = v.name
           JOIN users u ON u.id = v.owner_id
           WHERE lower(u.username) = lower($1) AND v.name = $2 AND v.version = $3
             AND (v.owner_id = $4 OR l.published)"#,
        path.owner,
        path.name,
        version,
        user
    )
    .fetch_optional(db)
    .await?)
}

/// Resolves `roots` and everything they import, as `user` may see them.
pub async fn resolve_closure(
    db: &PgPool,
    user: Uuid,
    roots: Vec<LibraryPath>,
) -> ApiResult<Resolved> {
    resolve_closure_with(db, user, roots, &BTreeMap::new()).await
}

/// [`resolve_closure`], taking the sources in `known`
/// (`"owner/Name/version" -> source`) before asking the database.
pub async fn resolve_closure_with(
    db: &PgPool,
    user: Uuid,
    roots: Vec<LibraryPath>,
    known: &BTreeMap<String, String>,
) -> ApiResult<Resolved> {
    let mut out = Resolved::default();
    let mut seen = HashSet::new();
    let mut queue: VecDeque<LibraryPath> = roots.into_iter().collect();
    while let Some(path) = queue.pop_front() {
        if !seen.insert(path.clone()) {
            continue;
        }
        if seen.len() > candela_pine::libraries::MAX_LIBRARIES {
            out.errors.push((
                path,
                format!(
                    "too many libraries (at most {})",
                    candela_pine::libraries::MAX_LIBRARIES
                ),
            ));
            break;
        }
        let source = match known.get(&path.to_string()) {
            Some(s) => Some(s.clone()),
            None => visible_source(db, user, &path).await?,
        };
        match source {
            Some(source) => {
                for imp in candela_pine::imports(&source) {
                    queue.push_back(imp.path);
                }
                out.order.push(path.clone());
                out.sources.insert(path, source);
            }
            None => out.errors.push((path, NOT_VISIBLE.to_owned())),
        }
    }
    Ok(out)
}

/// The import paths of `source`.
pub fn source_imports(source: &str) -> Vec<LibraryPath> {
    candela_pine::imports(source)
        .into_iter()
        .map(|i| i.path)
        .collect()
}

/// Diagnostics of a source as `line:col: message` field errors.
pub fn diag_errors(
    field: &'static str,
    source: &str,
    diags: &[candela_pine::Diagnostic],
) -> Vec<FieldError> {
    let lines = LineIndex::new(source);
    diags
        .iter()
        .take(MAX_DIAGNOSTICS)
        .map(|d| {
            let at = lines.line_col(source, d.span.start);
            FieldError {
                field,
                message: format!("{}:{}: {}", at.line, at.col, d.message),
            }
        })
        .collect()
}

fn exports_json(v: serde_json::Value) -> Vec<LibraryExport> {
    serde_json::from_value(v).unwrap_or_default()
}

fn invalid(field: &'static str, message: impl Into<String>) -> ApiError {
    ApiError::Validation(vec![FieldError {
        field,
        message: message.into(),
    }])
}

// ---- Handlers ----

/// Publish a new library version from a library script.
#[utoipa::path(post, path = "/api/v1/scripts/{id}/library-versions", tag = "libraries", operation_id = "publish_library_version",
    security(("bearer" = [])),
    params(
        ("id" = String, Path, description = "A library script of the user"),
        ("If-Match" = String, Header, description = "The script version to publish, as sent in `ETag`"),
    ),
    responses(
        (status = 200, description = "The new version (`latest + 1`, or 1); older versions stay importable", body = LibraryVersion),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = PROBLEM),
        (status = 404, description = "`not_found`: no such script, or it was deleted", body = Problem, content_type = PROBLEM),
        (status = 412, description = "`version_conflict`: the script changed since that version; `ETag` = the current version", body = Problem, content_type = PROBLEM),
        (status = 422, description = "`validation_failed` (`field` `source`: not a library, does not compile with its imports — one error per diagnostic with `line:column` —, or unchanged since the latest version) or `limit_reached` (100 libraries, 1000 versions)", body = Problem, content_type = PROBLEM),
        (status = 428, description = "`precondition_required`: no `If-Match`", body = Problem, content_type = PROBLEM),
    ))]
pub async fn publish_version(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> ApiResult<Json<LibraryVersion>> {
    let id = parse_id(&id)?;
    let expected = if_match(&headers)?;
    let row = sqlx::query!(
        r#"SELECT source, version, deleted_at IS NOT NULL AS "deleted!"
           FROM pine_scripts WHERE user_id = $1 AND id = $2"#,
        user.user_id,
        id
    )
    .fetch_optional(&state.db)
    .await?
    .filter(|r| !r.deleted)
    .ok_or(ApiError::NotFound)?;
    if row.version != expected {
        return Err(ApiError::VersionConflict {
            current: row.version,
        });
    }
    let source = row.source;
    let Some(name) = candela_pine::libraries::library_title(&source)
        .filter(|t| candela_pine::libraries::valid_title(t))
    else {
        return Err(invalid(
            "source",
            "only scripts declared with library(\"<Title>\") can be published; the title may use letters, digits and _",
        ));
    };
    let resolved = resolve_closure(&state.db, user.user_id, source_imports(&source)).await?;
    if let Some((path, why)) = resolved.errors.first() {
        return Err(invalid("source", format!("cannot import '{path}': {why}")));
    }
    let program = candela_pine::compile_with(&source, &resolved.resolver())
        .map_err(|d| ApiError::Validation(diag_errors("source", &source, &d)))?;
    let Some(lib) = &program.info().library else {
        return Err(invalid("source", "not a library"));
    };
    let exports: Vec<LibraryExport> = lib
        .exports
        .iter()
        .map(|e| LibraryExport {
            kind: e.kind.as_str().to_owned(),
            name: e.name.clone(),
            signature: e.signature.clone(),
            doc: e.doc.clone(),
        })
        .collect();
    let exports_value = serde_json::to_value(&exports).map_err(ApiError::internal)?;

    let mut tx = state.db.begin().await?;
    let latest = sqlx::query!(
        r#"SELECT l.latest, v.source FROM pine_libraries l
           JOIN pine_library_versions v
             ON v.owner_id = l.owner_id AND v.name = l.name AND v.version = l.latest
           WHERE l.owner_id = $1 AND l.name = $2
           FOR UPDATE OF l"#,
        user.user_id,
        name
    )
    .fetch_optional(&mut *tx)
    .await?;
    let version = match latest {
        Some(l) => {
            if l.source == source {
                return Err(invalid(
                    "source",
                    format!("unchanged since version {}", l.latest),
                ));
            }
            if l.latest >= MAX_VERSIONS {
                return Err(ApiError::LimitReached(format!(
                    "at most {MAX_VERSIONS} versions per library"
                )));
            }
            sqlx::query_scalar!(
                r#"UPDATE pine_libraries SET latest = latest + 1, updated_at = now()
                   WHERE owner_id = $1 AND name = $2 RETURNING latest"#,
                user.user_id,
                name
            )
            .fetch_one(&mut *tx)
            .await?
        }
        None => {
            let count = sqlx::query_scalar!(
                r#"SELECT count(*) AS "n!" FROM pine_libraries WHERE owner_id = $1"#,
                user.user_id
            )
            .fetch_one(&mut *tx)
            .await?;
            if count >= MAX_LIBRARIES {
                return Err(ApiError::LimitReached(format!(
                    "at most {MAX_LIBRARIES} libraries"
                )));
            }
            // A concurrent first publish of the same name makes this fail
            // with a unique violation (500); the client retries.
            sqlx::query_scalar!(
                r#"INSERT INTO pine_libraries (owner_id, name, latest) VALUES ($1, $2, 1)
                   RETURNING latest"#,
                user.user_id,
                name
            )
            .fetch_one(&mut *tx)
            .await?
        }
    };
    let created = sqlx::query_scalar!(
        r#"INSERT INTO pine_library_versions (owner_id, name, version, source, script_id, exports)
           VALUES ($1, $2, $3, $4, $5, $6) RETURNING created_at"#,
        user.user_id,
        name,
        version,
        source,
        id,
        exports_value
    )
    .fetch_one(&mut *tx)
    .await?;
    let owner = sqlx::query_scalar!("SELECT username FROM users WHERE id = $1", user.user_id)
        .fetch_one(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Json(LibraryVersion {
        path: format!("{owner}/{name}/{version}"),
        owner,
        name,
        version,
        source,
        created_at: ms(created),
        exports,
    }))
}

struct LibRow {
    owner: String,
    name: String,
    published: bool,
    latest: i32,
    updated_at: time::OffsetDateTime,
    mine: bool,
    exports: serde_json::Value,
}

impl From<LibRow> for Library {
    fn from(r: LibRow) -> Self {
        Library {
            owner: r.owner,
            name: r.name,
            published: r.published,
            latest_version: r.latest,
            mine: r.mine,
            updated_at: ms(r.updated_at),
            exports: exports_json(r.exports),
        }
    }
}

/// One library as `user` may see it.
async fn visible_library(
    db: &PgPool,
    user: Uuid,
    owner: &str,
    name: &str,
) -> ApiResult<Option<(Uuid, LibRow)>> {
    let row = sqlx::query!(
        r#"SELECT l.owner_id, u.username, l.name, l.published, l.latest, l.updated_at,
                  l.owner_id = $1 AS "mine!", v.exports
           FROM pine_libraries l
           JOIN users u ON u.id = l.owner_id
           JOIN pine_library_versions v
             ON v.owner_id = l.owner_id AND v.name = l.name AND v.version = l.latest
           WHERE lower(u.username) = lower($2) AND l.name = $3
             AND (l.owner_id = $1 OR l.published)"#,
        user,
        owner,
        name
    )
    .fetch_optional(db)
    .await?;
    Ok(row.map(|r| {
        (
            r.owner_id,
            LibRow {
                owner: r.username,
                name: r.name,
                published: r.published,
                latest: r.latest,
                updated_at: r.updated_at,
                mine: r.mine,
                exports: r.exports,
            },
        )
    }))
}

/// List the libraries the user may import.
#[utoipa::path(get, path = "/api/v1/libraries", tag = "libraries", operation_id = "list_libraries",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "The user's libraries and other users' published ones", body = LibraryList),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = PROBLEM),
    ))]
pub async fn list_libraries(
    State(state): State<AppState>,
    user: AuthUser,
) -> ApiResult<Json<LibraryList>> {
    let rows = sqlx::query_as!(
        LibRow,
        r#"SELECT u.username AS owner, l.name, l.published, l.latest, l.updated_at,
                  l.owner_id = $1 AS "mine!", v.exports
           FROM pine_libraries l
           JOIN users u ON u.id = l.owner_id
           JOIN pine_library_versions v
             ON v.owner_id = l.owner_id AND v.name = l.name AND v.version = l.latest
           WHERE l.owner_id = $1 OR l.published
           ORDER BY lower(u.username), l.name"#,
        user.user_id
    )
    .fetch_all(&state.db)
    .await?;
    Ok(Json(LibraryList {
        libraries: rows.into_iter().map(Library::from).collect(),
    }))
}

/// Get a library and its versions.
#[utoipa::path(get, path = "/api/v1/libraries/{owner}/{name}", tag = "libraries", operation_id = "get_library",
    security(("bearer" = [])),
    params(
        ("owner" = String, Path, description = "Owner's username (case-insensitive)"),
        ("name" = String, Path, description = "Library title"),
    ),
    responses(
        (status = 200, description = "The library with every version", body = LibraryDetail),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = PROBLEM),
        (status = 404, description = "`not_found`: no such library, or not published", body = Problem, content_type = PROBLEM),
    ))]
pub async fn get_library(
    State(state): State<AppState>,
    user: AuthUser,
    Path((owner, name)): Path<(String, String)>,
) -> ApiResult<Json<LibraryDetail>> {
    let (owner_id, lib) = visible_library(&state.db, user.user_id, &owner, &name)
        .await?
        .ok_or(ApiError::NotFound)?;
    let versions = sqlx::query!(
        r#"SELECT version, created_at, exports FROM pine_library_versions
           WHERE owner_id = $1 AND name = $2 ORDER BY version DESC"#,
        owner_id,
        lib.name
    )
    .fetch_all(&state.db)
    .await?
    .into_iter()
    .map(|v| LibraryVersionSummary {
        version: v.version,
        created_at: ms(v.created_at),
        exports: exports_json(v.exports),
    })
    .collect();
    Ok(Json(LibraryDetail {
        library: lib.into(),
        versions,
    }))
}

/// Publish or unpublish a library (owner only).
#[utoipa::path(patch, path = "/api/v1/libraries/{owner}/{name}", tag = "libraries", operation_id = "update_library",
    security(("bearer" = [])),
    params(
        ("owner" = String, Path, description = "Your username"),
        ("name" = String, Path, description = "Library title"),
    ),
    request_body = LibraryUpdate,
    responses(
        (status = 200, description = "Updated. Unpublishing stops new imports by other users; their existing alerts keep the sources they were created with", body = Library),
        (status = 400, description = "`bad_request`: malformed JSON", body = Problem, content_type = PROBLEM),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = PROBLEM),
        (status = 404, description = "`not_found`: no such library of yours", body = Problem, content_type = PROBLEM),
    ))]
pub async fn update_library(
    State(state): State<AppState>,
    user: AuthUser,
    Path((owner, name)): Path<(String, String)>,
    Json(input): Json<LibraryUpdate>,
) -> ApiResult<Json<Library>> {
    let updated = sqlx::query_scalar!(
        r#"UPDATE pine_libraries l SET published = $4, updated_at = now()
           FROM users u
           WHERE u.id = l.owner_id AND l.owner_id = $1
             AND lower(u.username) = lower($2) AND l.name = $3
           RETURNING l.name"#,
        user.user_id,
        owner,
        name,
        input.published
    )
    .fetch_optional(&state.db)
    .await?
    .ok_or(ApiError::NotFound)?;
    let (_, lib) = visible_library(&state.db, user.user_id, &owner, &updated)
        .await?
        .ok_or(ApiError::NotFound)?;
    Ok(Json(lib.into()))
}

/// Get one library version with its source.
#[utoipa::path(get, path = "/api/v1/libraries/{owner}/{name}/{version}", tag = "libraries", operation_id = "get_library_version",
    security(("bearer" = [])),
    params(
        ("owner" = String, Path, description = "Owner's username (case-insensitive)"),
        ("name" = String, Path, description = "Library title"),
        ("version" = i32, Path, description = "Version (1, 2, …)"),
    ),
    responses(
        (status = 200, description = "The version; it never changes, so clients may cache it forever", body = LibraryVersion),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = PROBLEM),
        (status = 404, description = "`not_found`: no such version, or not published", body = Problem, content_type = PROBLEM),
    ))]
pub async fn get_version(
    State(state): State<AppState>,
    user: AuthUser,
    Path((owner, name, version)): Path<(String, String, i32)>,
) -> ApiResult<Json<LibraryVersion>> {
    let row = sqlx::query!(
        r#"SELECT u.username, v.name, v.version, v.source, v.created_at, v.exports
           FROM pine_library_versions v
           JOIN pine_libraries l ON l.owner_id = v.owner_id AND l.name = v.name
           JOIN users u ON u.id = v.owner_id
           WHERE lower(u.username) = lower($1) AND v.name = $2 AND v.version = $3
             AND (v.owner_id = $4 OR l.published)"#,
        owner,
        name,
        version,
        user.user_id
    )
    .fetch_optional(&state.db)
    .await?
    .ok_or(ApiError::NotFound)?;
    Ok(Json(LibraryVersion {
        path: format!("{}/{}/{}", row.username, row.name, row.version),
        owner: row.username,
        name: row.name,
        version: row.version,
        source: row.source,
        created_at: ms(row.created_at),
        exports: exports_json(row.exports),
    }))
}

/// Resolve import paths to library sources, transitively.
#[utoipa::path(post, path = "/api/v1/libraries/resolve", tag = "libraries", operation_id = "resolve_libraries",
    security(("bearer" = [])),
    request_body = ResolveInput,
    responses(
        (status = 200, description = "Every library needed (the libraries they import too) and the paths that failed", body = ResolveResult),
        (status = 400, description = "`bad_request`: malformed JSON", body = Problem, content_type = PROBLEM),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = PROBLEM),
        (status = 413, description = "`too_large`: source over 256 KiB", body = Problem, content_type = PROBLEM),
        (status = 422, description = "`validation_failed`: a path is not `owner/Name/version`, or over 32 paths", body = Problem, content_type = PROBLEM),
    ))]
pub async fn resolve(
    State(state): State<AppState>,
    user: AuthUser,
    Json(input): Json<ResolveInput>,
) -> ApiResult<Json<ResolveResult>> {
    if input.imports.len() > MAX_RESOLVE {
        return Err(invalid("imports", format!("at most {MAX_RESOLVE} paths")));
    }
    let mut roots = Vec::new();
    for raw in &input.imports {
        let Some(p) = LibraryPath::parse(raw) else {
            return Err(invalid(
                "imports",
                format!("'{raw}' is not a path like 'user/Library/1'"),
            ));
        };
        roots.push(p);
    }
    if let Some(src) = &input.source {
        if src.len() > super::MAX_SOURCE_BYTES {
            return Err(ApiError::TooLarge(
                "a script source takes at most 256 KiB".into(),
            ));
        }
        roots.extend(source_imports(src));
    }
    let resolved = resolve_closure(&state.db, user.user_id, roots).await?;
    let libraries = resolved
        .order
        .iter()
        .rev()
        .filter_map(|p| {
            resolved.sources.get(p).map(|s| ResolvedLibrary {
                path: p.to_string(),
                source: s.clone(),
            })
        })
        .collect();
    let errors = resolved
        .errors
        .iter()
        .map(|(p, m)| ResolveError {
            path: p.to_string(),
            message: m.clone(),
        })
        .collect();
    Ok(Json(ResolveResult { libraries, errors }))
}
