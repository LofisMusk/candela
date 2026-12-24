//! OpenAPI document, served at `GET /api/v1/openapi.json`.

use axum::Json;
use utoipa::{
    Modify, OpenApi,
    openapi::{
        self,
        security::{HttpAuthScheme, HttpBuilder, SecurityScheme},
    },
};

use crate::{
    alerts, auth, calendar, drawing_templates, drawings, error, imports, journal, logos, market,
    paper, push, scripts, templates, workspace, ws,
};

#[derive(OpenApi)]
#[openapi(
    info(
        title = "Candela API",
        description = "REST API of a self-hosted Candela server. Errors are RFC 9457 problem documents with a stable `code`.",
    ),
    paths(
        crate::healthz,
        serve,
        auth::register,
        auth::verify_email,
        auth::resend_verification,
        auth::login,
        auth::refresh,
        auth::logout,
        auth::forgot_password,
        auth::reset_password,
        auth::me,
        auth::passkeys::start_registration,
        auth::passkeys::finish_registration,
        auth::passkeys::list,
        auth::passkeys::rename,
        auth::passkeys::delete,
        auth::passkeys::start_login,
        auth::passkeys::finish_login,
        auth::passkeys::start_signup,
        auth::passkeys::finish_signup,
        auth::native::page,
        auth::native::finish_login,
        auth::native::exchange_token,
        market::credentials::list_providers,
        market::credentials::get,
        market::credentials::save,
        market::credentials::delete,
        market::bars,
        market::search,
        market::popular,
        market::resolve,
        market::databento_usage,
        logos::get_logo,
        calendar::get_calendar,
        ws::handler,
        paper::handlers::list_accounts,
        paper::handlers::create_account,
        paper::handlers::get_account,
        paper::handlers::update_account,
        paper::handlers::delete_account,
        paper::handlers::reset_account,
        paper::handlers::deposit,
        paper::handlers::withdraw,
        paper::handlers::list_orders,
        paper::handlers::place_order,
        paper::handlers::place_oco,
        paper::handlers::modify_order,
        paper::handlers::cancel_order,
        paper::handlers::list_positions,
        paper::handlers::close_position,
        paper::handlers::list_fills,
        paper::handlers::list_events,
        imports::preview_watchlist,
        imports::paper::preview,
        imports::paper::import,
        journal::list,
        journal::create,
        journal::get_one,
        journal::update,
        journal::delete,
        journal::attachments::upload,
        journal::attachments::list,
        journal::attachments::download,
        journal::attachments::delete,
        journal::attachments::usage_view,
        drawings::list_symbols,
        drawings::get_symbol,
        drawings::put_symbol,
        drawings::delete_symbol,
        scripts::list_scripts,
        scripts::get_script,
        scripts::put_script,
        scripts::delete_script,
        scripts::community::publish_script,
        scripts::community::get_publication,
        scripts::community::unpublish_script,
        scripts::community::list_community_scripts,
        scripts::community::get_community_script,
        scripts::libraries::publish_version,
        scripts::libraries::list_libraries,
        scripts::libraries::get_library,
        scripts::libraries::update_library,
        scripts::libraries::get_version,
        scripts::libraries::resolve,
        templates::list_templates,
        templates::get_template,
        templates::put_template,
        templates::delete_template,
        drawing_templates::list_templates,
        drawing_templates::put_template,
        drawing_templates::delete_template,
        workspace::list_watchlists,
        workspace::get_watchlist,
        workspace::put_watchlist,
        workspace::delete_watchlist,
        workspace::list_layouts,
        workspace::get_layout,
        workspace::put_layout,
        workspace::delete_layout,
        push::handlers::get_settings,
        push::handlers::update_settings,
        push::handlers::rotate_ntfy_topic,
        push::handlers::vapid_public_key,
        push::handlers::list_subscriptions,
        push::handlers::register_subscription,
        push::handlers::delete_subscription,
        push::handlers::send_test,
        alerts::handlers::create_alert,
        alerts::handlers::list_alerts,
        alerts::handlers::get_alert,
        alerts::handlers::update_alert,
        alerts::handlers::pause_alert,
        alerts::handlers::resume_alert,
        alerts::handlers::delete_alert,
        alerts::handlers::list_alert_triggers,
        alerts::handlers::list_alert_log,
    ),
    components(schemas(
        error::Problem,
        error::FieldError,
        market::schema::TickSchema,
        market::schema::QuoteSchema,
        paper::schema::EventRecordSchema,
    )),
    modifiers(&BearerAuth),
    tags(
        (name = "auth", description = "Accounts, sign-in and tokens"),
        (name = "market", description = "Market data: provider keys, history, symbols, logos and the real-time WebSocket"),
        (name = "calendar", description = "Economic events and company earnings (docs/api-calendar.md)"),
        (name = "paper", description = "Paper trading accounts, orders, positions, fills and their event log; real-time updates over the WebSocket (docs/api-paper.md)"),
        (name = "imports", description = "Data from files exported from another platform: watchlists and paper trading history (docs/api-paper.md)"),
        (name = "journal", description = "Trading journal entries and their image attachments (docs/api-paper.md)"),
        (name = "drawings", description = "Chart drawings per symbol, synced across devices with optimistic concurrency (`If-Match`); change notifications over the WebSocket (docs/api-drawings.md)"),
        (name = "scripts", description = "Pine scripts of the user, synced across devices with optimistic concurrency (`If-Match`); change notifications over the WebSocket (docs/api-scripts.md)"),
        (name = "community", description = "Indicators and strategies published to every user of this server, always with their source (docs/api-scripts.md)"),
        (name = "libraries", description = "Pine libraries: immutable published versions, visibility to other users, import resolution (docs/api-scripts.md)"),
        (name = "templates", description = "Indicator templates (named sets of chart indicators) and drawing templates (named styles for one kind of drawing), with optimistic concurrency (`If-Match`) (docs/api-templates.md)"),
        (name = "workspace", description = "Watchlists and chart layouts, synced across devices with optimistic concurrency (`If-Match`); change notifications over the WebSocket (docs/api-workspace.md)"),
        (name = "notifications", description = "Notification channels (ntfy, Web Push, UnifiedPush, email), push subscriptions and test notifications (docs/api-notifications.md)"),
        (name = "alerts", description = "Price and Pine alerts evaluated on the server, their trigger log; real-time notices over the WebSocket (docs/api-alerts.md)"),
        (name = "meta", description = "Server status"),
    ),
)]
pub struct ApiDoc;

struct BearerAuth;

impl Modify for BearerAuth {
    fn modify(&self, openapi: &mut openapi::OpenApi) {
        let components = openapi.components.get_or_insert_with(Default::default);
        components.add_security_scheme(
            "bearer",
            SecurityScheme::Http(
                HttpBuilder::new()
                    .scheme(HttpAuthScheme::Bearer)
                    .bearer_format("JWT")
                    .build(),
            ),
        );
    }
}

/// The OpenAPI document.
#[utoipa::path(get, path = "/api/v1/openapi.json", tag = "meta", operation_id = "get_openapi",
    responses((status = 200, description = "OpenAPI 3 document")))]
pub async fn serve() -> Json<openapi::OpenApi> {
    Json(ApiDoc::openapi())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    /// Every operation has an explicit, unique `operationId`. Client generators
    /// (openapi-typescript, Swift/Kotlin generators) refuse duplicates, and the
    /// default (the handler's function name) collides easily (`delete`, `list`).
    #[test]
    fn operation_ids_are_unique() {
        let doc = serde_json::to_value(ApiDoc::openapi()).expect("serialize");
        let paths = doc["paths"].as_object().expect("paths");
        let mut seen: BTreeMap<String, String> = BTreeMap::new();
        let mut count = 0;
        for (path, item) in paths {
            for (method, op) in item.as_object().expect("path item") {
                let Some(id) = op.get("operationId").and_then(|v| v.as_str()) else {
                    panic!("{method} {path} has no operationId");
                };
                let at = format!("{method} {path}");
                if let Some(other) = seen.insert(id.to_owned(), at.clone()) {
                    panic!("operationId {id:?} is used by both {other} and {at}");
                }
                count += 1;
            }
        }
        assert_eq!(count, seen.len());
        assert!(count >= 63, "only {count} operations documented");
        // The two that used to collide as `delete`.
        assert_eq!(
            doc["paths"]["/api/v1/journal/entries/{id}"]["delete"]["operationId"],
            "delete_journal_entry"
        );
        assert_eq!(
            doc["paths"]["/api/v1/providers/{provider}/credentials"]["delete"]["operationId"],
            "delete_provider_credentials"
        );
    }
}
