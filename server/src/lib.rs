//! candela-server: the Candela backend. See `server/AGENTS.md`.
//!
//! The binary (`main.rs`) only loads [`config::Config`], connects the database
//! and serves [`router`]; everything else lives here so integration tests can
//! drive the real router.

#![forbid(unsafe_code)]

pub mod auth;
pub mod config;
pub mod db;
pub mod email;
pub mod error;
pub mod extract;
pub mod openapi;
pub mod rate_limit;

use std::{ops::Deref, sync::Arc};

use axum::{Json, Router, routing::get};
use serde::Serialize;
use sqlx::PgPool;
use tower_http::trace::TraceLayer;
use utoipa::ToSchema;

use crate::{
    auth::tokens::JwtKeys,
    config::Config,
    email::Mailer,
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
    pub limiter: RateLimiter,
    pub quotas: AuthQuotas,
}

impl Deref for AppState {
    type Target = AppStateInner;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl AppState {
    pub fn new(
        config: Config,
        db: PgPool,
        mailer: Mailer,
        quotas: AuthQuotas,
    ) -> anyhow::Result<Self> {
        let jwt = JwtKeys::new(&config.jwt_secret)?;
        Ok(Self(Arc::new(AppStateInner {
            config,
            db,
            mailer,
            jwt,
            limiter: RateLimiter::new(),
            quotas,
        })))
    }
}

#[derive(Serialize, ToSchema)]
pub struct Health {
    status: &'static str,
    version: &'static str,
}

/// Liveness probe.
#[utoipa::path(get, path = "/healthz", tag = "meta",
    responses((status = 200, description = "Server is up", body = Health)))]
pub async fn healthz() -> Json<Health> {
    Json(Health {
        status: "ok",
        version: env!("CARGO_PKG_VERSION"),
    })
}

/// The complete HTTP API.
pub fn router(state: AppState) -> Router {
    let api = Router::new()
        .nest("/auth", auth::router())
        .route("/openapi.json", get(openapi::serve));
    Router::new()
        .route("/healthz", get(healthz))
        .nest("/api/v1", api)
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}
