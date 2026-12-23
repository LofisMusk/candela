//! Indicator templates: named sets of chart indicators, `/api/v1/indicator-templates`.
//!
//! A template is a name and the list of indicators as the client wrote it
//! (scripts with their source), kept as opaque JSON after a structural check
//! ([`validate_indicators`]). The server is the only copy: clients read the
//! list when they show it, so there are no change notifications. Writes use the
//! same optimistic concurrency as drawings (`If-Match`, `ETag`).
//! Client contract: `docs/api-templates.md`.

use axum::{
    Json, Router,
    body::Body,
    extract::{Path, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    AppState,
    auth::AuthUser,
    drawings::{etag, if_match},
    error::{ApiError, ApiResult, FieldError, Problem},
    paper::handlers::ms,
    scripts::{parse_id, valid_name},
};

/// Most templates per user.
pub const MAX_TEMPLATES: i64 = 100;
/// Most indicators in a template.
pub const MAX_INDICATORS: usize = 100;
/// Largest `indicators` array as compact JSON.
pub const MAX_DOCUMENT_BYTES: usize = 2 * 1024 * 1024;
/// Largest request body (the document plus whitespace and the wrapper).
pub const MAX_BODY_BYTES: usize = MAX_DOCUMENT_BYTES + 64 * 1024;
const PROBLEM: &str = "application/problem+json";

/// Template routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/indicator-templates", get(list_templates))
        .route(
            "/indicator-templates/{id}",
            get(get_template).put(put_template).delete(delete_template),
        )
}

// ---- Wire types ----

/// An indicator template.
#[derive(Debug, Serialize, ToSchema)]
pub struct IndicatorTemplate {
    /// Chosen by the client: 1–64 of `A-Z a-z 0-9 _ -`.
    #[schema(example = "6f1c2a7e-3b9d-4d55-9a49-0d1e6c1b2f10")]
    pub id: String,
    #[schema(example = "Trend")]
    pub name: String,
    /// Grows by one on every write. Also the `ETag`.
    pub version: i64,
    /// UTC ms.
    pub updated_at: i64,
    /// The indicators as the client wrote them (`docs/api-templates.md`).
    #[schema(value_type = Vec<Object>, example = json!([
        { "ref": { "kind": "volume" }, "visible": true },
        { "ref": { "kind": "builtin", "id": "ema" }, "inputs": { "0": 21 }, "visible": true }
    ]))]
    pub indicators: Value,
}

/// A template without its indicators.
#[derive(Debug, Serialize, ToSchema)]
pub struct IndicatorTemplateSummary {
    pub id: String,
    pub name: String,
    pub version: i64,
    /// Number of indicators.
    pub count: i64,
    /// UTC ms.
    pub updated_at: i64,
}

/// Every template of the user.
#[derive(Debug, Serialize, ToSchema)]
pub struct IndicatorTemplateList {
    /// Sorted by name (ignoring case), then id.
    pub templates: Vec<IndicatorTemplateSummary>,
}

/// The new content of a template (`PUT`).
#[derive(Debug, Deserialize, ToSchema)]
pub struct IndicatorTemplateInput {
    /// 1–100 characters.
    pub name: String,
    /// 1–100 indicators, at most 2 MiB as compact JSON. Absent keeps the stored
    /// ones (rename); a new template needs them.
    #[schema(value_type = Option<Vec<Object>>)]
    pub indicators: Option<Vec<Value>>,
}

// ---- Validation ----

pub(crate) fn invalid(field: &'static str, message: impl Into<String>) -> ApiError {
    ApiError::Validation(vec![FieldError {
        field,
        message: message.into(),
    }])
}

/// PostgreSQL's `jsonb` cannot hold NUL characters.
pub(crate) fn has_nul(v: &Value) -> bool {
    match v {
        Value::String(s) => s.contains('\0'),
        Value::Array(a) => a.iter().any(has_nul),
        Value::Object(o) => o.iter().any(|(k, v)| k.contains('\0') || has_nul(v)),
        _ => false,
    }
}

/// Checks a template's indicators: objects with a `ref` object that has a `kind`.
/// Everything else is the client's, so an older server keeps what a newer app
/// wrote.
pub fn validate_indicators(indicators: Vec<Value>) -> ApiResult<Value> {
    if indicators.is_empty() || indicators.len() > MAX_INDICATORS {
        return Err(invalid(
            "indicators",
            format!("1–{MAX_INDICATORS} indicators"),
        ));
    }
    for (i, v) in indicators.iter().enumerate() {
        let kind = v.get("ref").and_then(|r| r.get("kind"));
        if kind.and_then(Value::as_str).is_none_or(str::is_empty) {
            return Err(invalid(
                "indicators",
                format!("indicator {i}: `ref.kind` must be a string"),
            ));
        }
        if has_nul(v) {
            return Err(invalid(
                "indicators",
                format!("indicator {i}: must not contain NUL characters"),
            ));
        }
    }
    let doc = Value::Array(indicators);
    let size = serde_json::to_vec(&doc).map_err(ApiError::internal)?.len();
    if size > MAX_DOCUMENT_BYTES {
        return Err(ApiError::TooLarge(format!(
            "the template takes {size} bytes; at most {MAX_DOCUMENT_BYTES}"
        )));
    }
    Ok(doc)
}

// ---- Storage ----

fn respond(t: IndicatorTemplate) -> ApiResult<Response> {
    let tag = HeaderValue::from_str(&etag(t.version)).map_err(ApiError::internal)?;
    Ok(([(header::ETAG, tag)], Json(t)).into_response())
}

/// Why a conditional write matched no row: gone, or changed meanwhile.
async fn conflict(state: &AppState, user: Uuid, id: &str) -> ApiError {
    let current = sqlx::query_scalar!(
        "SELECT version FROM indicator_templates WHERE user_id = $1 AND id = $2",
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
    name: &str,
    indicators: &Value,
) -> ApiResult<Option<IndicatorTemplate>> {
    let count = sqlx::query_scalar!(
        r#"SELECT count(*) AS "n!" FROM indicator_templates WHERE user_id = $1"#,
        user
    )
    .fetch_one(&state.db)
    .await?;
    if count >= MAX_TEMPLATES {
        return Err(ApiError::LimitReached(format!(
            "at most {MAX_TEMPLATES} indicator templates"
        )));
    }
    let row = sqlx::query!(
        r#"INSERT INTO indicator_templates (user_id, id, name, version, indicators)
           VALUES ($1, $2, $3, 1, $4)
           ON CONFLICT (user_id, id) DO NOTHING
           RETURNING id, name, version, indicators, updated_at"#,
        user,
        id,
        name,
        indicators
    )
    .fetch_optional(&state.db)
    .await?;
    Ok(row.map(|r| IndicatorTemplate {
        id: r.id,
        name: r.name,
        version: r.version,
        updated_at: ms(r.updated_at),
        indicators: r.indicators,
    }))
}

async fn update(
    state: &AppState,
    user: Uuid,
    id: &str,
    expected: i64,
    name: &str,
    indicators: Option<Value>,
) -> ApiResult<Option<IndicatorTemplate>> {
    let row = sqlx::query!(
        r#"UPDATE indicator_templates
           SET name = $3, indicators = COALESCE($4, indicators),
               version = version + 1, updated_at = now()
           WHERE user_id = $1 AND id = $2 AND version = $5
           RETURNING id, name, version, indicators, updated_at"#,
        user,
        id,
        name,
        indicators,
        expected
    )
    .fetch_optional(&state.db)
    .await?;
    Ok(row.map(|r| IndicatorTemplate {
        id: r.id,
        name: r.name,
        version: r.version,
        updated_at: ms(r.updated_at),
        indicators: r.indicators,
    }))
}

// ---- Handlers ----

/// List the user's indicator templates.
#[utoipa::path(get, path = "/api/v1/indicator-templates", tag = "templates", operation_id = "list_indicator_templates",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "Every template, without its indicators", body = IndicatorTemplateList),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = PROBLEM),
    ))]
pub async fn list_templates(
    State(state): State<AppState>,
    user: AuthUser,
) -> ApiResult<Json<IndicatorTemplateList>> {
    let rows = sqlx::query!(
        r#"SELECT id, name, version, jsonb_array_length(indicators) AS "count!", updated_at
           FROM indicator_templates WHERE user_id = $1 ORDER BY lower(name), id"#,
        user.user_id
    )
    .fetch_all(&state.db)
    .await?;
    Ok(Json(IndicatorTemplateList {
        templates: rows
            .into_iter()
            .map(|r| IndicatorTemplateSummary {
                id: r.id,
                name: r.name,
                version: r.version,
                count: i64::from(r.count),
                updated_at: ms(r.updated_at),
            })
            .collect(),
    }))
}

/// Get a template with its indicators.
#[utoipa::path(get, path = "/api/v1/indicator-templates/{id}", tag = "templates", operation_id = "get_indicator_template",
    security(("bearer" = [])),
    params(("id" = String, Path, description = "Template id")),
    responses(
        (status = 200, description = "The template; `ETag` = its version", body = IndicatorTemplate,
            headers(("ETag" = String, description = "The quoted version, e.g. `\"3\"`"))),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = PROBLEM),
        (status = 404, description = "`not_found`", body = Problem, content_type = PROBLEM),
        (status = 422, description = "`validation_failed`: bad id", body = Problem, content_type = PROBLEM),
    ))]
pub async fn get_template(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    let id = parse_id(&id)?;
    let row = sqlx::query!(
        r#"SELECT id, name, version, indicators, updated_at
           FROM indicator_templates WHERE user_id = $1 AND id = $2"#,
        user.user_id,
        id
    )
    .fetch_optional(&state.db)
    .await?
    .ok_or(ApiError::NotFound)?;
    respond(IndicatorTemplate {
        id: row.id,
        name: row.name,
        version: row.version,
        updated_at: ms(row.updated_at),
        indicators: row.indicators,
    })
}

/// Create, overwrite or rename a template.
#[utoipa::path(put, path = "/api/v1/indicator-templates/{id}", tag = "templates", operation_id = "put_indicator_template",
    security(("bearer" = [])),
    params(
        ("id" = String, Path, description = "Template id, chosen by the client"),
        ("If-Match" = String, Header, description = "The version this write is based on, as sent in `ETag` (`\"0\"` creates the template)"),
    ),
    request_body = IndicatorTemplateInput,
    responses(
        (status = 200, description = "Stored; `version` (and `ETag`) is the new version", body = IndicatorTemplate,
            headers(("ETag" = String, description = "The new quoted version"))),
        (status = 400, description = "`bad_request`: malformed JSON", body = Problem, content_type = PROBLEM),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = PROBLEM),
        (status = 404, description = "`not_found`: deleted since that version", body = Problem, content_type = PROBLEM),
        (status = 412, description = "`version_conflict`: changed since that version; `ETag` = the current version", body = Problem, content_type = PROBLEM,
            headers(("ETag" = String, description = "The current quoted version"))),
        (status = 413, description = "`too_large`: over 2 MiB", body = Problem, content_type = PROBLEM),
        (status = 422, description = "`validation_failed` (bad id, name, `If-Match` or indicator) or `limit_reached` (100 templates)", body = Problem, content_type = PROBLEM),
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
                "a template takes at most {MAX_DOCUMENT_BYTES} bytes"
            ))
        })?;
    let input: IndicatorTemplateInput =
        serde_json::from_slice(&bytes).map_err(|_| ApiError::BadRequest)?;
    let name = valid_name("name", &input.name)?;
    let indicators = input.indicators.map(validate_indicators).transpose()?;
    let written = if expected == 0 {
        let indicators =
            indicators.ok_or_else(|| invalid("indicators", "a new template needs indicators"))?;
        create(&state, user.user_id, &id, &name, &indicators).await?
    } else {
        update(&state, user.user_id, &id, expected, &name, indicators).await?
    };
    match written {
        Some(t) => respond(t),
        None => Err(conflict(&state, user.user_id, &id).await),
    }
}

/// Delete a template.
#[utoipa::path(delete, path = "/api/v1/indicator-templates/{id}", tag = "templates", operation_id = "delete_indicator_template",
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
        "DELETE FROM indicator_templates WHERE user_id = $1 AND id = $2 AND version = $3",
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
    fn indicators_need_a_kind_and_keep_unknown_fields() {
        let list = vec![
            json!({ "ref": { "kind": "volume" }, "visible": false }),
            json!({ "ref": { "kind": "newer" }, "height": 0.4 }),
        ];
        assert_eq!(validate_indicators(list.clone()).unwrap(), json!(list));
        for bad in [
            json!(1),
            json!({}),
            json!({ "ref": {} }),
            json!({ "ref": { "kind": "" } }),
            json!({ "ref": { "kind": "script", "source": "a\0b" } }),
        ] {
            assert!(
                matches!(
                    validate_indicators(vec![bad.clone()]),
                    Err(ApiError::Validation(_))
                ),
                "{bad}"
            );
        }
    }

    #[test]
    fn templates_are_limited() {
        let one = json!({ "ref": { "kind": "volume" } });
        assert!(validate_indicators(Vec::new()).is_err());
        assert!(validate_indicators(vec![one.clone(); MAX_INDICATORS]).is_ok());
        assert!(validate_indicators(vec![one; MAX_INDICATORS + 1]).is_err());
        let big = json!({ "ref": { "kind": "script", "source": "x".repeat(MAX_DOCUMENT_BYTES) } });
        assert!(matches!(
            validate_indicators(vec![big]),
            Err(ApiError::TooLarge(_))
        ));
    }
}
