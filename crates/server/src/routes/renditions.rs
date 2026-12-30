//! `/v1/documents/{id}/renditions` — the cross-app content surface.
//!
//! A rendition is a named, format-tagged body of a document, with lineage (which
//! capability produced it, from which parent). file0 being the suite's document
//! *service* means other apps (pdf0, word0, grid0) read a document's source
//! rendition and write derived ones back **here, over HTTP**, instead of keeping
//! their own content store — so "the signed PDF of this contract" is a rendition of
//! one shared document, not a stray file in another app.
//!
//! Every call is gated by the same `zero-authz` ReBAC as the SPA: `view` to read a
//! rendition, `edit` to add or replace one. A suite caller authenticates with its
//! Keycloak bearer token (projected to a session by the id0 middleware); it is the
//! same authorization whether the caller is the file0 SPA or another app's service.

use axum::Json;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::http::header::CONTENT_TYPE;
use axum::response::IntoResponse;
use serde::Serialize;
use tower_sessions::Session;
use uuid::Uuid;
use zero_docstore::{Provenance, RenditionWrite};

use crate::auth::require_user;
use crate::authz;
use crate::error::{AppError, Result};
use crate::routes::{AppState, docstore_err, require_perm};

/// One rendition's metadata (no bytes), as the service returns it.
#[derive(Serialize, utoipa::ToSchema)]
pub struct RenditionInfo {
    /// The rendition's stable id — the handle a derived rendition points at as its
    /// `derived_from` parent.
    pub id: Uuid,
    /// The gateway format id (`original`, `pdf`, `pdf/signed`, …).
    pub format: String,
    /// Optimistic-concurrency version (per `(document, format)`).
    pub version: i64,
    pub byte_len: i64,
    /// The capability that produced this rendition, or `None` for a source.
    pub produced_by: Option<String>,
    /// The rendition this one was derived from, or `None` for a source.
    pub derived_from: Option<Uuid>,
    pub created_at: String,
}

fn header<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers.get(name).and_then(|v| v.to_str().ok())
}

/// Build the lineage for a written rendition from the request's provenance headers:
/// a producer + a parent means a derived rendition; anything else is a source.
fn provenance_from(produced_by: Option<&str>, derived_from: Option<Uuid>) -> Provenance {
    match (produced_by, derived_from) {
        (Some(cap), Some(parent)) if !cap.is_empty() => Provenance::derived(cap, parent),
        _ => Provenance::source(),
    }
}

/// List a document's renditions, source before derivations (needs `view`).
#[utoipa::path(get, path = "/v1/documents/{id}/renditions", tag = "renditions",
    responses((status = 200, body = [RenditionInfo]), (status = 403), (status = 404)))]
pub async fn list(
    State(st): State<AppState>,
    session: Session,
    Path(id): Path<Uuid>,
) -> Result<Json<Vec<RenditionInfo>>> {
    let user = require_user(&session).await?;
    require_perm(&st, &user, authz::DOCUMENT, id, authz::VIEW).await?;
    let rends = st
        .docstore
        .list_renditions(user.tenant_id, id)
        .await
        .map_err(docstore_err)?;
    Ok(Json(
        rends
            .into_iter()
            .map(|r| RenditionInfo {
                id: r.id,
                format: r.format,
                version: r.version,
                byte_len: r.byte_len,
                produced_by: r.provenance.produced_by,
                derived_from: r.provenance.derived_from,
                created_at: r.created_at,
            })
            .collect(),
    ))
}

/// Read a rendition's bytes (needs `view`). `format` may contain `/`, so a
/// `pdf/signed` rendition is addressable (the route captures the rest of the path).
#[utoipa::path(get, path = "/v1/documents/{id}/renditions/{format}", tag = "renditions",
    responses((status = 200, description = "The rendition bytes"), (status = 403), (status = 404)))]
pub async fn read(
    State(st): State<AppState>,
    session: Session,
    Path((id, format)): Path<(Uuid, String)>,
) -> Result<impl IntoResponse> {
    let user = require_user(&session).await?;
    require_perm(&st, &user, authz::DOCUMENT, id, authz::VIEW).await?;
    let body = st
        .docstore
        .read_rendition(user.tenant_id, id, &format)
        .await
        .map_err(docstore_err)?
        .ok_or(AppError::NotFound)?;
    let content_type = body
        .rendition
        .meta
        .get("content_type")
        .and_then(|v| v.as_str())
        .unwrap_or("application/octet-stream")
        .to_string();
    Ok(([(CONTENT_TYPE, content_type)], body.bytes))
}

/// Create or replace the `(document, format)` rendition (needs `edit`). The body is
/// the raw bytes; `x-produced-by` (a capability name) + `x-derived-from` (the source
/// rendition's uuid) record lineage, and `x-content-type` is stored in the
/// rendition `meta`. Optimistic: the current version is read and the next written;
/// a lost race is a `409`.
#[utoipa::path(put, path = "/v1/documents/{id}/renditions/{format}", tag = "renditions",
    responses((status = 200, body = RenditionInfo), (status = 400), (status = 403), (status = 404), (status = 409)))]
pub async fn put(
    State(st): State<AppState>,
    session: Session,
    Path((id, format)): Path<(Uuid, String)>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<RenditionInfo>> {
    let user = require_user(&session).await?;
    require_perm(&st, &user, authz::DOCUMENT, id, authz::EDIT).await?;
    // Don't overwrite a rendition another editor holds a live lock on (an unlocked
    // or self-held rendition is unaffected — see `routes::locks`).
    crate::routes::locks::ensure_writable(&st, user.tenant_id, id, &format, user.user_id).await?;
    if body.is_empty() {
        return Err(AppError::BadRequest("empty body"));
    }
    let derived_from = match header(&headers, "x-derived-from") {
        Some(s) => Some(s.parse::<Uuid>().map_err(|_| {
            AppError::BadRequest("x-derived-from must be a rendition uuid")
        })?),
        None => None,
    };
    let provenance = provenance_from(header(&headers, "x-produced-by"), derived_from);
    let content_type = header(&headers, "x-content-type")
        .unwrap_or("application/octet-stream")
        .to_string();
    let meta = serde_json::json!({ "content_type": content_type });

    // Create (expected 0) if the rendition is new, else write the next version.
    let expected = st
        .docstore
        .head_rendition(user.tenant_id, id, &format)
        .await
        .map_err(docstore_err)?
        .map(|r| r.version)
        .unwrap_or(0);
    let written = st
        .docstore
        .put_rendition(
            user.tenant_id,
            id,
            RenditionWrite {
                format: &format,
                bytes: &body,
                provenance: &provenance,
                meta: &meta,
                actor: Some(user.user_id),
                retain: true,
            },
            expected,
        )
        .await
        .map_err(docstore_err)?;
    match written {
        zero_docstore::Written::Ok(_) => {}
        zero_docstore::Written::Conflict => {
            return Err(AppError::Conflict("the rendition changed; reload and retry"));
        }
    }
    let head = st
        .docstore
        .head_rendition(user.tenant_id, id, &format)
        .await
        .map_err(docstore_err)?
        .ok_or(AppError::NotFound)?;
    Ok(Json(RenditionInfo {
        id: head.id,
        format: head.format,
        version: head.version,
        byte_len: head.byte_len,
        produced_by: head.provenance.produced_by,
        derived_from: head.provenance.derived_from,
        created_at: head.created_at,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn producer_plus_parent_is_derived_lineage() {
        let parent = Uuid::new_v4();
        let p = provenance_from(Some("doc.render"), Some(parent));
        assert_eq!(p.produced_by.as_deref(), Some("doc.render"));
        assert_eq!(p.derived_from, Some(parent));
    }

    #[test]
    fn missing_producer_or_parent_is_a_source() {
        let parent = Uuid::new_v4();
        assert!(provenance_from(None, Some(parent)).produced_by.is_none());
        assert!(provenance_from(Some("doc.render"), None).derived_from.is_none());
        assert!(provenance_from(Some(""), Some(parent)).produced_by.is_none());
        assert!(provenance_from(None, None).produced_by.is_none());
    }
}
