//! candela-server binary: load config, connect the database, serve the API.

#![forbid(unsafe_code)]

use std::{net::SocketAddr, sync::Arc};

use candela_server::{
    AppState,
    config::Config,
    db,
    email::Mailer,
    market::{hub::HubConfig, providers::LiveProviders},
    rate_limit::AuthQuotas,
    router,
};
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();

    let config = Config::from_env()?;
    tracing::info!(?config, "configuration loaded");

    let pool = db::connect_and_migrate(&config.database_url).await?;
    let mailer = Mailer::from_config(config.smtp.as_ref())?;
    let bind = config.bind;
    let commit = config.commit.clone().unwrap_or_else(|| "unknown".into());
    let state = AppState::with_providers(
        config,
        pool,
        mailer,
        AuthQuotas::default(),
        Arc::new(LiveProviders::warmed_up()),
        HubConfig::default(),
    )?;
    state.attachments.start_sweeper(state.db.clone());
    if let Some(web) = &state.web {
        tracing::info!(dir = %web.dir().display(), "serving the web app at /");
    }

    let listener = tokio::net::TcpListener::bind(bind).await?;
    tracing::info!(
        addr = %bind,
        version = env!("CARGO_PKG_VERSION"),
        commit,
        "candela-server listening"
    );

    axum::serve(
        listener,
        router(state).into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown_signal())
    .await?;
    Ok(())
}

async fn shutdown_signal() {
    let ctrl_c = async {
        if let Err(err) = tokio::signal::ctrl_c().await {
            tracing::error!(%err, "failed to listen for ctrl-c");
        }
    };
    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut sig) => {
                sig.recv().await;
            }
            Err(err) => tracing::error!(%err, "failed to listen for SIGTERM"),
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        () = ctrl_c => {},
        () = terminate => {},
    }
    tracing::info!("shutting down");
}
