//! Process configuration, entirely from the environment (12-factor; Docker-friendly).

/// Where rendition bytes are stored. Metadata is always Postgres under RLS; this
/// chooses only the blob backend.
pub enum BlobConfig {
    /// Local filesystem via OpenDAL `fs` — the turnkey self-host default. One data
    /// directory, trivial to back up. `BLOB_FS_ROOT` sets the path.
    Fs { root: String },
    /// Bytes in Postgres (`blobs` table). Fine for demos and tiny deployments; not
    /// for a real file store (it bloats the database and its backups).
    Postgres,
    /// S3-compatible object storage via OpenDAL, for scale — AWS and every
    /// S3-compatible service (DigitalOcean Spaces, Cloudflare R2, MinIO, Backblaze
    /// B2, on-prem). Credentials left unset fall back to OpenDAL's environment /
    /// instance-role chain (so AWS IRSA works with no static key). `BLOB_S3_*` vars.
    S3 {
        bucket: String,
        region: Option<String>,
        endpoint: Option<String>,
        access_key_id: Option<String>,
        secret_access_key: Option<String>,
        root: Option<String>,
        /// Use virtual-hosted-style addressing (`bucket.host`) instead of the
        /// default path-style (`host/bucket`). Default path-style keeps MinIO and
        /// most on-prem S3 working out of the box; set true for services that only
        /// accept virtual-host style. `BLOB_S3_VIRTUAL_HOST_STYLE`.
        virtual_host_style: bool,
    },
    /// Google Cloud Storage via OpenDAL. Credentials left unset fall back to
    /// OpenDAL's config load / VM metadata, so **GCP Workload Identity** works with
    /// no static key; otherwise give the service-account JSON inline
    /// (`BLOB_GCS_CREDENTIAL`) or a path to it (`BLOB_GCS_CREDENTIAL_PATH`).
    /// `BLOB_GCS_*` vars.
    Gcs {
        bucket: String,
        root: Option<String>,
        endpoint: Option<String>,
        credential: Option<String>,
        credential_path: Option<String>,
    },
    /// Azure Blob Storage via OpenDAL. Credentials left unset fall back to OpenDAL's
    /// config load, so **Azure Managed / Workload Identity** works with no static
    /// key; otherwise give an account key (`BLOB_AZBLOB_ACCOUNT_KEY`) or a SAS token
    /// (`BLOB_AZBLOB_SAS_TOKEN`). `BLOB_AZBLOB_*` vars.
    Azblob {
        container: String,
        root: Option<String>,
        endpoint: Option<String>,
        account_name: Option<String>,
        account_key: Option<String>,
        sas_token: Option<String>,
    },
    /// A WebDAV server via OpenDAL. `BLOB_WEBDAV_*` vars.
    WebDav {
        endpoint: String,
        username: Option<String>,
        password: Option<String>,
        root: Option<String>,
    },
}

impl BlobConfig {
    /// `BLOB_BACKEND`: `fs` (default) · `pg` · `s3` · `gcs` · `azblob` · `webdav`.
    ///
    /// NOTE: suite apps sharing one content plane must point at the same backend,
    /// or a rendition written by one is unreadable by another.
    fn from_env() -> anyhow::Result<Self> {
        fn opt(k: &str) -> Option<String> {
            std::env::var(k).ok().filter(|s| !s.is_empty())
        }
        fn flag(k: &str) -> bool {
            opt(k).is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        }
        Ok(match opt("BLOB_BACKEND").as_deref() {
            Some("pg") | Some("postgres") => BlobConfig::Postgres,
            None | Some("fs") => BlobConfig::Fs {
                root: opt("BLOB_FS_ROOT").unwrap_or_else(|| "./data/blobs".to_string()),
            },
            Some("s3") => BlobConfig::S3 {
                bucket: opt("BLOB_S3_BUCKET")
                    .ok_or_else(|| anyhow::anyhow!("BLOB_BACKEND=s3 requires BLOB_S3_BUCKET"))?,
                region: opt("BLOB_S3_REGION"),
                endpoint: opt("BLOB_S3_ENDPOINT"),
                access_key_id: opt("BLOB_S3_ACCESS_KEY_ID"),
                secret_access_key: opt("BLOB_S3_SECRET_ACCESS_KEY"),
                root: opt("BLOB_S3_ROOT"),
                virtual_host_style: flag("BLOB_S3_VIRTUAL_HOST_STYLE"),
            },
            Some("gcs") => BlobConfig::Gcs {
                bucket: opt("BLOB_GCS_BUCKET")
                    .ok_or_else(|| anyhow::anyhow!("BLOB_BACKEND=gcs requires BLOB_GCS_BUCKET"))?,
                root: opt("BLOB_GCS_ROOT"),
                endpoint: opt("BLOB_GCS_ENDPOINT"),
                credential: opt("BLOB_GCS_CREDENTIAL"),
                credential_path: opt("BLOB_GCS_CREDENTIAL_PATH"),
            },
            Some("azblob") => BlobConfig::Azblob {
                container: opt("BLOB_AZBLOB_CONTAINER").ok_or_else(|| {
                    anyhow::anyhow!("BLOB_BACKEND=azblob requires BLOB_AZBLOB_CONTAINER")
                })?,
                root: opt("BLOB_AZBLOB_ROOT"),
                endpoint: opt("BLOB_AZBLOB_ENDPOINT"),
                account_name: opt("BLOB_AZBLOB_ACCOUNT_NAME"),
                account_key: opt("BLOB_AZBLOB_ACCOUNT_KEY"),
                sas_token: opt("BLOB_AZBLOB_SAS_TOKEN"),
            },
            Some("webdav") => BlobConfig::WebDav {
                endpoint: opt("BLOB_WEBDAV_ENDPOINT").ok_or_else(|| {
                    anyhow::anyhow!("BLOB_BACKEND=webdav requires BLOB_WEBDAV_ENDPOINT")
                })?,
                username: opt("BLOB_WEBDAV_USERNAME"),
                password: opt("BLOB_WEBDAV_PASSWORD"),
                root: opt("BLOB_WEBDAV_ROOT"),
            },
            Some(other) => {
                anyhow::bail!(
                    "unknown BLOB_BACKEND {other:?} (expected fs|pg|s3|gcs|azblob|webdav)"
                )
            }
        })
    }
}

/// id0 / Keycloak client configuration. Present only when the realm's JWKS is
/// configured — either a URL to fetch at startup (`ID0_JWKS_URL`, e.g.
/// `{keycloak}/realms/forkable/protocol/openid-connect/certs`) or the JSON inline
/// (`ID0_JWKS_JSON`). The URL is preferred: no paste, and it tracks key material.
/// Absent → password login only.
pub struct Id0Config {
    /// The JWKS as JSON, if configured inline.
    pub jwks_json: Option<String>,
    /// The JWKS URL to fetch at startup, if configured.
    pub jwks_url: Option<String>,
    /// The `iss` claim file0 requires.
    pub issuer: String,
    /// The `aud` claim file0 requires.
    pub audience: String,
}

impl Id0Config {
    /// Build from the environment, or `None` when neither JWKS source is set.
    fn from_env() -> Option<Self> {
        let jwks_json = std::env::var("ID0_JWKS_JSON").ok().filter(|s| !s.is_empty());
        let jwks_url = std::env::var("ID0_JWKS_URL").ok().filter(|s| !s.is_empty());
        (jwks_json.is_some() || jwks_url.is_some()).then(|| Id0Config {
            jwks_json,
            jwks_url,
            issuer: std::env::var("ID0_ISSUER").unwrap_or_else(|_| "id0".to_string()),
            audience: std::env::var("ID0_AUDIENCE").unwrap_or_else(|_| "0-suite".to_string()),
        })
    }
}

/// Server configuration.
pub struct Config {
    /// Postgres connection string. MUST point at the NOSUPERUSER app role so RLS
    /// is enforced (a superuser connection silently bypasses row-level security).
    pub database_url: String,
    /// Address to bind the HTTP server to.
    pub bind_addr: String,
    /// Postgres connection-pool size.
    pub max_connections: u32,
    /// Mark the session cookie `Secure` (set in production behind HTTPS).
    pub secure_cookies: bool,
    /// Directory holding the built SPA (`web/dist`), served under `/app`; absent →
    /// `/app` 404s and the API is unaffected.
    pub web_dist: String,
    /// Where document bytes live.
    pub blob: BlobConfig,
    /// When set, file0 also accepts id0/Keycloak bearer tokens (and serves `/enter`),
    /// so the gateway shell and other suite apps can reach it. `None` → password only.
    pub id0: Option<Id0Config>,
}

impl Config {
    pub fn from_env() -> anyhow::Result<Self> {
        Ok(Self {
            database_url: std::env::var("DATABASE_URL")
                .map_err(|_| anyhow::anyhow!("DATABASE_URL must be set"))?,
            bind_addr: std::env::var("BIND_ADDR").unwrap_or_else(|_| "127.0.0.1:8100".to_string()),
            max_connections: std::env::var("MAX_CONNECTIONS")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(5),
            secure_cookies: std::env::var("SECURE_COOKIES")
                .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
                .unwrap_or(false),
            web_dist: std::env::var("WEB_DIST").unwrap_or_else(|_| "web/dist".to_string()),
            blob: BlobConfig::from_env()?,
            id0: Id0Config::from_env(),
        })
    }
}
