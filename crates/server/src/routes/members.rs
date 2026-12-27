//! `/v1/members` — the people in the caller's organisation, so a sharing UI can
//! offer who to share with. RLS scopes `memberships` to the tenant; the join to
//! the (global) `users` table therefore returns only this org's members.

use axum::Json;
use axum::extract::State;
use serde::Serialize;
use sqlx::Row;
use tower_sessions::Session;
use uuid::Uuid;

use crate::auth::require_user;
use crate::error::Result;
use crate::routes::AppState;

#[derive(Serialize, utoipa::ToSchema)]
pub struct Member {
    pub user_id: Uuid,
    pub email: String,
    pub display_name: String,
}

#[utoipa::path(get, path = "/v1/members", tag = "members",
    responses((status = 200, body = [Member]), (status = 401)))]
pub async fn list(State(st): State<AppState>, session: Session) -> Result<Json<Vec<Member>>> {
    let user = require_user(&session).await?;
    let mut tx = zero_tenant::begin_tenant(&st.pool, user.tenant_id).await?;
    let rows = sqlx::query(
        "select u.id as id, u.email as email, u.display_name as display_name \
         from memberships m join users u on u.id = m.user_id order by u.display_name",
    )
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Json(
        rows.iter()
            .map(|r| Member {
                user_id: r.get("id"),
                email: r.get("email"),
                display_name: r.get("display_name"),
            })
            .collect(),
    ))
}
