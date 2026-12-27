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
    /// S3-compatible object storage via OpenDAL, for scale. Credentials left unset
    /// fall back to OpenDAL's environment / instance-role chain. `BLOB_S3_*` vars.
    S3 {
        bucket: String,
        region: Option<String>,
        endpoint: Option<String>,
        access_key_id: Option<String>,
        secret_access_key: Option<String>,
        root: Option<String>,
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
    /// `BLOB_BACKEND`: `fs` (default) · `pg` · `s3` · `webdav`.
    ///
    /// NOTE: suite apps sharing one content plane must point at the same backend,
    /// or a rendition written by one is unreadable by another.
    fn from_env() -> anyhow::Result<Self> {
        fn opt(k: &str) -> Option<String> {
            std::env::var(k).ok().filter(|s| !s.is_empty())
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
                anyhow::bail!("unknown BLOB_BACKEND {other:?} (expected fs|pg|s3|webdav)")
            }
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
        })
    }
}
