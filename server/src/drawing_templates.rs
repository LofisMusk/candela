//! Drawing templates: named styles for one kind of drawing, `/api/v1/drawing-templates`.
//!
//! The sibling of indicator templates ([`crate::templates`]) with the same rules:
//! the content is opaque JSON after a structural check ([`validate_settings`]),
//! the server is the only copy, writes need `If-Match`, deletes are plain. A
//! style is small, so the list carries the contents and there is no `GET` of a
//! single template. Client contract: `docs/api-templates.md`.

use axum::{
    Json, Router,
    body::Body,
    extract::{Path, Query, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, put},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use crate::{
    AppState,
    auth::AuthUser,
    drawings::{MAX_KIND_CHARS, etag, if_match},
    error::{ApiError, ApiResult, Problem},
    paper::handlers::ms,
    scripts::{parse_id, valid_name},
    templates::{has_nul, invalid},
};

/// Most templates per user, all kinds together.
pub const MAX_TEMPLATES: i64 = 200;
/// Largest `settings` object as compact JSON (40 levels with colours take 3 KiB).
pub const MAX_SETTINGS_BYTES: usize = 16 * 1024;
/// Largest request body (the settings plus whitespace and the wrapper).
pub const MAX_BODY_BYTES: usize = MAX_SETTINGS_BYTES + 16 * 1024;
const PROBLEM: &str = "application/problem+json";

/// Drawing template routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/drawing-templates", get(list_templates))
        .route(
            "/drawing-templates/{id}",
            put(put_template).delete(delete_template),
        )
}

// ---- Wire types ----

/// A drawing template.
#[derive(Debug, Serialize, ToSchema)]
pub struct DrawingTemplate {
    /// Chosen by the client: 1–64 of `A-Z a-z 0-9 _ -`.
    #[schema(example = "6f1c2a7e-3b9d-4d55-9a49-0d1e6c1b2f10")]
    pub id: String,
    /// The kind of drawing it is for.
    #[schema(example = "trend_line")]
    pub kind: String,
    #[schema(example = "Support")]
    pub name: String,
    /// Grows by one on every write. Also the `ETag`.
    pub version: i64,
    /// UTC ms.
    pub updated_at: i64,
    /// `{ style, position? }` as the client wrote it (`docs/api-templates.md`).
    #[schema(value_type = Object, example = json!({ "style": { "color": "#F23645FF", "width": 2, "lineStyle": "dashed" } }))]
    pub settings: Value,
}

/// The user's drawing templates.
#[derive(Debug, Serialize, ToSchema)]
pub struct DrawingTemplateList {
    /// Sorted by name (ignoring case), then id.
    pub templates: Vec<DrawingTemplate>,
}

/// The new content of a template (`PUT`).
#[derive(Debug, Deserialize, ToSchema)]
pub struct DrawingTemplateInput {
    /// 1–100 characters.
    pub name: String,
    /// The kind of drawing, 1–64 of `a-z 0-9 _`. A new template needs it. It never
    /// changes, so later writes may leave it out; another kind is refused.
    pub kind: Option<String>,
    /// `{ style, position? }`, at most 16 KiB as compact JSON. Absent keeps the
    /// stored ones (rename); a new template needs them.
    #[schema(value_type = Option<Object>)]
    pub settings: Option<Value>,
}

/// Query of `GET /drawing-templates`.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ListQuery {
    /// Only templates for this kind of drawing.
    pub kind: Option<String>,
}

// ---- Validation ----

/// Checks the name of a drawing kind. Unknown ones are fine: the app may be newer.
fn valid_kind(kind: &str) -> ApiResult<()> {
    let ok = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_';
    if kind.is_empty() || kind.len() > MAX_KIND_CHARS || !kind.chars().all(ok) {
        return Err(invalid(
            "kind",
            format!("1–{MAX_KIND_CHARS} of `a-z 0-9 _`"),
        ));
    }
    Ok(())
}

/// Checks a template's settings: an object with a `style` object and, if present,
/// a `position` object. Everything else is the client's, so an older server keeps
/// what a newer app wrote.
pub fn validate_settings(settings: &Value) -> ApiResult<()> {
    if !settings.get("style").is_some_and(Value::is_object) {
        return Err(invalid("settings", "`style` must be an object"));
    }
    if settings.get("position").is_some_and(|p| !p.is_object()) {
        return Err(invalid("settings", "`position` must be an object"));
    }
    if has_nul(settings) {
        return Err(invalid("settings", "must not contain NUL characters"));
    }
    let size = serde_json::to_vec(settings)
        .map_err(ApiError::internal)?
        .len();
    if size > MAX_SETTINGS_BYTES {
        return Err(ApiError::TooLarge(format!(
            "the settings take {size} bytes; at most {MAX_SETTINGS_BYTES}"
        )));
    }
    Ok(())
}

// ---- Storage ----

/// Why a conditional write matched no row: gone, or changed meanwhile.
async fn conflict(state: &AppState, user: Uuid, id: &str) -> ApiError {
    let current = sqlx::query_scalar!(
        "SELECT version FROM drawing_templates WHERE user_id = $1 AND id = $2",
        user,
        id
    )
    .fetch_optional(&state.db)
    .await;
    match current {
        Ok(Some(current)) => ApiError::VersionConflict { current },
        Ok(None) => ApiError::NotFound,
        Err(e) => e.into(),
    }
}

async fn create(
    state: &AppState,
    user: Uuid,
    id: &str,
    kind: &str,
    name: &str,
    settings: &Value,
) -> ApiResult<Option<DrawingTemplate>> {
    let count = sqlx::query_scalar!(
        r#"SELECT count(*) AS "n!" FROM drawing_templates WHERE user_id = $1"#,
        user
    )
    .fetch_one(&state.db)
    .await?;
    if count >= MAX_TEMPLATES {
        return Err(ApiError::LimitReached(format!(
            "at most {MAX_TEMPLATES} drawing templates"
        )));
    }
    let row = sqlx::query!(
        r#"INSERT INTO drawing_templates (user_id, id, kind, name, version, settings)
           VALUES ($1, $2, $3, $4, 1, $5)
           ON CONFLICT (user_id, id) DO NOTHING
           RETURNING id, kind, name, version, settings, updated_at"#,
        user,
        id,
        kind,
        name,
        settings
    )
    .fetch_optional(&state.db)
    .await?;
    Ok(row.map(|r| DrawingTemplate {
        id: r.id,
        kind: r.kind,
        name: r.name,
        version: r.version,
        updated_at: ms(r.updated_at),
        settings: r.settings,
    }))
}

async fn update(
    state: &AppState,
    user: Uuid,
    id: &str,
    expected: i64,
    input: DrawingTemplateInput,
) -> ApiResult<Option<DrawingTemplate>> {
    if let Some(kind) = &input.kind {
        let stored = sqlx::query_scalar!(
            "SELECT kind FROM drawing_templates WHERE user_id = $1 AND id = $2",
            user,
            id
        )
        .fetch_optional(&state.db)
        .await?
        .ok_or(ApiError::NotFound)?;
        if stored != *kind {
            return Err(invalid(
                "kind",
                format!("this template is for {stored} drawings"),
            ));
        }
    }
    let row = sqlx::query!(
        r#"UPDATE drawing_templates
           SET name = $3, settings = COALESCE($4, settings),
               version = version + 1, updated_at = now()
           WHERE user_id = $1 AND id = $2 AND version = $5
           RETURNING id, kind, name, version, settings, updated_at"#,
        user,
        id,
        input.name,
        input.settings,
        expected
    )
    .fetch_optional(&state.db)
    .await?;
    Ok(row.map(|r| DrawingTemplate {
        id: r.id,
        kind: r.kind,
        name: r.name,
        version: r.version,
        updated_at: ms(r.updated_at),
        settings: r.settings,
    }))
}

// ---- Handlers ----

/// List the user's drawing templates.
#[utoipa::path(get, path = "/api/v1/drawing-templates", tag = "templates", operation_id = "list_drawing_templates",
    security(("bearer" = [])),
    params(ListQuery),
    responses(
        (status = 200, description = "The templates with their settings", body = DrawingTemplateList),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = PROBLEM),
        (status = 422, description = "`validation_failed`: bad kind", body = Problem, content_type = PROBLEM),
    ))]
pub async fn list_templates(
    State(state): State<AppState>,
    user: AuthUser,
    Query(query): Query<ListQuery>,
) -> ApiResult<Json<DrawingTemplateList>> {
    if let Some(kind) = &query.kind {
        valid_kind(kind)?;
    }
    let rows = sqlx::query!(
        r#"SELECT id, kind, name, version, settings, updated_at
           FROM drawing_templates
           WHERE user_id = $1 AND ($2::text IS NULL OR kind = $2)
           ORDER BY lower(name), id"#,
        user.user_id,
        query.kind
    )
    .fetch_all(&state.db)
    .await?;
    Ok(Json(DrawingTemplateList {
        templates: rows
            .into_iter()
            .map(|r| DrawingTemplate {
                id: r.id,
                kind: r.kind,
                name: r.name,
                version: r.version,
                updated_at: ms(r.updated_at),
                settings: r.settings,
            })
            .collect(),
    }))
}

/// Create, overwrite or rename a drawing template.
#[utoipa::path(put, path = "/api/v1/drawing-templates/{id}", tag = "templates", operation_id = "put_drawing_template",
    security(("bearer" = [])),
    params(
        ("id" = String, Path, description = "Template id, chosen by the client"),
        ("If-Match" = String, Header, description = "The version this write is based on, as sent in `ETag` (`\"0\"` creates the template)"),
    ),
    request_body = DrawingTemplateInput,
    responses(
        (status = 200, description = "Stored; `version` (and `ETag`) is the new version", body = DrawingTemplate,
            headers(("ETag" = String, description = "The new quoted version"))),
        (status = 400, description = "`bad_request`: malformed JSON", body = Problem, content_type = PROBLEM),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = PROBLEM),
        (status = 404, description = "`not_found`: deleted since that version", body = Problem, content_type = PROBLEM),
        (status = 412, description = "`version_conflict`: changed since that version; `ETag` = the current version", body = Problem, content_type = PROBLEM,
            headers(("ETag" = String, description = "The current quoted version"))),
        (status = 413, description = "`too_large`: over 16 KiB", body = Problem, content_type = PROBLEM),
        (status = 422, description = "`validation_failed` (bad id, name, kind, `If-Match` or settings) or `limit_reached` (200 templates)", body = Problem, content_type = PROBLEM),
        (status = 428, description = "`precondition_required`: no `If-Match`", body = Problem, content_type = PROBLEM),
    ))]
pub async fn put_template(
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
                "a drawing template takes at most {MAX_SETTINGS_BYTES} bytes"
            ))
        })?;
    let mut input: DrawingTemplateInput =
        serde_json::from_slice(&bytes).map_err(|_| ApiError::BadRequest)?;
    input.name = valid_name("name", &input.name)?;
    if let Some(kind) = &input.kind {
        valid_kind(kind)?;
    }
    if let Some(settings) = &input.settings {
        validate_settings(settings)?;
    }
    let written = if expected == 0 {
        let kind = input
            .kind
            .ok_or_else(|| invalid("kind", "a new template needs a kind"))?;
        let settings = input
            .settings
            .ok_or_else(|| invalid("settings", "a new template needs settings"))?;
        create(&state, user.user_id, &id, &kind, &input.name, &settings).await?
    } else {
        update(&state, user.user_id, &id, expected, input).await?
    };
    let Some(template) = written else {
        return Err(conflict(&state, user.user_id, &id).await);
    };
    let tag = HeaderValue::from_str(&etag(template.version)).map_err(ApiError::internal)?;
    Ok(([(header::ETAG, tag)], Json(template)).into_response())
}

/// Delete a drawing template.
#[utoipa::path(delete, path = "/api/v1/drawing-templates/{id}", tag = "templates", operation_id = "delete_drawing_template",
    security(("bearer" = [])),
    params(
        ("id" = String, Path, description = "Template id"),
        ("If-Match" = String, Header, description = "The version this delete is based on, as sent in `ETag`"),
    ),
    responses(
        (status = 204, description = "Deleted"),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = PROBLEM),
        (status = 404, description = "`not_found`", body = Problem, content_type = PROBLEM),
        (status = 412, description = "`version_conflict`: changed since that version; `ETag` = the current version", body = Problem, content_type = PROBLEM,
            headers(("ETag" = String, description = "The current quoted version"))),
        (status = 422, description = "`validation_failed`: bad id or `If-Match`", body = Problem, content_type = PROBLEM),
        (status = 428, description = "`precondition_required`: no `If-Match`", body = Problem, content_type = PROBLEM),
    ))]
pub async fn delete_template(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> ApiResult<StatusCode> {
    let id = parse_id(&id)?;
    let expected = if_match(&headers)?;
    let deleted = sqlx::query!(
        "DELETE FROM drawing_templates WHERE user_id = $1 AND id = $2 AND version = $3",
        user.user_id,
        id,
        expected
    )
    .execute(&state.db)
    .await?
    .rows_affected();
    if deleted == 0 {
        return Err(conflict(&state, user.user_id, &id).await);
    }
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn settings_need_a_style_and_keep_unknown_fields() {
        for good in [
            json!({ "style": {} }),
            json!({ "style": { "color": null, "glow": 3 }, "newer": [1] }),
            json!({ "style": {}, "position": { "risk": 2 } }),
        ] {
            assert!(validate_settings(&good).is_ok(), "{good}");
        }
        for bad in [
            json!(null),
            json!([]),
            json!({}),
            json!({ "style": [] }),
            json!({ "style": {}, "position": 1 }),
            json!({ "style": { "color": "a\0b" } }),
        ] {
            assert!(
                matches!(validate_settings(&bad), Err(ApiError::Validation(_))),
                "{bad}"
            );
        }
        let big = json!({ "style": { "x": "x".repeat(MAX_SETTINGS_BYTES) } });
        assert!(matches!(
            validate_settings(&big),
            Err(ApiError::TooLarge(_))
        ));
    }

    #[test]
    fn kinds_are_names() {
        assert!(valid_kind("fib_retracement").is_ok());
        assert!(valid_kind("newer_kind_2").is_ok());
        for bad in ["", "Trend", "a b", "ą", &"x".repeat(65)] {
            assert!(valid_kind(bad).is_err(), "{bad}");
        }
    }
}
