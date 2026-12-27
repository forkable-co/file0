//! `/v1/documents` — files in the store. A document is a `zero-authz` object with
//! one `original` rendition (its bytes); its filename and content-type live in the
//! rendition `meta`. Creating a document makes the caller its `owner`; placing it
//! in a folder records a `parent` edge so it inherits the folder's grants. Reads,
//! writes and shares are gated by the authorizer.

use axum::Json;
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::http::header::{CONTENT_DISPOSITION, CONTENT_TYPE};
use axum::response::IntoResponse;
use serde::{Deserialize, Serialize};
use tower_sessions::Session;
use uuid::Uuid;
use zero_authz::ObjectRef;
use zero_docstore::{Provenance, RenditionWrite};

use crate::auth::require_user;
use crate::authz;
use crate::error::{AppError, Result};
use crate::routes::{AppState, docstore_err, engine_for_request, require_perm};

/// The single rendition every file0 document holds: its uploaded bytes.
const ORIGINAL: &str = "original";

#[derive(Serialize, utoipa::ToSchema)]
pub struct DocumentOut {
    pub id: Uuid,
    pub title: String,
    pub created_at: String,
}

#[derive(Deserialize)]
pub struct CreateQuery {
    /// Place the new document in this folder (which the caller must be able to
    /// edit); omitted → the root.
    pub folder: Option<Uuid>,
}

fn header<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers.get(name).and_then(|v| v.to_str().ok())
}

/// Upload a document. The body is the raw bytes; `x-filename` names it and
/// `x-content-type` gives its type (defaults applied otherwise). `?folder=` places
/// it. Caller becomes the owner.
#[utoipa::path(post, path = "/v1/documents", tag = "documents",
    responses((status = 200, body = DocumentOut), (status = 400), (status = 401), (status = 403)))]
pub async fn create(
    State(st): State<AppState>,
    session: Session,
    Query(q): Query<CreateQuery>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<DocumentOut>> {
    let user = require_user(&session).await?;
    if body.is_empty() {
        return Err(AppError::BadRequest("empty body"));
    }
    let title = header(&headers, "x-filename")
        .map(str::to_string)
        .unwrap_or_else(|| "Untitled".to_string());
    let content_type = header(&headers, "x-content-type")
        .unwrap_or("application/octet-stream")
        .to_string();

    if let Some(folder) = q.folder {
        require_perm(&st, &user, authz::FOLDER, folder, authz::EDIT).await?;
    }

    let meta = serde_json::json!({ "filename": title, "content_type": content_type });
    let id = {
        let mut tx = zero_tenant::begin_tenant(&st.pool, user.tenant_id).await?;
        let id = st
            .docstore
            .create_document_in(&mut tx, user.tenant_id, &title)
            .await
            .map_err(docstore_err)?;
        if let Some(folder) = q.folder {
            sqlx::query("update documents set folder_id = $1 where id = $2")
                .bind(folder)
                .bind(id)
                .execute(&mut *tx)
                .await?;
            authz::set_parent(&mut tx, user.tenant_id, authz::DOCUMENT, id, folder).await?;
        }
        st.docstore
            .insert_rendition_in(
                &mut tx,
                user.tenant_id,
                id,
                RenditionWrite {
                    format: ORIGINAL,
                    bytes: &body,
                    provenance: &Provenance::source(),
                    meta: &meta,
                    actor: Some(user.user_id),
                    retain: true,
                },
            )
            .await
            .map_err(docstore_err)?;
        authz::grant_user(
            &mut tx,
            user.tenant_id,
            authz::DOCUMENT,
            id,
            "owner",
            user.user_id,
        )
        .await?;
        tx.commit().await?;
        id
    };
    st.authz.invalidate(user.tenant_id);

    let doc = st
        .docstore
        .document(user.tenant_id, id)
        .await
        .map_err(docstore_err)?
        .ok_or(AppError::Internal(anyhow::anyhow!("document vanished")))?;
    Ok(Json(DocumentOut {
        id: doc.id,
        title: doc.title,
        created_at: doc.created_at,
    }))
}

#[derive(Deserialize)]
pub struct ListQuery {
    /// List documents directly in this folder, or the root when omitted.
    pub folder: Option<Uuid>,
}

/// List documents in `folder` (or the root) that the caller may view.
#[utoipa::path(get, path = "/v1/documents", tag = "documents",
    responses((status = 200, body = [DocumentOut]), (status = 401)))]
pub async fn list(
    State(st): State<AppState>,
    session: Session,
    Query(q): Query<ListQuery>,
) -> Result<Json<Vec<DocumentOut>>> {
    let user = require_user(&session).await?;
    let docs = st
        .docstore
        .list_documents_in_folder(user.tenant_id, q.folder)
        .await
        .map_err(docstore_err)?;
    let engine = engine_for_request(&st, user.tenant_id).await?;
    let visible = docs
        .into_iter()
        .filter(|d| {
            engine.check(
                user.tenant_id,
                user.user_id,
                authz::VIEW,
                &ObjectRef::new(authz::DOCUMENT, d.id),
            )
        })
        .map(|d| DocumentOut {
            id: d.id,
            title: d.title,
            created_at: d.created_at,
        })
        .collect();
    Ok(Json(visible))
}

/// Download a document's bytes (needs `view`).
#[utoipa::path(get, path = "/v1/documents/{id}", tag = "documents",
    responses((status = 200, description = "The file bytes"), (status = 403), (status = 404)))]
pub async fn read(
    State(st): State<AppState>,
    session: Session,
    Path(id): Path<Uuid>,
) -> Result<impl IntoResponse> {
    let user = require_user(&session).await?;
    require_perm(&st, &user, authz::DOCUMENT, id, authz::VIEW).await?;
    let body = st
        .docstore
        .read_rendition(user.tenant_id, id, ORIGINAL)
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
    let filename = body
        .rendition
        .meta
        .get("filename")
        .and_then(|v| v.as_str())
        .unwrap_or("download")
        .to_string();
    let headers = [
        (CONTENT_TYPE, content_type),
        (
            CONTENT_DISPOSITION,
            format!("attachment; filename=\"{}\"", filename.replace('"', "")),
        ),
    ];
    Ok((headers, body.bytes))
}

/// Delete a document (needs `manage`); its renditions and bytes go with it.
#[utoipa::path(delete, path = "/v1/documents/{id}", tag = "documents",
    responses((status = 204), (status = 403), (status = 404)))]
pub async fn delete(
    State(st): State<AppState>,
    session: Session,
    Path(id): Path<Uuid>,
) -> Result<axum::http::StatusCode> {
    let user = require_user(&session).await?;
    require_perm(&st, &user, authz::DOCUMENT, id, authz::MANAGE).await?;
    let deleted = st
        .docstore
        .delete_document(user.tenant_id, id)
        .await
        .map_err(docstore_err)?;
    st.authz.invalidate(user.tenant_id);
    if deleted {
        Ok(axum::http::StatusCode::NO_CONTENT)
    } else {
        Err(AppError::NotFound)
    }
}

#[derive(Deserialize, utoipa::ToSchema)]
pub struct GrantReq {
    pub user_id: Uuid,
    /// One of `viewer`, `editor`, `owner`.
    pub relation: String,
}

#[derive(serde::Serialize, utoipa::ToSchema)]
pub struct GrantOut {
    pub user_id: Uuid,
    pub relation: String,
}

/// Who has a direct grant on a document (needs `manage`) — the "who has access"
/// view. Inherited access (via a folder) is not listed here.
#[utoipa::path(get, path = "/v1/documents/{id}/grants", tag = "documents",
    responses((status = 200, body = [GrantOut]), (status = 403)))]
pub async fn list_grants(
    State(st): State<AppState>,
    session: Session,
    Path(id): Path<Uuid>,
) -> Result<Json<Vec<GrantOut>>> {
    let user = require_user(&session).await?;
    require_perm(&st, &user, authz::DOCUMENT, id, authz::MANAGE).await?;
    let mut tx = zero_tenant::begin_tenant(&st.pool, user.tenant_id).await?;
    let grants = authz::list_user_grants(&mut tx, authz::DOCUMENT, id).await?;
    tx.commit().await?;
    Ok(Json(
        grants
            .into_iter()
            .map(|(user_id, relation)| GrantOut { user_id, relation })
            .collect(),
    ))
}

/// Share a document with a user at a relation (needs `manage`).
#[utoipa::path(post, path = "/v1/documents/{id}/grants", tag = "documents", request_body = GrantReq,
    responses((status = 204), (status = 400), (status = 403)))]
pub async fn add_grant(
    State(st): State<AppState>,
    session: Session,
    Path(id): Path<Uuid>,
    Json(req): Json<GrantReq>,
) -> Result<axum::http::StatusCode> {
    let user = require_user(&session).await?;
    if !authz::GRANTABLE.contains(&req.relation.as_str()) {
        return Err(AppError::BadRequest("unknown relation"));
    }
    require_perm(&st, &user, authz::DOCUMENT, id, authz::MANAGE).await?;
    let mut tx = zero_tenant::begin_tenant(&st.pool, user.tenant_id).await?;
    authz::grant_user(
        &mut tx,
        user.tenant_id,
        authz::DOCUMENT,
        id,
        &req.relation,
        req.user_id,
    )
    .await?;
    tx.commit().await?;
    st.authz.invalidate(user.tenant_id);
    Ok(axum::http::StatusCode::NO_CONTENT)
}

/// Revoke a user's relation on a document (needs `manage`).
#[utoipa::path(delete, path = "/v1/documents/{id}/grants", tag = "documents", request_body = GrantReq,
    responses((status = 204), (status = 403)))]
pub async fn remove_grant(
    State(st): State<AppState>,
    session: Session,
    Path(id): Path<Uuid>,
    Json(req): Json<GrantReq>,
) -> Result<axum::http::StatusCode> {
    let user = require_user(&session).await?;
    require_perm(&st, &user, authz::DOCUMENT, id, authz::MANAGE).await?;
    let mut tx = zero_tenant::begin_tenant(&st.pool, user.tenant_id).await?;
    authz::revoke_user(&mut tx, authz::DOCUMENT, id, &req.relation, req.user_id).await?;
    tx.commit().await?;
    st.authz.invalidate(user.tenant_id);
    Ok(axum::http::StatusCode::NO_CONTENT)
}

#[derive(serde::Serialize, utoipa::ToSchema)]
pub struct VersionOut {
    pub version: i64,
    pub byte_len: i64,
    /// The user who wrote this version, if recorded.
    pub actor: Option<Uuid>,
    pub created_at: String,
}

#[derive(serde::Serialize, utoipa::ToSchema)]
pub struct NewVersion {
    pub version: i64,
}

/// The kept version history of a document, newest first (needs `view`).
#[utoipa::path(get, path = "/v1/documents/{id}/versions", tag = "documents",
    responses((status = 200, body = [VersionOut]), (status = 403)))]
pub async fn list_versions(
    State(st): State<AppState>,
    session: Session,
    Path(id): Path<Uuid>,
) -> Result<Json<Vec<VersionOut>>> {
    let user = require_user(&session).await?;
    require_perm(&st, &user, authz::DOCUMENT, id, authz::VIEW).await?;
    let versions = st
        .docstore
        .list_versions(user.tenant_id, id, ORIGINAL)
        .await
        .map_err(docstore_err)?;
    Ok(Json(
        versions
            .into_iter()
            .map(|v| VersionOut {
                version: v.version,
                byte_len: v.byte_len,
                actor: v.actor,
                created_at: v.created_at,
            })
            .collect(),
    ))
}

/// Download the bytes of a specific kept version (needs `view`).
#[utoipa::path(get, path = "/v1/documents/{id}/versions/{version}", tag = "documents",
    responses((status = 200, description = "The version's bytes"), (status = 403), (status = 404)))]
pub async fn read_version(
    State(st): State<AppState>,
    session: Session,
    Path((id, version)): Path<(Uuid, i64)>,
) -> Result<impl IntoResponse> {
    let user = require_user(&session).await?;
    require_perm(&st, &user, authz::DOCUMENT, id, authz::VIEW).await?;
    let bytes = st
        .docstore
        .read_version(user.tenant_id, id, ORIGINAL, version)
        .await
        .map_err(docstore_err)?
        .ok_or(AppError::NotFound)?;
    let headers = [
        (CONTENT_TYPE, "application/octet-stream".to_string()),
        (
            CONTENT_DISPOSITION,
            format!("attachment; filename=\"version-{version}\""),
        ),
    ];
    Ok((headers, bytes))
}

/// Upload a new version of a document, replacing the current bytes and keeping the
/// previous as history (needs `edit`). Body/headers as for create.
#[utoipa::path(post, path = "/v1/documents/{id}/versions", tag = "documents",
    responses((status = 200, body = NewVersion), (status = 403), (status = 404), (status = 409)))]
pub async fn new_version(
    State(st): State<AppState>,
    session: Session,
    Path(id): Path<Uuid>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<NewVersion>> {
    let user = require_user(&session).await?;
    require_perm(&st, &user, authz::DOCUMENT, id, authz::EDIT).await?;
    if body.is_empty() {
        return Err(AppError::BadRequest("empty body"));
    }
    let current = st
        .docstore
        .head_rendition(user.tenant_id, id, ORIGINAL)
        .await
        .map_err(docstore_err)?
        .ok_or(AppError::NotFound)?;
    let filename = header(&headers, "x-filename")
        .unwrap_or("Untitled")
        .to_string();
    let content_type = header(&headers, "x-content-type")
        .unwrap_or("application/octet-stream")
        .to_string();
    let meta = serde_json::json!({ "filename": filename, "content_type": content_type });
    let version = write_version(&st, &user, id, &body, &meta, current.version).await?;
    Ok(Json(NewVersion { version }))
}

/// Restore a past version as a new current version (needs `edit`).
#[utoipa::path(post, path = "/v1/documents/{id}/versions/{version}/restore", tag = "documents",
    responses((status = 200, body = NewVersion), (status = 403), (status = 404), (status = 409)))]
pub async fn restore_version(
    State(st): State<AppState>,
    session: Session,
    Path((id, version)): Path<(Uuid, i64)>,
) -> Result<Json<NewVersion>> {
    let user = require_user(&session).await?;
    require_perm(&st, &user, authz::DOCUMENT, id, authz::EDIT).await?;
    let bytes = st
        .docstore
        .read_version(user.tenant_id, id, ORIGINAL, version)
        .await
        .map_err(docstore_err)?
        .ok_or(AppError::NotFound)?;
    let current = st
        .docstore
        .head_rendition(user.tenant_id, id, ORIGINAL)
        .await
        .map_err(docstore_err)?
        .ok_or(AppError::NotFound)?;
    let meta = serde_json::json!({ "restored_from": version });
    let new = write_version(&st, &user, id, &bytes, &meta, current.version).await?;
    Ok(Json(NewVersion { version: new }))
}

/// Write a new retained version of a document's `original` rendition, attributing
/// it to `user`; maps an optimistic-concurrency conflict to 409.
async fn write_version(
    st: &AppState,
    user: &zero_auth::CurrentUser,
    id: Uuid,
    bytes: &[u8],
    meta: &serde_json::Value,
    expected: i64,
) -> Result<i64> {
    let written = st
        .docstore
        .put_rendition(
            user.tenant_id,
            id,
            RenditionWrite {
                format: ORIGINAL,
                bytes,
                provenance: &Provenance::source(),
                meta,
                actor: Some(user.user_id),
                retain: true,
            },
            expected,
        )
        .await
        .map_err(docstore_err)?;
    match written {
        zero_docstore::Written::Ok(v) => Ok(v),
        zero_docstore::Written::Conflict => {
            Err(AppError::Conflict("the document changed; reload and retry"))
        }
    }
}
