//! REST handlers under `/api/v1/alerts`.

use std::collections::BTreeMap;

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use candela_model::Symbol;
use serde::{Deserialize, Deserializer, Serialize};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use super::{
    AlertRow, Notice,
    model::{
        self, AlertCondition, AlertView, DEFAULT_CHANNELS, Frequency, TriggerView, channel_str,
    },
};
use crate::{
    AppState,
    auth::AuthUser,
    error::{ApiError, ApiResult, FieldError, Problem},
    extract::{ApiJson, ApiQuery},
    market::now_ms,
    paper::handlers::ms,
    push::Channel,
    scripts::libraries,
};

const PROBLEM: &str = "application/problem+json";
/// Default and largest page of the trigger log.
pub const DEFAULT_PAGE: i64 = 50;
pub const MAX_PAGE: i64 = 500;
/// Attempts of an update that races with the engine or another update.
const UPDATE_ATTEMPTS: usize = 3;

fn invalid(field: &'static str, message: impl Into<String>) -> ApiError {
    ApiError::Validation(vec![FieldError {
        field,
        message: message.into(),
    }])
}

fn timestamp(ms: i64) -> ApiResult<time::OffsetDateTime> {
    time::OffsetDateTime::from_unix_timestamp_nanos(i128::from(ms) * 1_000_000)
        .map_err(|_| invalid("expires_at", "out of range"))
}

/// `Some(None)` for an explicit `null`, `None` when the field is missing.
fn double_option<'de, D, T>(d: D) -> Result<Option<Option<T>>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(d).map(Some)
}

/// A new alert.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateAlert {
    /// Shown as the notification title; empty = generated. At most 100 characters.
    #[serde(default)]
    pub name: String,
    #[schema(example = "BINANCE:BTCUSDT")]
    pub symbol: String,
    /// Pine notation (`1`, `60`, `1D`, …): the bars the condition sees.
    #[schema(example = "60")]
    pub timeframe: String,
    pub condition: AlertCondition,
    /// Default `once`.
    #[serde(default = "default_frequency")]
    pub frequency: Frequency,
    /// Notification body template with `{{close}}`, `{{ticker}}`, … (and
    /// `{{plot_N}}` for Pine); empty = generated. At most 2000 characters.
    #[serde(default)]
    pub message: String,
    /// Default: `ntfy`, `web_push`, `unified_push`, `email` (push and email).
    /// `[]` = no notification, only the trigger log and the WebSocket.
    pub channels: Option<Vec<Channel>>,
    /// UTC ms; the alert expires then. Must be in the future.
    pub expires_at: Option<i64>,
}

fn default_frequency() -> Frequency {
    Frequency::Once
}

/// Changes to an alert; missing fields keep their value.
#[derive(Debug, Default, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateAlert {
    pub name: Option<String>,
    pub symbol: Option<String>,
    pub timeframe: Option<String>,
    pub condition: Option<AlertCondition>,
    pub frequency: Option<Frequency>,
    pub message: Option<String>,
    pub channels: Option<Vec<Channel>>,
    /// `null` removes the expiry.
    #[serde(default, deserialize_with = "double_option")]
    #[schema(value_type = Option<i64>)]
    pub expires_at: Option<Option<i64>>,
}

/// The user's alerts.
#[derive(Debug, Serialize, ToSchema)]
pub struct AlertList {
    pub alerts: Vec<AlertView>,
}

/// A page of the trigger log, newest first.
#[derive(Debug, Serialize, ToSchema)]
pub struct TriggerPage {
    pub triggers: Vec<TriggerView>,
    /// Pass as `before` for the next (older) page; absent on the last page.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_before: Option<i64>,
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct TriggerQuery {
    /// Only triggers with `id` below this (the previous page's `next_before`).
    pub before: Option<i64>,
    /// Page size, default 50, max 500.
    pub limit: Option<i64>,
}

impl TriggerQuery {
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

/// A checked alert, ready to store.
struct Checked {
    name: String,
    symbol: String,
    timeframe: String,
    condition: serde_json::Value,
    frequency: Frequency,
    message: String,
    channels: Vec<String>,
    expires_at: Option<time::OffsetDateTime>,
    libraries: serde_json::Value,
}

#[allow(clippy::too_many_arguments)]
async fn check(
    state: &AppState,
    user: Uuid,
    name: String,
    symbol: &str,
    timeframe: &str,
    condition: &AlertCondition,
    frequency: Frequency,
    message: String,
    channels: &[Channel],
    expires_at: Option<i64>,
    check_symbol: bool,
    known: &BTreeMap<String, String>,
) -> ApiResult<Checked> {
    let name = name.trim().to_owned();
    model::validate_texts(&name, &message).map_err(ApiError::Validation)?;
    let parsed: Symbol = model::parse_symbol(symbol).map_err(ApiError::Validation)?;
    let tf = model::parse_timeframe(timeframe).map_err(ApiError::Validation)?;
    let libraries = pine_libraries(state, user, condition, known).await?;
    model::validate_condition(condition, &libraries).map_err(ApiError::Validation)?;
    if expires_at.is_some_and(|t| t <= now_ms()) {
        return Err(invalid("expires_at", "must be in the future"));
    }
    if check_symbol {
        state.check_alert_symbol(user, &parsed).await?;
    }
    Ok(Checked {
        name,
        symbol: parsed.to_string(),
        timeframe: tf.to_string(),
        condition: serde_json::to_value(condition).map_err(ApiError::internal)?,
        frequency,
        message,
        channels: model::normalize_channels(channels)
            .into_iter()
            .map(|c| channel_str(c).to_owned())
            .collect(),
        expires_at: expires_at.map(timestamp).transpose()?,
        libraries: serde_json::to_value(&libraries).map_err(ApiError::internal)?,
    })
}

/// The sources of the libraries a Pine condition imports, transitively.
/// Versions in `known` (what the alert was saved with) are kept even if their
/// owner unpublished them since; new ones must be importable now.
async fn pine_libraries(
    state: &AppState,
    user: Uuid,
    condition: &AlertCondition,
    known: &BTreeMap<String, String>,
) -> ApiResult<BTreeMap<String, String>> {
    let AlertCondition::Pine { source, .. } = condition else {
        return Ok(BTreeMap::new());
    };
    let roots = libraries::source_imports(source);
    if roots.is_empty() {
        return Ok(BTreeMap::new());
    }
    let resolved = libraries::resolve_closure_with(&state.db, user, roots, known).await?;
    if !resolved.errors.is_empty() {
        return Err(ApiError::Validation(
            resolved
                .errors
                .iter()
                .map(|(path, why)| FieldError {
                    field: "condition.source",
                    message: format!("cannot import '{path}': {why}"),
                })
                .collect(),
        ));
    }
    Ok(resolved.to_map())
}

async fn load(state: &AppState, user: Uuid, id: Uuid) -> ApiResult<AlertRow> {
    sqlx::query_as!(
        AlertRow,
        "SELECT * FROM alerts WHERE id = $1 AND user_id = $2",
        id,
        user
    )
    .fetch_optional(&state.db)
    .await?
    .ok_or(ApiError::NotFound)
}

/// Restarts the alert's task and tells the user's other devices.
fn changed(state: &AppState, row: &AlertRow) -> ApiResult<AlertView> {
    state.alerts.sync(row);
    let view = row.view()?;
    state
        .alerts
        .notify(row.user_id, Notice::State(Box::new(view.clone())));
    Ok(view)
}

/// Creates an alert; it starts at once (`active`).
#[utoipa::path(post, path = "/api/v1/alerts", tag = "alerts", operation_id = "create_alert",
    security(("bearer" = [])),
    request_body = CreateAlert,
    responses(
        (status = 201, description = "Created", body = AlertView),
        (status = 400, description = "`bad_request`: malformed JSON or unknown fields", body = Problem, content_type = PROBLEM),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = PROBLEM),
        (status = 404, description = "`unknown_symbol`", body = Problem, content_type = PROBLEM),
        (status = 422, description = "`validation_failed`: e.g. a Pine script that does not compile (`field` `condition.source`, one error per diagnostic with `line:column`)", body = Problem, content_type = PROBLEM),
        (status = 502, description = "`provider_error`: the symbol could not be checked", body = Problem, content_type = PROBLEM),
    ))]
pub async fn create_alert(
    State(state): State<AppState>,
    user: AuthUser,
    ApiJson(input): ApiJson<CreateAlert>,
) -> ApiResult<(StatusCode, Json<AlertView>)> {
    let channels = input.channels.unwrap_or_else(|| DEFAULT_CHANNELS.to_vec());
    let c = check(
        &state,
        user.user_id,
        input.name,
        &input.symbol,
        &input.timeframe,
        &input.condition,
        input.frequency,
        input.message,
        &channels,
        input.expires_at,
        true,
        &BTreeMap::new(),
    )
    .await?;
    let row = sqlx::query_as!(
        AlertRow,
        "INSERT INTO alerts (user_id, name, symbol, timeframe, condition, frequency, message, channels, expires_at, libraries)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
         RETURNING *",
        user.user_id,
        c.name,
        c.symbol,
        c.timeframe,
        c.condition,
        c.frequency.as_str(),
        c.message,
        &c.channels,
        c.expires_at,
        c.libraries,
    )
    .fetch_one(&state.db)
    .await?;
    Ok((StatusCode::CREATED, Json(changed(&state, &row)?)))
}

/// The user's alerts, newest first.
#[utoipa::path(get, path = "/api/v1/alerts", tag = "alerts", operation_id = "list_alerts",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "Every alert of the user", body = AlertList),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = PROBLEM),
    ))]
pub async fn list_alerts(
    State(state): State<AppState>,
    user: AuthUser,
) -> ApiResult<Json<AlertList>> {
    let rows = sqlx::query_as!(
        AlertRow,
        "SELECT * FROM alerts WHERE user_id = $1 ORDER BY created_at DESC, id",
        user.user_id
    )
    .fetch_all(&state.db)
    .await?;
    let alerts = rows.iter().map(AlertRow::view).collect::<ApiResult<_>>()?;
    Ok(Json(AlertList { alerts }))
}

#[utoipa::path(get, path = "/api/v1/alerts/{id}", tag = "alerts", operation_id = "get_alert",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Alert id")),
    responses(
        (status = 200, description = "The alert", body = AlertView),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = PROBLEM),
        (status = 404, description = "`not_found`", body = Problem, content_type = PROBLEM),
    ))]
pub async fn get_alert(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<AlertView>> {
    Ok(Json(load(&state, user.user_id, id).await?.view()?))
}

/// Changes an alert. Its state stays the same; an active alert restarts
/// with the new settings (warming up again).
#[utoipa::path(patch, path = "/api/v1/alerts/{id}", tag = "alerts", operation_id = "update_alert",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Alert id")),
    request_body = UpdateAlert,
    responses(
        (status = 200, description = "Updated", body = AlertView),
        (status = 400, description = "`bad_request`", body = Problem, content_type = PROBLEM),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = PROBLEM),
        (status = 404, description = "`not_found` or `unknown_symbol`", body = Problem, content_type = PROBLEM),
        (status = 422, description = "`validation_failed`", body = Problem, content_type = PROBLEM),
    ))]
pub async fn update_alert(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    ApiJson(input): ApiJson<UpdateAlert>,
) -> ApiResult<Json<AlertView>> {
    for _ in 0..UPDATE_ATTEMPTS {
        let row = load(&state, user.user_id, id).await?;
        let current = row.view()?;
        let symbol = input.symbol.clone().unwrap_or(current.symbol.clone());
        let c = check(
            &state,
            user.user_id,
            input.name.clone().unwrap_or(current.name),
            &symbol,
            input.timeframe.as_deref().unwrap_or(&current.timeframe),
            input.condition.as_ref().unwrap_or(&current.condition),
            input.frequency.unwrap_or(current.frequency),
            input.message.clone().unwrap_or(current.message),
            input.channels.as_deref().unwrap_or(&current.channels),
            match input.expires_at {
                Some(e) => e,
                // An unchanged past expiry does not block other changes.
                None => current.expires_at.filter(|t| *t > now_ms()),
            },
            input.symbol.is_some() && symbol != current.symbol,
            &row.libraries()?,
        )
        .await?;
        let expires_at = match input.expires_at {
            Some(_) => c.expires_at,
            None => row.expires_at,
        };
        let updated = sqlx::query_as!(
            AlertRow,
            "UPDATE alerts
             SET name = $4, symbol = $5, timeframe = $6, condition = $7, frequency = $8,
                 message = $9, channels = $10, expires_at = $11, libraries = $12,
                 revision = revision + 1, updated_at = now()
             WHERE id = $1 AND user_id = $2 AND revision = $3
             RETURNING *",
            id,
            user.user_id,
            row.revision,
            c.name,
            c.symbol,
            c.timeframe,
            c.condition,
            c.frequency.as_str(),
            c.message,
            &c.channels,
            expires_at,
            c.libraries,
        )
        .fetch_optional(&state.db)
        .await?;
        if let Some(updated) = updated {
            return Ok(Json(changed(&state, &updated)?));
        }
    }
    Err(ApiError::internal(anyhow::anyhow!(
        "alert {id} kept changing during the update"
    )))
}

/// Pauses an active alert (others are returned unchanged).
#[utoipa::path(post, path = "/api/v1/alerts/{id}/pause", tag = "alerts", operation_id = "pause_alert",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Alert id")),
    responses(
        (status = 200, description = "The alert, `paused` if it was active", body = AlertView),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = PROBLEM),
        (status = 404, description = "`not_found`", body = Problem, content_type = PROBLEM),
    ))]
pub async fn pause_alert(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<AlertView>> {
    let row = sqlx::query_as!(
        AlertRow,
        "UPDATE alerts SET state = 'paused', revision = revision + 1, updated_at = now()
         WHERE id = $1 AND user_id = $2 AND state = 'active'
         RETURNING *",
        id,
        user.user_id
    )
    .fetch_optional(&state.db)
    .await?;
    match row {
        Some(row) => Ok(Json(changed(&state, &row)?)),
        None => Ok(Json(load(&state, user.user_id, id).await?.view()?)),
    }
}

/// Starts a paused, triggered or expired alert again and clears its
/// `error`. An alert whose `expires_at` has passed needs a new expiry first.
#[utoipa::path(post, path = "/api/v1/alerts/{id}/resume", tag = "alerts", operation_id = "resume_alert",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Alert id")),
    responses(
        (status = 200, description = "The alert, `active`", body = AlertView),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = PROBLEM),
        (status = 404, description = "`not_found`", body = Problem, content_type = PROBLEM),
        (status = 422, description = "`validation_failed` (`field` `expires_at`): the expiry has passed; change or remove it first", body = Problem, content_type = PROBLEM),
    ))]
pub async fn resume_alert(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<AlertView>> {
    let row = sqlx::query_as!(
        AlertRow,
        "UPDATE alerts SET state = 'active', error = NULL, revision = revision + 1, updated_at = now()
         WHERE id = $1 AND user_id = $2 AND state <> 'active'
           AND (expires_at IS NULL OR expires_at > now())
         RETURNING *",
        id,
        user.user_id
    )
    .fetch_optional(&state.db)
    .await?;
    if let Some(row) = row {
        return Ok(Json(changed(&state, &row)?));
    }
    let row = load(&state, user.user_id, id).await?;
    if row.state != "active" {
        return Err(invalid(
            "expires_at",
            "the alert has expired: change or remove `expires_at` first",
        ));
    }
    Ok(Json(row.view()?))
}

/// Deletes an alert and its trigger log.
#[utoipa::path(delete, path = "/api/v1/alerts/{id}", tag = "alerts", operation_id = "delete_alert",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Alert id")),
    responses(
        (status = 204, description = "Deleted"),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = PROBLEM),
        (status = 404, description = "`not_found`", body = Problem, content_type = PROBLEM),
    ))]
pub async fn delete_alert(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> ApiResult<StatusCode> {
    let deleted = sqlx::query_scalar!(
        "DELETE FROM alerts WHERE id = $1 AND user_id = $2 RETURNING id",
        id,
        user.user_id
    )
    .fetch_optional(&state.db)
    .await?;
    if deleted.is_none() {
        return Err(ApiError::NotFound);
    }
    state.alerts.forget(id);
    state
        .alerts
        .notify(user.user_id, Notice::Deleted { alert_id: id });
    Ok(StatusCode::NO_CONTENT)
}

fn page(triggers: Vec<TriggerView>, limit: i64) -> TriggerPage {
    let next_before = (i64::try_from(triggers.len()).unwrap_or(i64::MAX) == limit)
        .then(|| triggers.last().map(|t| t.id))
        .flatten();
    TriggerPage {
        triggers,
        next_before,
    }
}

/// The trigger log of one alert, newest first.
#[utoipa::path(get, path = "/api/v1/alerts/{id}/triggers", tag = "alerts", operation_id = "list_alert_triggers",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Alert id"), TriggerQuery),
    responses(
        (status = 200, description = "Triggers", body = TriggerPage),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = PROBLEM),
        (status = 404, description = "`not_found`", body = Problem, content_type = PROBLEM),
        (status = 422, description = "`validation_failed`: bad `limit`", body = Problem, content_type = PROBLEM),
    ))]
pub async fn list_alert_triggers(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    ApiQuery(q): ApiQuery<TriggerQuery>,
) -> ApiResult<Json<TriggerPage>> {
    let (before, limit) = q.bounds()?;
    load(&state, user.user_id, id).await?;
    let rows = sqlx::query!(
        "SELECT id, alert_id, fired_at, bar_time, price, message, delivery FROM alert_triggers
         WHERE alert_id = $1 AND id < $2 ORDER BY id DESC LIMIT $3",
        id,
        before,
        limit
    )
    .fetch_all(&state.db)
    .await?;
    let triggers = rows
        .into_iter()
        .map(|r| TriggerView {
            id: r.id,
            alert_id: r.alert_id,
            fired_at: ms(r.fired_at),
            bar_time: r.bar_time,
            price: r.price,
            message: r.message,
            delivery: r.delivery,
        })
        .collect();
    Ok(Json(page(triggers, limit)))
}

/// The trigger log of all the user's alerts, newest first.
#[utoipa::path(get, path = "/api/v1/alerts/log", tag = "alerts", operation_id = "list_alert_log",
    security(("bearer" = [])),
    params(TriggerQuery),
    responses(
        (status = 200, description = "Triggers of every alert", body = TriggerPage),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = PROBLEM),
        (status = 422, description = "`validation_failed`: bad `limit`", body = Problem, content_type = PROBLEM),
    ))]
pub async fn list_alert_log(
    State(state): State<AppState>,
    user: AuthUser,
    ApiQuery(q): ApiQuery<TriggerQuery>,
) -> ApiResult<Json<TriggerPage>> {
    let (before, limit) = q.bounds()?;
    let rows = sqlx::query!(
        "SELECT id, alert_id, fired_at, bar_time, price, message, delivery FROM alert_triggers
         WHERE user_id = $1 AND id < $2 ORDER BY id DESC LIMIT $3",
        user.user_id,
        before,
        limit
    )
    .fetch_all(&state.db)
    .await?;
    let triggers = rows
        .into_iter()
        .map(|r| TriggerView {
            id: r.id,
            alert_id: r.alert_id,
            fired_at: ms(r.fired_at),
            bar_time: r.bar_time,
            price: r.price,
            message: r.message,
            delivery: r.delivery,
        })
        .collect();
    Ok(Json(page(triggers, limit)))
}
