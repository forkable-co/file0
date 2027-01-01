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
mod id0;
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
        config::BlobConfig::S3 {
            bucket,
            region,
            endpoint,
            access_key_id,
            secret_access_key,
            root,
            virtual_host_style,
        } => {
            let mut b = opendal::services::S3::default().bucket(bucket);
            if let Some(r) = region {
                b = b.region(r);
            }
            if let Some(e) = endpoint {
                b = b.endpoint(e);
            }
            if let (Some(k), Some(s)) = (access_key_id, secret_access_key) {
                b = b.access_key_id(k).secret_access_key(s);
            }
            if let Some(p) = root {
                b = b.root(p);
            }
            if *virtual_host_style {
                b = b.enable_virtual_host_style();
            }
            let op = opendal::Operator::new(b).context("building the S3 blob store")?;
            check_blob_reachable(&op, &format!("S3 bucket {bucket}")).await?;
            tracing::info!("blob storage: S3 bucket {bucket}");
            Arc::new(OpenDalBlobStore::new(op))
        }
        config::BlobConfig::Gcs {
            bucket,
            root,
            endpoint,
            credential,
            credential_path,
        } => {
            let mut b = opendal::services::Gcs::default().bucket(bucket);
            if let Some(p) = root {
                b = b.root(p);
            }
            if let Some(e) = endpoint {
                b = b.endpoint(e);
            }
            if let Some(c) = credential {
                b = b.credential(c);
            }
            if let Some(p) = credential_path {
                b = b.credential_path(p);
            }
            let op = opendal::Operator::new(b).context("building the GCS blob store")?;
            check_blob_reachable(&op, &format!("GCS bucket {bucket}")).await?;
            tracing::info!("blob storage: GCS bucket {bucket}");
            Arc::new(OpenDalBlobStore::new(op))
        }
        config::BlobConfig::Azblob {
            container,
            root,
            endpoint,
            account_name,
            account_key,
            sas_token,
        } => {
            let mut b = opendal::services::Azblob::default().container(container);
            if let Some(p) = root {
                b = b.root(p);
            }
            if let Some(e) = endpoint {
                b = b.endpoint(e);
            }
            if let Some(n) = account_name {
                b = b.account_name(n);
            }
            if let Some(k) = account_key {
                b = b.account_key(k);
            }
            if let Some(t) = sas_token {
                b = b.sas_token(t);
            }
            let op = opendal::Operator::new(b).context("building the Azure Blob store")?;
            check_blob_reachable(&op, &format!("Azure Blob container {container}")).await?;
            tracing::info!("blob storage: Azure Blob container {container}");
            Arc::new(OpenDalBlobStore::new(op))
        }
        config::BlobConfig::WebDav {
            endpoint,
            username,
            password,
            root,
        } => {
            let mut b = opendal::services::Webdav::default().endpoint(endpoint);
            if let Some(u) = username {
                b = b.username(u);
            }
            if let Some(pw) = password {
                b = b.password(pw);
            }
            if let Some(p) = root {
                b = b.root(p);
            }
            let op = opendal::Operator::new(b).context("building the WebDAV blob store")?;
            check_blob_reachable(&op, &format!("WebDAV at {endpoint}")).await?;
            tracing::info!("blob storage: WebDAV at {endpoint}");
            Arc::new(OpenDalBlobStore::new(op))
        }
    };
    let docstore = DocStore::new(pool.clone(), blobs);

    // Optional id0 client path: when the realm JWKS is configured, file0 also accepts
    // id0/Keycloak bearer tokens and serves `/enter`, so the gateway shell and other
    // suite apps can reach it. Default: off, password login only.
    let id0 = match cfg.id0.as_ref() {
        Some(c) => {
            tracing::info!(
                "id0 client enabled: accepting id0 bearer tokens (issuer {}, audience {})",
                c.issuer,
                c.audience
            );
            Some(Arc::new(id0::Verifier::from_config(c).await?))
        }
        None => {
            tracing::info!(
                "id0 client disabled (neither ID0_JWKS_URL nor ID0_JWKS_JSON set): password login only"
            );
            None
        }
    };

    let sessions = routes::session_layer(&pool, cfg.secure_cookies).await?;
    let app = routes::router(pool, docstore, sessions, &cfg.web_dist, id0);

    let listener = tokio::net::TcpListener::bind(&cfg.bind_addr)
        .await
        .with_context(|| format!("binding {}", cfg.bind_addr))?;
    tracing::info!("file0-server listening on http://{}", cfg.bind_addr);
    axum::serve(listener, app).await.context("server error")?;
    Ok(())
}

/// Fail fast on a misconfigured blob backend (honest state, `core.md` §6): probe
/// the store at boot so a wrong bucket/container, bad endpoint or missing
/// credentials surfaces as a clear startup error, not a 500 on the user's first
/// upload. `Operator::check` performs a cheap existence probe against the root.
async fn check_blob_reachable(op: &opendal::Operator, what: &str) -> anyhow::Result<()> {
    op.check().await.with_context(|| {
        format!(
            "blob backend unreachable: {what}. Check the bucket/container exists, the \
             endpoint/region are correct, and credentials (or the ambient instance/\
             workload-identity role) grant access."
        )
    })
}
