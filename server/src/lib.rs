//! candela-server: the Candela backend. See `server/AGENTS.md`.
//!
//! The binary (`main.rs`) only loads [`config::Config`], connects the database
//! and serves [`router`]; everything else lives here so integration tests can
//! drive the real router.

#![forbid(unsafe_code)]

pub mod alerts;
pub mod auth;
pub mod calendar;
pub mod config;
pub mod cors;
pub mod db;
pub mod drawing_templates;
pub mod drawings;
pub mod email;
pub mod error;
pub mod extract;
pub mod imports;
pub mod journal;
pub mod logos;
pub mod market;
pub mod notify;
pub mod openapi;
pub mod paper;
pub mod push;
pub mod rate_limit;
pub mod scripts;
pub mod templates;
pub mod web;
pub mod workspace;
pub mod ws;

use std::{ops::Deref, sync::Arc};

use axum::{Json, Router, extract::State, routing::get};
use serde::Serialize;
use sqlx::PgPool;
use tower_http::trace::TraceLayer;
use utoipa::ToSchema;

use crate::{
    auth::tokens::{JwtKeys, RefreshKey},
    config::Config,
    email::Mailer,
    market::{
        Gateway,
        hub::HubConfig,
        providers::{LiveProviders, ProviderFactory},
    },
    rate_limit::{AuthQuotas, RateLimiter},
};

/// Shared application state; cheap to clone.
#[derive(Clone)]
pub struct AppState(Arc<AppStateInner>);

pub struct AppStateInner {
    pub config: Config,
    pub db: PgPool,
    pub mailer: Mailer,
    pub jwt: JwtKeys,
    pub refresh_key: RefreshKey,
    pub limiter: RateLimiter,
    pub quotas: AuthQuotas,
    pub market: Arc<Gateway>,
    pub paper: paper::Paper,
    /// Journal attachment files (`$CANDELA_DATA_DIR/attachments`).
    pub attachments: journal::storage::Store,
    /// `drawings_changed` fan-out to WebSocket connections.
    pub drawings: drawings::Notifier,
    /// Script change notices (`scripts_subscribe`).
    pub scripts: scripts::Notifier,
    /// Watchlist and layout change notices (`workspace_subscribe`).
    pub workspace: workspace::Notifier,
    /// WebAuthn relying party (`CANDELA_WEBAUTHN_*`); `None` disables passkeys.
    pub webauthn: Option<Arc<webauthn_rs::Webauthn>>,
    /// Passkey ceremonies in flight.
    pub challenges: auth::challenges::Challenges,
    /// One-time codes of the native sign-in flow.
    pub native_codes: auth::native::codes::NativeCodes,
    /// Push notifications (ntfy, Web Push, UnifiedPush, email).
    pub push: push::Notifier,
    /// The alerts engine.
    pub alerts: alerts::Alerts,
    /// Coin and company logos; `None` when switched off.
    pub logos: Option<logos::Logos>,
    /// Economic events and company earnings.
    pub calendar: calendar::Calendar,
    /// The web app served at `/` (`CANDELA_WEB_DIR`), if any.
    pub web: Option<web::WebApp>,
}

impl Deref for AppState {
    type Target = AppStateInner;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl AppState {
    /// State with the production market-data providers.
    pub fn new(
        config: Config,
        db: PgPool,
        mailer: Mailer,
        quotas: AuthQuotas,
    ) -> anyhow::Result<Self> {
        Self::with_providers(
            config,
            db,
            mailer,
            quotas,
            Arc::new(LiveProviders::default()),
            HubConfig::default(),
        )
    }

    /// State with custom market-data providers (tests use mocks).
    ///
    /// Creates the attachments directory below `CANDELA_DATA_DIR` (failing if
    /// it is not writable). Inside a Tokio runtime this also starts the paper
    /// trading service (it loads every paper account and starts their price
    /// feeds) and the alerts engine (it starts every active alert). The attachment sweep is started by the binary
    /// ([`journal::storage::Store::start_sweeper`]); tests call `sweep` directly.
    pub fn with_providers(
        config: Config,
        db: PgPool,
        mailer: Mailer,
        quotas: AuthQuotas,
        providers: Arc<dyn ProviderFactory>,
        hub: HubConfig,
    ) -> anyhow::Result<Self> {
        let jwt = JwtKeys::new(&config.jwt_secret)?;
        let refresh_key = RefreshKey::new(&config.jwt_secret);
        let market = Arc::new(
            Gateway::new(providers, &config.secret_key, hub).with_databento(
                config
                    .databento
                    .as_ref()
                    .map(market::databento::Databento::new),
            ),
        );
        let paper = paper::Paper::new(db.clone(), market.clone());
        paper.start();
        let attachments = journal::storage::Store::open(&config.data_dir)?;
        // Decoration: a broken cache directory must not stop the server.
        let logos = config.logos.as_ref().and_then(|settings| {
            logos::Logos::open(&config.data_dir, settings)
                .inspect_err(|err| tracing::warn!(%err, "logos are off: cannot open their cache"))
                .ok()
        });
        let calendar = calendar::Calendar::open(&config.data_dir, &config.calendar)?;
        let images: &[&str] = match &config.logos {
            Some(l) if l.elbstream => &[logos::elbstream::ORIGIN],
            _ => &[],
        };
        let web = config
            .web_dir
            .as_deref()
            .map(|dir| web::WebApp::open(dir, &config.public_url, images))
            .transpose()?;
        let webauthn = auth::passkeys::relying_party(config.webauthn.as_ref()).map(Arc::new);
        if let Some(rp) = &config.webauthn
            && webauthn.is_some()
            && !config.native_passkey_page_works()
        {
            tracing::warn!(
                rp_id = %rp.rp_id,
                "CANDELA_WEBAUTHN_ORIGINS does not include CANDELA_PUBLIC_URL: the native apps' passkey sign-in page (/api/v1/auth/native/passkey) cannot work on this server"
            );
        }
        let push = push::Notifier::new(
            db.clone(),
            mailer.clone(),
            &config,
            push::NotifierOptions::default(),
        )?;
        let alerts = alerts::Alerts::new(db.clone(), market.clone(), push.clone());
        alerts.start();
        Ok(Self(Arc::new(AppStateInner {
            config,
            db,
            mailer,
            jwt,
            refresh_key,
            limiter: RateLimiter::new(),
            quotas,
            market,
            paper,
            attachments,
            drawings: drawings::Notifier::default(),
            scripts: scripts::Notifier::default(),
            workspace: workspace::Notifier::default(),
            webauthn,
            challenges: auth::challenges::Challenges::default(),
            native_codes: auth::native::codes::NativeCodes::default(),
            push,
            alerts,
            logos,
            calendar,
            web,
        })))
    }
}

#[derive(Serialize, ToSchema)]
pub struct Health {
    status: &'static str,
    version: &'static str,
    /// Git commit the server was built from (7 to 40 hexadecimal characters,
    /// normally the full hash). Left out when unknown, e.g. in local builds.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(example = "b759b95d0c1f4a3e8d2b6c7f9a0e1d2c3b4a5f60")]
    commit: Option<String>,
}

/// Liveness probe.
#[utoipa::path(get, path = "/healthz", tag = "meta", operation_id = "healthz",
    responses((status = 200, description = "Server is up", body = Health)))]
pub async fn healthz(State(state): State<AppState>) -> Json<Health> {
    Json(Health {
        status: "ok",
        version: env!("CARGO_PKG_VERSION"),
        commit: state.config.commit.clone(),
    })
}

/// The complete HTTP API.
pub fn router(state: AppState) -> Router {
    let max_attachment = state.config.attachment_max_bytes;
    let api = Router::new()
        .nest("/auth", auth::router())
        .merge(market::router())
        .merge(logos::router())
        .merge(calendar::router())
        .merge(paper::router())
        .merge(imports::router())
        .merge(journal::router(max_attachment))
        .merge(drawings::router())
        .merge(scripts::router())
        .merge(templates::router())
        .merge(drawing_templates::router())
        .merge(workspace::router())
        .merge(push::router())
        .merge(alerts::router())
        .route("/ws", get(ws::handler))
        .route("/openapi.json", get(openapi::serve));
    let cors = cors::layer(&state.config);
    let app = Router::new()
        .route("/healthz", get(healthz))
        .nest("/api/v1", api);
    // The web app answers whatever no route matched; it keeps `/api/…` and
    // `/healthz` a plain 404 (see `web`).
    let app = match state.web.clone() {
        Some(web) => app.fallback(move |req: axum::extract::Request| {
            let web = web.clone();
            async move { web.serve(req).await }
        }),
        None => app,
    };
    // CORS wraps every route (errors and the 404 fallback too, so browsers can
    // read problem documents); tracing wraps CORS so preflights are logged.
    let app = match cors {
        Some(cors) => app.layer(cors),
        None => app,
    };
    app.layer(TraceLayer::new_for_http()).with_state(state)
}
