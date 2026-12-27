//! file0 backend — a document store for the 0-suite on the shared content plane.
//!
//! Axum + Postgres with row-level-security tenant isolation (`zero-tenant`),
//! password auth (`zero-auth`), per-folder/document ReBAC (`zero-authz`), and
//! documents/folders/bytes in `zero-docstore`. The blob backend defaults to the
//! local filesystem; metadata is always Postgres under RLS.
#![forbid(unsafe_code)]

use std::sync::Arc;

use anyhow::Context;
use sqlx::postgres::PgPoolOptions;
use zero_docstore::{BlobStore, DocStore, OpenDalBlobStore, PgBlobStore};

mod auth;
mod authz;
mod config;
mod error;
mod routes;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();

    let cfg = config::Config::from_env()?;

    let pool = PgPoolOptions::new()
        .max_connections(cfg.max_connections)
        .connect(&cfg.database_url)
        .await
        .context("connecting to Postgres")?;

    // App tables (tenancy, identity, authz) via embedded migrations; the shared
    // plumbing's schemas (login lockout, the content plane) via their published,
    // idempotent DDL — so there is one schema source per concern, no copies.
    sqlx::migrate!("./migrations")
        .run(&pool)
        .await
        .context("running migrations")?;
    sqlx::raw_sql(zero_auth::lockout::MIGRATION_SQL)
        .execute(&pool)
        .await
        .context("creating the lockout table")?;
    sqlx::raw_sql(zero_docstore::MIGRATION_SQL)
        .execute(&pool)
        .await
        .context("creating the content-plane tables")?;

    let blobs: Arc<dyn BlobStore> = match &cfg.blob {
        config::BlobConfig::Fs { root } => {
            std::fs::create_dir_all(root)
                .with_context(|| format!("creating blob directory {root}"))?;
            let op = opendal::Operator::new(opendal::services::Fs::default().root(root))
                .context("building the filesystem blob store")?;
            tracing::info!("blob storage: filesystem at {root}");
            Arc::new(OpenDalBlobStore::new(op))
        }
        config::BlobConfig::Postgres => {
            tracing::info!("blob storage: Postgres (demo/small deployments)");
            Arc::new(PgBlobStore::new(pool.clone()))
        }
    };
    let docstore = DocStore::new(pool.clone(), blobs);

    let sessions = routes::session_layer(&pool, cfg.secure_cookies).await?;
    let app = routes::router(pool, docstore, sessions, &cfg.web_dist);

    let listener = tokio::net::TcpListener::bind(&cfg.bind_addr)
        .await
        .with_context(|| format!("binding {}", cfg.bind_addr))?;
    tracing::info!("file0-server listening on http://{}", cfg.bind_addr);
    axum::serve(listener, app).await.context("server error")?;
    Ok(())
}
