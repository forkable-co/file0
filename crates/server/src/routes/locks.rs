//! `/v1/documents/{id}/locks/{format}` — advisory single-editor lease locks.
//!
//! A lock lets one editor hold the right to write a document's `(format)`
//! rendition while it edits it live, so a second editor (or a one-shot producer
//! like `doc.render`) does not overwrite the bytes under an open session. It is
//! advisory and scoped per `(document, format)`: writes to other formats, and to
//! unlocked formats, are unaffected — this is the primitive the suite's "deeper
//! edit-in-place" needs on top of the renditions' optimistic version guard.
//!
//! The lease auto-expires: a holder keeps it by re-acquiring (a heartbeat) before
//! [`LEASE_SECS`] elapses, and a crashed client's lock is ignored once it passes,
//! so a document is never left wedged. Acquiring needs `edit`, the same permission
//! a rendition write needs. Every query is tenant-scoped via `begin_tenant` (RLS).

use axum::Json;
use axum::extract::{Path, State};
use serde::Serialize;
use tower_sessions::Session;
use uuid::Uuid;

use crate::auth::require_user;
use crate::authz;
use crate::error::{AppError, Result};
use crate::routes::{AppState, require_perm};

/// Lease length in seconds. A holder refreshes by re-acquiring before this
/// elapses; once it passes, the lock is ignored and another editor may take over.
const LEASE_SECS: i64 = 60;

/// A held lock, as the service returns it to the holder.
#[derive(Serialize, utoipa::ToSchema)]
pub struct LockInfo {
    /// Opaque proof the caller holds this lock; echo it back to [`release`]. It
    /// rotates on every acquire, so a holder keeps the latest value.
    pub token: Uuid,
    /// The user holding the lock.
    pub holder_id: Uuid,
    /// When the lease expires if not refreshed (RFC3339). The holder should
    /// re-acquire well before this.
    pub expires_at: String,
    /// The lease length in seconds, so a client can pick a heartbeat interval.
    pub lease_secs: i64,
}

/// Acquire or refresh the edit lock on a document's `(format)` rendition (needs
/// `edit`). Taking a lock the caller already holds, or one whose lease has
/// expired, succeeds and (re)starts the lease; a lock another user holds live is
/// refused with `409`.
#[utoipa::path(post, path = "/v1/documents/{id}/locks/{format}", tag = "locks",
    responses((status = 200, body = LockInfo), (status = 403), (status = 404), (status = 409)))]
pub async fn acquire(
    State(st): State<AppState>,
    session: Session,
    Path((id, format)): Path<(Uuid, String)>,
) -> Result<Json<LockInfo>> {
    let user = require_user(&session).await?;
    require_perm(&st, &user, authz::DOCUMENT, id, authz::EDIT).await?;

    let mut tx = zero_tenant::begin_tenant(&st.pool, user.tenant_id).await?;
    // Upsert, but only take the row if it is ours or its lease is dead. If another
    // user holds it live the ON CONFLICT predicate is false, nothing is written and
    // RETURNING yields no row — we then report the live holder as a conflict.
    let taken: Option<(Uuid, Uuid, String)> = sqlx::query_as(
        "insert into document_locks (tenant_id, document_id, format, holder_id, expires_at)
         values ($1, $2, $3, $4, now() + make_interval(secs => $5))
         on conflict (tenant_id, document_id, format) do update
            set holder_id   = excluded.holder_id,
                token       = gen_random_uuid(),
                acquired_at = now(),
                expires_at  = excluded.expires_at
            where document_locks.holder_id = excluded.holder_id
               or document_locks.expires_at <= now()
         returning token, holder_id, to_char(expires_at, 'YYYY-MM-DD\"T\"HH24:MI:SSOF')",
    )
    .bind(user.tenant_id)
    .bind(id)
    .bind(&format)
    .bind(user.user_id)
    .bind(LEASE_SECS as f64)
    .fetch_optional(&mut *tx)
    .await?;
    tx.commit().await?;

    match taken {
        Some((token, holder_id, expires_at)) => Ok(Json(LockInfo {
            token,
            holder_id,
            expires_at,
            lease_secs: LEASE_SECS,
        })),
        None => Err(AppError::Conflict("document is being edited by another user")),
    }
}

/// Release the caller's edit lock on `(format)` (needs `edit`). Idempotent — a lock
/// that is not held, or is held by someone else, is left untouched and the call
/// still succeeds, so a client can always release on close without a race.
#[utoipa::path(delete, path = "/v1/documents/{id}/locks/{format}", tag = "locks",
    responses((status = 204), (status = 403)))]
pub async fn release(
    State(st): State<AppState>,
    session: Session,
    Path((id, format)): Path<(Uuid, String)>,
) -> Result<axum::http::StatusCode> {
    let user = require_user(&session).await?;
    require_perm(&st, &user, authz::DOCUMENT, id, authz::EDIT).await?;

    let mut tx = zero_tenant::begin_tenant(&st.pool, user.tenant_id).await?;
    sqlx::query(
        "delete from document_locks
         where document_id = $1 and format = $2 and holder_id = $3",
    )
    .bind(id)
    .bind(&format)
    .bind(user.user_id)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(axum::http::StatusCode::NO_CONTENT)
}

/// Guard a rendition write: refuse it when another user holds a live edit lock on
/// this `(document, format)`. No lock, an expired lock, or the caller's own lock →
/// writable (today's behaviour for unlocked renditions is unchanged).
pub(crate) async fn ensure_writable(
    st: &AppState,
    tenant_id: Uuid,
    document_id: Uuid,
    format: &str,
    user_id: Uuid,
) -> Result<()> {
    let mut tx = zero_tenant::begin_tenant(&st.pool, tenant_id).await?;
    let holder: Option<Uuid> = sqlx::query_scalar(
        "select holder_id from document_locks
         where document_id = $1 and format = $2 and expires_at > now()",
    )
    .bind(document_id)
    .bind(format)
    .fetch_optional(&mut *tx)
    .await?;
    tx.commit().await?;
    match holder {
        Some(h) if h != user_id => {
            Err(AppError::Conflict("document is being edited by another user"))
        }
        _ => Ok(()),
    }
}
