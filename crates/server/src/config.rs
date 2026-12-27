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
            blob: match std::env::var("BLOB_BACKEND").as_deref() {
                Ok("pg") | Ok("postgres") => BlobConfig::Postgres,
                _ => BlobConfig::Fs {
                    root: std::env::var("BLOB_FS_ROOT")
                        .unwrap_or_else(|_| "./data/blobs".to_string()),
                },
            },
        })
    }
}
