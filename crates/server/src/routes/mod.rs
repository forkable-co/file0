//! HTTP routes.
//!
//! `/v1/auth/*` is session-based authentication. `/v1/folders` and
//! `/v1/documents` are the tenant-scoped document store, each item gated by the
//! `zero-authz` ReBAC authorizer (a document inherits from its folder).

use anyhow::Context;
use axum::Router;
use axum::http::StatusCode;
use axum::response::{Html, IntoResponse, Redirect};
use axum::routing::{get, post};
use sqlx::PgPool;
use tower_http::services::ServeDir;
use tower_sessions::{ExpiredDeletion, SessionManagerLayer};
use tower_sessions_sqlx_store::PostgresStore;

pub mod documents;
pub mod folders;
pub mod locks;
pub mod members;
pub mod renditions;

const AUTHZ_CACHE_TTL: std::time::Duration = std::time::Duration::from_secs(5);

#[derive(Clone)]
pub struct AppState {
    pub pool: PgPool,
    /// The shared content plane (0-libs `zero-docstore`): documents, renditions,
    /// folders and their bytes. file0 adds authorization and HTTP on top.
    pub docstore: zero_docstore::DocStore,
    /// Short-lived per-tenant cache of built permission engines.
    pub authz: crate::authz::AuthzCache,
    /// When set, file0 also accepts id0/Keycloak bearer tokens (validated against the
    /// realm's JWKS) and serves `/enter`. `None` → password login only.
    pub id0: Option<std::sync::Arc<crate::id0::Verifier>>,
}

/// Map a content-plane error onto the app error contract.
pub(crate) fn docstore_err(e: zero_docstore::DocError) -> crate::error::AppError {
    crate::error::AppError::Internal(anyhow::anyhow!("content store: {e}"))
}

/// Require that `user` holds `perm` on object `(typ, id)`, via the tenant's
/// `zero-authz` engine (documents inherit from their folder). `Forbidden` otherwise.
pub(crate) async fn require_perm(
    st: &AppState,
    user: &zero_auth::CurrentUser,
    typ: &'static str,
    id: uuid::Uuid,
    perm: &str,
) -> crate::error::Result<()> {
    let mut tx = zero_tenant::begin_tenant(&st.pool, user.tenant_id).await?;
    let engine = crate::authz::engine_for(&st.authz, &mut tx, user.tenant_id).await?;
    tx.commit().await?;
    if engine.check(
        user.tenant_id,
        user.user_id,
        perm,
        &zero_authz::ObjectRef::new(typ, id),
    ) {
        Ok(())
    } else {
        Err(crate::error::AppError::Forbidden)
    }
}

/// The tenant's permission engine (cached), for filtering a list by `view`.
pub(crate) async fn engine_for_request(
    st: &AppState,
    tenant: uuid::Uuid,
) -> crate::error::Result<std::sync::Arc<crate::authz::FileEngine>> {
    let mut tx = zero_tenant::begin_tenant(&st.pool, tenant).await?;
    let engine = crate::authz::engine_for(&st.authz, &mut tx, tenant).await?;
    tx.commit().await?;
    Ok(engine)
}

/// Build the session-manager layer over a Postgres-backed store (sessions survive
/// a restart and are shared across replicas; the table holds no tenant data).
pub async fn session_layer(
    pool: &PgPool,
    secure_cookies: bool,
) -> anyhow::Result<SessionManagerLayer<PostgresStore>> {
    let store = PostgresStore::new(pool.clone());
    store
        .migrate()
        .await
        .context("creating the session store table")?;

    let reaper = store.clone();
    tokio::spawn(async move {
        if let Err(e) = reaper
            .continuously_delete_expired(tokio::time::Duration::from_secs(600))
            .await
        {
            tracing::warn!("session store expiry sweep stopped: {e}");
        }
    });

    Ok(SessionManagerLayer::new(store).with_secure(secure_cookies))
}

/// Inject the suite monitor-widget config into the served index.html, if configured.
/// When TYPE0_WIDGET_URL + TYPE0_WIDGET_CHANNEL are set, emit a window.__TYPE0_WIDGET__
/// global that the shared kit's autoMountSupportWidget (@forkable-co/ui) reads to load
/// type0's widget with telemetry. Unset => unchanged. Values are operator-set env.
fn inject_suite_widget(html: String) -> String {
    let (Ok(url), Ok(channel)) = (
        std::env::var("TYPE0_WIDGET_URL"),
        std::env::var("TYPE0_WIDGET_CHANNEL"),
    ) else {
        return html;
    };
    if url.is_empty() || channel.is_empty() {
        return html;
    }
    let telemetry = std::env::var("TYPE0_WIDGET_TELEMETRY")
        .map(|v| v != "false" && v != "0")
        .unwrap_or(true);
    let cfg = serde_json::json!({ "baseUrl": url, "channelToken": channel, "telemetry": telemetry });
    let snippet = format!("<script>window.__TYPE0_WIDGET__={cfg};</script>");
    match html.rfind("</head>") {
        Some(i) => { let mut s = html; s.insert_str(i, &snippet); s }
        None => format!("{snippet}{html}"),
    }
}

pub fn router(
    pool: PgPool,
    docstore: zero_docstore::DocStore,
    sessions: SessionManagerLayer<PostgresStore>,
    web_dist: &str,
    id0: Option<std::sync::Arc<crate::id0::Verifier>>,
) -> Router {
    let state = AppState {
        pool,
        docstore,
        authz: crate::authz::AuthzCache::new(AUTHZ_CACHE_TTL),
        id0,
    };

    // The built SPA under /app (once there is one); any /app path that is not a
    // real asset serves index.html so the client router boots. Absent → /app 404s.
    let i18n_dir = std::env::var("I18N_DIR").unwrap_or_else(|_| format!("{web_dist}/i18n"));
        let index_html =
        std::fs::read_to_string(format!("{web_dist}/index.html")).ok().map(inject_suite_widget).map(inject_suite_locales)
        .map(|h| inject_suite_locales_index(h, &i18n_dir));
    let spa_fallback = move |uri: axum::http::Uri| {
        let html = index_html.clone();
        async move {
            match html {
                Some(h) if uri.path().starts_with("/app") => Html(h).into_response(),
                _ => StatusCode::NOT_FOUND.into_response(),
            }
        }
    };

    Router::new()
        .route("/health", get(|| async { "ok" }))
        .route("/", get(|| async { Redirect::temporary("/app/") }))
        .nest_service("/app/assets", ServeDir::new(format!("{web_dist}/assets")))
        .route("/v1/auth/signup", post(crate::auth::signup))
        .route("/v1/auth/login", post(crate::auth::login))
        .route("/v1/auth/logout", post(crate::auth::logout))
        .route("/v1/auth/me", get(crate::auth::me))
        .route("/v1/suite", get(crate::id0::suite))
        .route("/enter", get(crate::id0::enter))
        .route("/v1/folders", post(folders::create).get(folders::list))
        .route("/v1/folders/{id}", axum::routing::delete(folders::delete))
        .route(
            "/v1/folders/{id}/grants",
            get(folders::list_grants)
                .post(folders::add_grant)
                .delete(folders::remove_grant),
        )
        .route("/v1/members", get(members::list))
        .route(
            "/v1/documents",
            post(documents::create).get(documents::list),
        )
        .route(
            "/v1/documents/{id}",
            get(documents::read).delete(documents::delete),
        )
        .route(
            "/v1/documents/{id}/grants",
            get(documents::list_grants)
                .post(documents::add_grant)
                .delete(documents::remove_grant),
        )
        .route(
            "/v1/documents/{id}/versions",
            get(documents::list_versions).post(documents::new_version),
        )
        .route(
            "/v1/documents/{id}/versions/{version}",
            get(documents::read_version),
        )
        .route(
            "/v1/documents/{id}/versions/{version}/restore",
            post(documents::restore_version),
        )
        // The cross-app content surface: named renditions with lineage. `{*format}`
        // captures formats that contain `/` (e.g. `pdf/signed`).
        .route(
            "/v1/documents/{id}/renditions",
            get(renditions::list),
        )
        .route(
            "/v1/documents/{id}/renditions/{*format}",
            get(renditions::read).put(renditions::put),
        )
        .route(
            "/v1/documents/{id}/locks/{*format}",
            post(locks::acquire).delete(locks::release),
        )
        .nest_service("/app/i18n", ServeDir::new(&i18n_dir))
        .fallback(spa_fallback)
        // Runs inside the session layer (so `Session` is available): when id0 is
        // enabled, a valid id0 bearer token establishes the session.
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            crate::id0::bearer_auth,
        ))
        .layer(sessions)
        .with_state(state)
}


/// Inject the install's enabled-locales allowlist into the served index.html.
///
/// `SUITE_LOCALES` (comma-separated locale codes, operator-set env) emits a
/// `window.__SUITE_LOCALES__` global that the i18n runtime reads to restrict the
/// language picker to exactly the locales this install enables. Unset or empty =>
/// returned unchanged (the app offers every embedded locale). English is always
/// available regardless. Values are operator-set env, not user input.
/// Inject the central-serving locale index into the served index.html.
///
/// Central serving does not bake catalogs into the image: an init-container (the
/// 0-i18n catalog image) writes the enabled locales to the I18N_DIR volume, whose
/// `locales.json` ([{locale,name}]) we serve at <base>/i18n and also inject here as
/// `window.__SUITE_LOCALES_INDEX__` so the runtime can build the picker before any
/// catalog fetch. Absent (an embedded/standalone build) => returned unchanged and
/// the SPA uses its bundled index. The file is operator-provisioned, not user input.
fn inject_suite_locales_index(html: String, i18n_dir: &str) -> String {
    let Ok(raw) = std::fs::read_to_string(format!("{i18n_dir}/locales.json")) else {
        return html;
    };
    let raw = raw.trim();
    if raw.is_empty() || raw == "[]" {
        return html;
    }
    let snippet = format!("<script>window.__SUITE_LOCALES_INDEX__={raw};</script>");
    match html.rfind("</head>") {
        Some(i) => {
            let mut s = html;
            s.insert_str(i, &snippet);
            s
        }
        None => format!("{snippet}{html}"),
    }
}

fn inject_suite_locales(html: String) -> String {
    let Ok(raw) = std::env::var("SUITE_LOCALES") else {
        return html;
    };
    let locales: Vec<String> = raw
        .split(',')
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();
    if locales.is_empty() {
        return html;
    }
    let snippet = format!(
        "<script>window.__SUITE_LOCALES__={};</script>",
        serde_json::json!(locales)
    );
    match html.rfind("</head>") {
        Some(i) => {
            let mut s = html;
            s.insert_str(i, &snippet);
            s
        }
        None => format!("{snippet}{html}"),
    }
}
