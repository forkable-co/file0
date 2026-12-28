//! Password authentication + session-backed current user.
//!
//! The primitives (argon2 hashing, the constant-time login verify, per-account
//! lockout, session read/write) come from `zero-auth`, so file0 gets the same login
//! hardening as every 0-suite app. Only the handlers — which touch app tables
//! (`tenants`, `users`, `memberships`) — live here, because that is policy.

use axum::Json;
use axum::extract::State;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::Row;
use tower_sessions::Session;
use uuid::Uuid;
use zero_auth::lockout::{self, CheckError};
use zero_auth::{CurrentUser, verify_credential};

use crate::error::AppError;
use crate::routes::AppState;

const K_UID: &str = "uid";
const K_TID: &str = "tid";

pub(crate) async fn set_session(session: &Session, user: CurrentUser) -> Result<(), AppError> {
    let err = || AppError::Internal(anyhow::anyhow!("session write failed"));
    session
        .insert(K_UID, user.user_id)
        .await
        .map_err(|_| err())?;
    session
        .insert(K_TID, user.tenant_id)
        .await
        .map_err(|_| err())?;
    Ok(())
}

/// Require an authenticated caller from the session.
pub async fn require_user(session: &Session) -> Result<CurrentUser, AppError> {
    let user_id: Option<Uuid> = session.get(K_UID).await.unwrap_or(None);
    let tenant_id: Option<Uuid> = session.get(K_TID).await.unwrap_or(None);
    match (user_id, tenant_id) {
        (Some(user_id), Some(tenant_id)) => Ok(CurrentUser { user_id, tenant_id }),
        _ => Err(AppError::Unauthorized),
    }
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct AuthResponse {
    pub user_id: Uuid,
    pub tenant_id: Uuid,
}

#[derive(Deserialize, utoipa::ToSchema)]
pub struct SignupReq {
    pub email: String,
    pub display_name: String,
    /// Plaintext password; at least 8 characters.
    pub password: String,
    pub org_name: String,
}

/// Create the first user of a new org, make them a member, and log them in.
#[utoipa::path(
    post, path = "/v1/auth/signup", tag = "auth",
    request_body = SignupReq,
    responses(
        (status = 200, description = "Org + first user created; session started", body = AuthResponse),
        (status = 400, description = "Invalid input (e.g. password too short)"),
        (status = 409, description = "Email already registered"),
    ),
)]
pub async fn signup(
    State(state): State<AppState>,
    session: Session,
    Json(req): Json<SignupReq>,
) -> Result<Json<AuthResponse>, AppError> {
    if req.password.len() < 8 {
        return Err(AppError::BadRequest("password too short (min 8)"));
    }
    let email = req.email.trim().to_lowercase();
    if email.is_empty() {
        return Err(AppError::BadRequest("email required"));
    }
    let password_hash = zero_auth::hash_password(&req.password)
        .map_err(|_| AppError::Internal(anyhow::anyhow!("password hashing failed")))?;

    // Org (tenant) and user live outside tenant RLS.
    let tenant_id: Uuid =
        sqlx::query_scalar("insert into tenants (slug, name) values ($1, $2) returning id")
            .bind(org_slug(&req.org_name))
            .bind(&req.org_name)
            .fetch_one(&state.pool)
            .await?;

    let user_id: Uuid = match sqlx::query_scalar(
        "insert into users (email, display_name, password_hash) values ($1, $2, $3) returning id",
    )
    .bind(&email)
    .bind(&req.display_name)
    .bind(&password_hash)
    .fetch_one(&state.pool)
    .await
    {
        Ok(id) => id,
        Err(e) if is_unique_violation(&e) => {
            return Err(AppError::Conflict("email already registered"));
        }
        Err(e) => return Err(e.into()),
    };

    let mut tx = zero_tenant::begin_tenant(&state.pool, tenant_id).await?;
    sqlx::query("insert into memberships (tenant_id, user_id, role) values ($1, $2, 'admin')")
        .bind(tenant_id)
        .bind(user_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;

    set_session(&session, CurrentUser { user_id, tenant_id }).await?;
    Ok(Json(AuthResponse { user_id, tenant_id }))
}

#[derive(Deserialize, utoipa::ToSchema)]
pub struct LoginReq {
    pub email: String,
    pub password: String,
}

/// Log in with email + password. Hardened per the auth standard: per-account
/// lockout, a constant-time verify that spends argon2 time even for an unknown
/// account, and an identical `401` for "no such user" and "wrong password".
#[utoipa::path(
    post, path = "/v1/auth/login", tag = "auth",
    request_body = LoginReq,
    responses(
        (status = 200, description = "Logged in; session started", body = AuthResponse),
        (status = 401, description = "Unknown account or wrong password (indistinguishable)"),
        (status = 429, description = "Account temporarily locked out"),
    ),
)]
pub async fn login(
    State(state): State<AppState>,
    session: Session,
    Json(req): Json<LoginReq>,
) -> Result<Json<AuthResponse>, AppError> {
    let email = req.email.trim().to_lowercase();

    lockout::check(&state.pool, &email)
        .await
        .map_err(|e| match e {
            CheckError::Locked(l) => AppError::TooManyRequests(Some(l.retry_after.as_secs())),
            CheckError::Db(e) => AppError::Db(e),
        })?;

    let row = sqlx::query("select id, password_hash from users where email = $1")
        .bind(&email)
        .fetch_optional(&state.pool)
        .await?;
    let stored: Option<String> = row.as_ref().and_then(|r| r.get("password_hash"));
    let ok = verify_credential(&req.password, stored.as_deref());

    if !ok {
        lockout::record_failure(&state.pool, &email, lockout::Policy::default()).await?;
        return Err(AppError::Unauthorized);
    }
    let user_id: Uuid = row.map(|r| r.get("id")).ok_or(AppError::Unauthorized)?;
    lockout::clear(&state.pool, &email).await?;

    // Discover the user's tenant before any tenant context exists; the memberships
    // policy exposes a user's own rows via app.user_id (set by begin_as_user).
    let mut tx = zero_tenant::begin_as_user(&state.pool, user_id).await?;
    let tenant_id: Option<Uuid> = sqlx::query_scalar(
        "select tenant_id from memberships where user_id = $1 order by created_at limit 1",
    )
    .bind(user_id)
    .fetch_optional(&mut *tx)
    .await?;
    tx.commit().await?;
    let tenant_id = tenant_id.ok_or(AppError::Forbidden)?;

    set_session(&session, CurrentUser { user_id, tenant_id }).await?;
    Ok(Json(AuthResponse { user_id, tenant_id }))
}

#[utoipa::path(
    get, path = "/v1/auth/me", tag = "auth",
    responses(
        (status = 200, description = "The current session's identity", body = AuthResponse),
        (status = 401, description = "No active session"),
    ),
)]
pub async fn me(session: Session) -> Result<Json<AuthResponse>, AppError> {
    let u = require_user(&session).await?;
    Ok(Json(AuthResponse {
        user_id: u.user_id,
        tenant_id: u.tenant_id,
    }))
}

#[utoipa::path(
    post, path = "/v1/auth/logout", tag = "auth",
    responses((status = 200, description = "Session cleared")),
)]
pub async fn logout(session: Session) -> Result<Json<Value>, AppError> {
    session
        .flush()
        .await
        .map_err(|_| AppError::Internal(anyhow::anyhow!("session flush failed")))?;
    Ok(Json(json!({ "ok": true })))
}

/// A URL-safe slug from an org name, with a short random suffix so two orgs with
/// the same name don't collide on the unique `tenants.slug`.
fn org_slug(name: &str) -> String {
    let mut base: String = name
        .trim()
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    while base.contains("--") {
        base = base.replace("--", "-");
    }
    let base = base.trim_matches('-');
    let base = if base.is_empty() { "org" } else { base };
    let suffix: String = Uuid::new_v4()
        .simple()
        .to_string()
        .chars()
        .take(6)
        .collect();
    format!("{base}-{suffix}")
}

fn is_unique_violation(e: &sqlx::Error) -> bool {
    e.as_database_error()
        .map(|d| d.is_unique_violation())
        .unwrap_or(false)
}
