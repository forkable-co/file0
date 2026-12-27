//! `/v1/folders` — the folder tree. A folder is a `zero-authz` object; creating
//! one makes the caller its `owner`, and nesting it records a `parent` edge so it
//! inherits the parent's grants. Listing is filtered to folders the caller can
//! `view`.

use axum::Json;
use axum::extract::{Path, Query, State};
use serde::{Deserialize, Serialize};
use tower_sessions::Session;
use uuid::Uuid;
use zero_authz::ObjectRef;

use crate::auth::require_user;
use crate::authz;
use crate::error::{AppError, Result};
use crate::routes::documents::{GrantOut, GrantReq};
use crate::routes::{AppState, docstore_err, engine_for_request, require_perm};

#[derive(Deserialize, utoipa::ToSchema)]
pub struct CreateFolderReq {
    pub name: String,
    /// Parent folder, or omitted for the root.
    pub parent: Option<Uuid>,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct FolderOut {
    pub id: Uuid,
    pub name: String,
    pub parent: Option<Uuid>,
    pub created_at: String,
}

fn out(f: zero_docstore::Folder) -> FolderOut {
    FolderOut {
        id: f.id,
        name: f.name,
        parent: f.parent,
        created_at: f.created_at,
    }
}

/// Create a folder (optionally under a parent you can edit). Caller becomes owner.
#[utoipa::path(post, path = "/v1/folders", tag = "folders", request_body = CreateFolderReq,
    responses((status = 200, body = FolderOut), (status = 401), (status = 403)))]
pub async fn create(
    State(st): State<AppState>,
    session: Session,
    Json(req): Json<CreateFolderReq>,
) -> Result<Json<FolderOut>> {
    let user = require_user(&session).await?;
    let name = req.name.trim();
    if name.is_empty() {
        return Err(AppError::BadRequest("folder name required"));
    }
    if let Some(parent) = req.parent {
        require_perm(&st, &user, authz::FOLDER, parent, authz::EDIT).await?;
    }

    let id = {
        let mut tx = zero_tenant::begin_tenant(&st.pool, user.tenant_id).await?;
        let id = st
            .docstore
            .create_folder_in(&mut tx, user.tenant_id, req.parent, name)
            .await
            .map_err(docstore_err)?;
        authz::grant_user(
            &mut tx,
            user.tenant_id,
            authz::FOLDER,
            id,
            "owner",
            user.user_id,
        )
        .await?;
        if let Some(parent) = req.parent {
            authz::set_parent(&mut tx, user.tenant_id, authz::FOLDER, id, parent).await?;
        }
        tx.commit().await?;
        id
    };
    st.authz.invalidate(user.tenant_id);

    let folder = st
        .docstore
        .folder(user.tenant_id, id)
        .await
        .map_err(docstore_err)?
        .ok_or(AppError::Internal(anyhow::anyhow!("folder vanished")))?;
    Ok(Json(out(folder)))
}

#[derive(Deserialize)]
pub struct ListQuery {
    /// List the folders directly under this parent, or the root when omitted.
    pub parent: Option<Uuid>,
}

/// List folders under `parent` (or the root) that the caller may view.
#[utoipa::path(get, path = "/v1/folders", tag = "folders",
    responses((status = 200, body = [FolderOut]), (status = 401)))]
pub async fn list(
    State(st): State<AppState>,
    session: Session,
    Query(q): Query<ListQuery>,
) -> Result<Json<Vec<FolderOut>>> {
    let user = require_user(&session).await?;
    let folders = st
        .docstore
        .list_folders(user.tenant_id, q.parent)
        .await
        .map_err(docstore_err)?;
    let engine = engine_for_request(&st, user.tenant_id).await?;
    let visible = folders
        .into_iter()
        .filter(|f| {
            engine.check(
                user.tenant_id,
                user.user_id,
                authz::VIEW,
                &ObjectRef::new(authz::FOLDER, f.id),
            )
        })
        .map(out)
        .collect();
    Ok(Json(visible))
}

/// Delete a folder (needs `manage`). Its contents reparent to the root.
#[utoipa::path(delete, path = "/v1/folders/{id}", tag = "folders",
    responses((status = 200), (status = 403), (status = 404)))]
pub async fn delete(
    State(st): State<AppState>,
    session: Session,
    Path(id): Path<Uuid>,
) -> Result<axum::http::StatusCode> {
    let user = require_user(&session).await?;
    require_perm(&st, &user, authz::FOLDER, id, authz::MANAGE).await?;
    let deleted = st
        .docstore
        .delete_folder(user.tenant_id, id)
        .await
        .map_err(docstore_err)?;
    st.authz.invalidate(user.tenant_id);
    if deleted {
        Ok(axum::http::StatusCode::NO_CONTENT)
    } else {
        Err(AppError::NotFound)
    }
}

/// Who has a direct grant on a folder (needs `manage`).
#[utoipa::path(get, path = "/v1/folders/{id}/grants", tag = "folders",
    responses((status = 200, body = [GrantOut]), (status = 403)))]
pub async fn list_grants(
    State(st): State<AppState>,
    session: Session,
    Path(id): Path<Uuid>,
) -> Result<Json<Vec<GrantOut>>> {
    let user = require_user(&session).await?;
    require_perm(&st, &user, authz::FOLDER, id, authz::MANAGE).await?;
    let mut tx = zero_tenant::begin_tenant(&st.pool, user.tenant_id).await?;
    let grants = authz::list_user_grants(&mut tx, authz::FOLDER, id).await?;
    tx.commit().await?;
    Ok(Json(
        grants
            .into_iter()
            .map(|(user_id, relation)| GrantOut { user_id, relation })
            .collect(),
    ))
}

/// Share a folder with a user at a relation (needs `manage`). Everything under the
/// folder inherits the grant.
#[utoipa::path(post, path = "/v1/folders/{id}/grants", tag = "folders", request_body = GrantReq,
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
    require_perm(&st, &user, authz::FOLDER, id, authz::MANAGE).await?;
    let mut tx = zero_tenant::begin_tenant(&st.pool, user.tenant_id).await?;
    authz::grant_user(
        &mut tx,
        user.tenant_id,
        authz::FOLDER,
        id,
        &req.relation,
        req.user_id,
    )
    .await?;
    tx.commit().await?;
    st.authz.invalidate(user.tenant_id);
    Ok(axum::http::StatusCode::NO_CONTENT)
}

/// Revoke a user's relation on a folder (needs `manage`).
#[utoipa::path(delete, path = "/v1/folders/{id}/grants", tag = "folders", request_body = GrantReq,
    responses((status = 204), (status = 403)))]
pub async fn remove_grant(
    State(st): State<AppState>,
    session: Session,
    Path(id): Path<Uuid>,
    Json(req): Json<GrantReq>,
) -> Result<axum::http::StatusCode> {
    let user = require_user(&session).await?;
    require_perm(&st, &user, authz::FOLDER, id, authz::MANAGE).await?;
    let mut tx = zero_tenant::begin_tenant(&st.pool, user.tenant_id).await?;
    authz::revoke_user(&mut tx, authz::FOLDER, id, &req.relation, req.user_id).await?;
    tx.commit().await?;
    st.authz.invalidate(user.tenant_id);
    Ok(axum::http::StatusCode::NO_CONTENT)
}
