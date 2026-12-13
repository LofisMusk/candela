//! REST API under `/api/v1/notifications`: channel settings, push
//! subscriptions, the VAPID public key and a test notification.

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64URL};
use serde::{Deserialize, Serialize};
use std::time::Duration;
use utoipa::ToSchema;
use uuid::Uuid;

use super::{
    Channel, Notification, Report, SubscriptionKind,
    ece::{AUTH_SECRET_LEN, ReceiverKeys},
    net, vapid,
};
use crate::{
    AppState,
    auth::AuthUser,
    error::{ApiError, ApiResult, FieldError, Problem},
    extract::ApiJson,
    paper::handlers::ms,
    rate_limit::Quota,
};

const PROBLEM: &str = "application/problem+json";
/// Most push subscriptions (devices) per user.
pub const MAX_SUBSCRIPTIONS: i64 = 50;
/// Test notifications per user.
const TEST_QUOTA: Quota = Quota::new(5, Duration::from_secs(12));
/// Random bytes in an ntfy topic (32 base64url characters).
const TOPIC_BYTES: usize = 24;

/// ntfy channel settings.
#[derive(Debug, Serialize, ToSchema)]
pub struct NtfySettings {
    pub enabled: bool,
    /// Whether this server has an ntfy server configured.
    pub available: bool,
    /// The ntfy server to add in the ntfy app (`null` when not available).
    pub server_url: Option<String>,
    /// The user's secret topic. Anyone who knows it can read the user's
    /// notifications: show it only to the user, offer to rotate it.
    pub topic: String,
    /// `server_url` + `/` + `topic`: subscribe link (also opens the ntfy web app).
    pub subscribe_url: Option<String>,
}

/// Web Push or UnifiedPush channel settings.
#[derive(Debug, Serialize, ToSchema)]
pub struct PushChannelSettings {
    pub enabled: bool,
    /// Whether the server can send (its VAPID keys are usable).
    pub available: bool,
    /// Registered devices of this kind.
    pub subscriptions: i64,
}

/// Email channel settings.
#[derive(Debug, Serialize, ToSchema)]
pub struct EmailSettings {
    /// Opt-in; off by default. Email is never used as a fallback.
    pub enabled: bool,
    /// Whether the account has a verified email address.
    pub available: bool,
    pub address: Option<String>,
}

/// The user's notification channels.
#[derive(Debug, Serialize, ToSchema)]
pub struct NotificationSettings {
    pub ntfy: NtfySettings,
    pub web_push: PushChannelSettings,
    pub unified_push: PushChannelSettings,
    pub email: EmailSettings,
}

/// Turn channels on or off; absent fields stay as they are.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SettingsUpdate {
    pub ntfy: Option<bool>,
    pub web_push: Option<bool>,
    pub unified_push: Option<bool>,
    /// Needs a verified email address.
    pub email: Option<bool>,
}

/// The server's VAPID public key.
#[derive(Debug, Serialize, ToSchema)]
pub struct VapidPublicKey {
    /// Unpadded base64url of the uncompressed P-256 point: pass it (decoded)
    /// as `applicationServerKey` to `PushManager.subscribe`.
    #[schema(
        example = "BP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A8"
    )]
    pub public_key: String,
}

/// A subscription's keys, as in `PushSubscription.toJSON()`.
#[derive(Debug, Deserialize, ToSchema)]
pub struct SubscriptionKeys {
    /// base64url P-256 public key (65 bytes uncompressed).
    pub p256dh: String,
    /// base64url authentication secret (16 bytes).
    pub auth: String,
}

/// A push subscription to register. Extra fields of `PushSubscription.toJSON()`
/// (`expirationTime`) are ignored.
#[derive(Debug, Deserialize, ToSchema)]
pub struct SubscriptionInput {
    pub kind: SubscriptionKind,
    /// The push endpoint (https).
    pub endpoint: String,
    pub keys: SubscriptionKeys,
    /// Device name shown in settings, at most 100 characters.
    pub label: Option<String>,
}

/// A registered push subscription.
#[derive(Debug, Serialize, ToSchema)]
pub struct SubscriptionView {
    pub id: Uuid,
    pub kind: SubscriptionKind,
    /// Origin of the push service (the endpoint's path is never returned).
    #[schema(example = "https://fcm.googleapis.com")]
    pub push_service: String,
    pub label: Option<String>,
    /// Unix ms.
    pub created_at: i64,
    /// Unix ms of the last accepted message.
    pub last_success_at: Option<i64>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SubscriptionList {
    pub subscriptions: Vec<SubscriptionView>,
}

/// Which channels to test.
#[derive(Debug, Default, Deserialize, ToSchema)]
pub struct TestInput {
    /// Default: every channel.
    pub channels: Option<Vec<Channel>>,
}

fn new_topic() -> ApiResult<String> {
    let mut bytes = [0u8; TOPIC_BYTES];
    getrandom::fill(&mut bytes).map_err(ApiError::internal)?;
    Ok(B64URL.encode(bytes))
}

/// Creates the user's settings row (with a fresh ntfy topic) if missing.
async fn ensure_settings(state: &AppState, user: Uuid) -> ApiResult<()> {
    sqlx::query!(
        "INSERT INTO notification_settings (user_id, ntfy_topic) VALUES ($1, $2)
         ON CONFLICT (user_id) DO NOTHING",
        user,
        new_topic()?
    )
    .execute(&state.db)
    .await?;
    Ok(())
}

async fn load_settings(state: &AppState, user: Uuid) -> ApiResult<NotificationSettings> {
    ensure_settings(state, user).await?;
    let row = sqlx::query!(
        r#"SELECT s.ntfy_topic, s.ntfy_enabled, s.web_push_enabled, s.unified_push_enabled,
                  s.email_enabled, u.email AS "email?",
                  u.email_verified_at IS NOT NULL AS "email_verified!",
                  (SELECT count(*) FROM push_subscriptions p
                    WHERE p.user_id = s.user_id AND p.kind = 'web_push') AS "web_push_count!",
                  (SELECT count(*) FROM push_subscriptions p
                    WHERE p.user_id = s.user_id AND p.kind = 'unified_push') AS "unified_push_count!"
           FROM notification_settings s JOIN users u ON u.id = s.user_id
           WHERE s.user_id = $1"#,
        user
    )
    .fetch_one(&state.db)
    .await?;
    let ntfy = state.push.ntfy();
    let server_url = ntfy.map(|n| n.public_url.as_str().trim_end_matches('/').to_owned());
    let push_available = state.push.vapid().await.is_ok();
    let email = row.email.filter(|_| row.email_verified);
    Ok(NotificationSettings {
        ntfy: NtfySettings {
            enabled: row.ntfy_enabled,
            available: ntfy.is_some(),
            subscribe_url: server_url
                .as_ref()
                .map(|u| format!("{u}/{}", row.ntfy_topic)),
            server_url,
            topic: row.ntfy_topic,
        },
        web_push: PushChannelSettings {
            enabled: row.web_push_enabled,
            available: push_available,
            subscriptions: row.web_push_count,
        },
        unified_push: PushChannelSettings {
            enabled: row.unified_push_enabled,
            available: push_available,
            subscriptions: row.unified_push_count,
        },
        email: EmailSettings {
            enabled: row.email_enabled,
            available: email.is_some(),
            address: email,
        },
    })
}

/// The caller's notification channels.
#[utoipa::path(get, path = "/api/v1/notifications/settings", tag = "notifications",
    operation_id = "get_notification_settings",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "Channel settings; creates the user's ntfy topic on first call", body = NotificationSettings),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = PROBLEM),
    ))]
pub async fn get_settings(
    State(state): State<AppState>,
    user: AuthUser,
) -> ApiResult<Json<NotificationSettings>> {
    Ok(Json(load_settings(&state, user.user_id).await?))
}

/// Turn notification channels on or off.
#[utoipa::path(patch, path = "/api/v1/notifications/settings", tag = "notifications",
    operation_id = "update_notification_settings",
    security(("bearer" = [])),
    request_body = SettingsUpdate,
    responses(
        (status = 200, description = "The updated settings", body = NotificationSettings),
        (status = 400, description = "`bad_request`: malformed JSON or an unknown field", body = Problem, content_type = PROBLEM),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = PROBLEM),
        (status = 422, description = "`validation_failed`: email turned on without a verified email address", body = Problem, content_type = PROBLEM),
    ))]
pub async fn update_settings(
    State(state): State<AppState>,
    user: AuthUser,
    ApiJson(input): ApiJson<SettingsUpdate>,
) -> ApiResult<Json<NotificationSettings>> {
    if input.email == Some(true) {
        let verified = sqlx::query_scalar!(
            r#"SELECT email_verified_at IS NOT NULL AS "verified!" FROM users WHERE id = $1"#,
            user.user_id
        )
        .fetch_one(&state.db)
        .await?;
        if !verified {
            return Err(ApiError::Validation(vec![FieldError {
                field: "email",
                message: "email notifications need a verified email address".into(),
            }]));
        }
    }
    ensure_settings(&state, user.user_id).await?;
    sqlx::query!(
        "UPDATE notification_settings SET
             ntfy_enabled = COALESCE($2, ntfy_enabled),
             web_push_enabled = COALESCE($3, web_push_enabled),
             unified_push_enabled = COALESCE($4, unified_push_enabled),
             email_enabled = COALESCE($5, email_enabled),
             updated_at = now()
         WHERE user_id = $1",
        user.user_id,
        input.ntfy,
        input.web_push,
        input.unified_push,
        input.email,
    )
    .execute(&state.db)
    .await?;
    Ok(Json(load_settings(&state, user.user_id).await?))
}

/// Replace the ntfy topic with a new random one.
#[utoipa::path(post, path = "/api/v1/notifications/ntfy/topic", tag = "notifications",
    operation_id = "rotate_ntfy_topic",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "The settings with the new topic; the old topic gets no more notifications", body = NotificationSettings),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = PROBLEM),
    ))]
pub async fn rotate_ntfy_topic(
    State(state): State<AppState>,
    user: AuthUser,
) -> ApiResult<Json<NotificationSettings>> {
    ensure_settings(&state, user.user_id).await?;
    sqlx::query!(
        "UPDATE notification_settings SET ntfy_topic = $2, updated_at = now() WHERE user_id = $1",
        user.user_id,
        new_topic()?
    )
    .execute(&state.db)
    .await?;
    Ok(Json(load_settings(&state, user.user_id).await?))
}

/// The server's VAPID public key (no authentication needed).
#[utoipa::path(get, path = "/api/v1/notifications/vapid-public-key", tag = "notifications",
    operation_id = "get_vapid_public_key",
    responses(
        (status = 200, description = "The `applicationServerKey` for Web Push subscriptions", body = VapidPublicKey),
        (status = 500, description = "`internal`: the stored key cannot be used (see the server log)", body = Problem, content_type = PROBLEM),
    ))]
pub async fn vapid_public_key(State(state): State<AppState>) -> ApiResult<Json<VapidPublicKey>> {
    let keys = state.push.vapid().await.map_err(ApiError::internal)?;
    Ok(Json(VapidPublicKey {
        public_key: keys.public_key(),
    }))
}

struct SubscriptionRow {
    id: Uuid,
    kind: String,
    endpoint: String,
    label: Option<String>,
    created_at: time::OffsetDateTime,
    last_success_at: Option<time::OffsetDateTime>,
}

impl SubscriptionRow {
    fn view(self) -> ApiResult<SubscriptionView> {
        Ok(SubscriptionView {
            id: self.id,
            kind: SubscriptionKind::parse(&self.kind)
                .ok_or_else(|| ApiError::internal(anyhow::anyhow!("unknown subscription kind")))?,
            push_service: url::Url::parse(&self.endpoint)
                .map(|u| net::redact(&u))
                .unwrap_or_default(),
            label: self.label,
            created_at: ms(self.created_at),
            last_success_at: self.last_success_at.map(ms),
        })
    }
}

/// The caller's push subscriptions (devices).
#[utoipa::path(get, path = "/api/v1/notifications/subscriptions", tag = "notifications",
    operation_id = "list_push_subscriptions",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "Web Push and UnifiedPush subscriptions, oldest first", body = SubscriptionList),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = PROBLEM),
    ))]
pub async fn list_subscriptions(
    State(state): State<AppState>,
    user: AuthUser,
) -> ApiResult<Json<SubscriptionList>> {
    let rows = sqlx::query_as!(
        SubscriptionRow,
        "SELECT id, kind, endpoint, label, created_at, last_success_at
         FROM push_subscriptions WHERE user_id = $1 ORDER BY created_at, id",
        user.user_id
    )
    .fetch_all(&state.db)
    .await?;
    Ok(Json(SubscriptionList {
        subscriptions: rows
            .into_iter()
            .map(SubscriptionRow::view)
            .collect::<ApiResult<_>>()?,
    }))
}

/// Register a Web Push or UnifiedPush subscription.
#[utoipa::path(post, path = "/api/v1/notifications/subscriptions", tag = "notifications",
    operation_id = "register_push_subscription",
    security(("bearer" = [])),
    request_body = SubscriptionInput,
    responses(
        (status = 201, description = "Registered", body = SubscriptionView),
        (status = 200, description = "The endpoint was already registered: keys and label updated (it now belongs to the caller)", body = SubscriptionView),
        (status = 400, description = "`bad_request`", body = Problem, content_type = PROBLEM),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = PROBLEM),
        (status = 422, description = "`validation_failed` (endpoint not a public https URL, bad keys, label too long) or `limit_reached` (50 subscriptions)", body = Problem, content_type = PROBLEM),
    ))]
pub async fn register_subscription(
    State(state): State<AppState>,
    user: AuthUser,
    ApiJson(input): ApiJson<SubscriptionInput>,
) -> ApiResult<(StatusCode, Json<SubscriptionView>)> {
    let mut errors = Vec::new();
    if let Err(message) = state.push.policy().check(&input.endpoint) {
        errors.push(FieldError {
            field: "endpoint",
            message: message.into(),
        });
    }
    let p256dh = vapid::decode_key(&input.keys.p256dh).unwrap_or_default();
    let auth = vapid::decode_key(&input.keys.auth).unwrap_or_default();
    if let Err(err) = ReceiverKeys::new(&p256dh, &[0; AUTH_SECRET_LEN]) {
        errors.push(FieldError {
            field: "keys.p256dh",
            message: err.to_string(),
        });
    }
    if auth.len() != AUTH_SECRET_LEN {
        errors.push(FieldError {
            field: "keys.auth",
            message: format!("must be {AUTH_SECRET_LEN} bytes as base64url"),
        });
    }
    let label = input
        .label
        .map(|l| l.trim().to_owned())
        .filter(|l| !l.is_empty());
    if label.as_ref().is_some_and(|l| l.chars().count() > 100) {
        errors.push(FieldError {
            field: "label",
            message: "at most 100 characters".into(),
        });
    }
    if !errors.is_empty() {
        return Err(ApiError::Validation(errors));
    }

    let others = sqlx::query_scalar!(
        r#"SELECT count(*) AS "n!" FROM push_subscriptions WHERE user_id = $1 AND endpoint <> $2"#,
        user.user_id,
        input.endpoint
    )
    .fetch_one(&state.db)
    .await?;
    if others >= MAX_SUBSCRIPTIONS {
        return Err(ApiError::LimitReached(format!(
            "at most {MAX_SUBSCRIPTIONS} push subscriptions per account; remove old devices first"
        )));
    }

    let row = sqlx::query!(
        r#"INSERT INTO push_subscriptions (user_id, kind, endpoint, p256dh, auth, label)
           VALUES ($1, $2, $3, $4, $5, $6)
           ON CONFLICT (endpoint) DO UPDATE SET
               user_id = EXCLUDED.user_id, kind = EXCLUDED.kind, p256dh = EXCLUDED.p256dh,
               auth = EXCLUDED.auth, label = EXCLUDED.label, updated_at = now(),
               last_success_at = CASE WHEN push_subscriptions.user_id = EXCLUDED.user_id
                                      THEN push_subscriptions.last_success_at END
           RETURNING id, kind, endpoint, label, created_at, last_success_at,
                     (xmax = 0) AS "inserted!""#,
        user.user_id,
        input.kind.as_str(),
        input.endpoint,
        p256dh,
        auth,
        label,
    )
    .fetch_one(&state.db)
    .await?;
    let status = if row.inserted {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    let view = SubscriptionRow {
        id: row.id,
        kind: row.kind,
        endpoint: row.endpoint,
        label: row.label,
        created_at: row.created_at,
        last_success_at: row.last_success_at,
    }
    .view()?;
    Ok((status, Json(view)))
}

/// Remove a push subscription.
#[utoipa::path(delete, path = "/api/v1/notifications/subscriptions/{id}", tag = "notifications",
    operation_id = "delete_push_subscription",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Subscription id")),
    responses(
        (status = 204, description = "Removed"),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = PROBLEM),
        (status = 404, description = "`not_found`", body = Problem, content_type = PROBLEM),
    ))]
pub async fn delete_subscription(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> ApiResult<StatusCode> {
    let deleted = sqlx::query!(
        "DELETE FROM push_subscriptions WHERE id = $1 AND user_id = $2",
        id,
        user.user_id
    )
    .execute(&state.db)
    .await?
    .rows_affected();
    if deleted == 0 {
        return Err(ApiError::NotFound);
    }
    Ok(StatusCode::NO_CONTENT)
}

/// Send a test notification.
#[utoipa::path(post, path = "/api/v1/notifications/test", tag = "notifications",
    operation_id = "send_test_notification",
    security(("bearer" = [])),
    request_body(content = TestInput, description = "Optional; an empty body tests every channel"),
    responses(
        (status = 200, description = "What happened on each channel", body = Report),
        (status = 400, description = "`bad_request`", body = Problem, content_type = PROBLEM),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = PROBLEM),
        (status = 429, description = "`rate_limited`: 5 tests, then one every 12 s", body = Problem, content_type = PROBLEM),
    ))]
pub async fn send_test(
    State(state): State<AppState>,
    user: AuthUser,
    body: axum::body::Bytes,
) -> ApiResult<Json<Report>> {
    let input: TestInput = if body.iter().all(u8::is_ascii_whitespace) {
        TestInput::default()
    } else {
        serde_json::from_slice(&body).map_err(|_| ApiError::BadRequest)?
    };
    state
        .limiter
        .check("push_test", &user.user_id.to_string(), TEST_QUOTA)?;
    ensure_settings(&state, user.user_id).await?;
    let host = state.config.public_url.host_str().unwrap_or("Candela");
    let notification = Notification {
        title: "Candela test notification".into(),
        body: format!("Notifications from {host} reach this device."),
        url: Some("/".into()),
        tag: Some("candela-test".into()),
    };
    let channels = input.channels.unwrap_or_else(|| Channel::ALL.to_vec());
    Ok(Json(
        state
            .push
            .send(user.user_id, &notification, &channels)
            .await?,
    ))
}
