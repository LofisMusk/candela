//! PostgreSQL pool and migrations.

use std::time::Duration;

use sqlx::{PgPool, migrate::Migrator, postgres::PgPoolOptions};

/// Migrations embedded from `server/migrations/` at compile time.
pub static MIGRATOR: Migrator = sqlx::migrate!("./migrations");

/// Connects to `database_url` and applies pending migrations.
pub async fn connect_and_migrate(database_url: &str) -> anyhow::Result<PgPool> {
    let pool = PgPoolOptions::new()
        .max_connections(10)
        .acquire_timeout(Duration::from_secs(10))
        .connect(database_url)
        .await
        .map_err(|err| anyhow::anyhow!("cannot connect to PostgreSQL: {err}"))?;
    MIGRATOR
        .run(&pool)
        .await
        .map_err(|err| anyhow::anyhow!("database migration failed: {err}"))?;
    tracing::info!("database migrations applied");
    Ok(pool)
}
