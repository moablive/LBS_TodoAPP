use std::collections::HashMap;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{patch, post};
use axum::{Json, Router};
use sqlx::{Postgres, QueryBuilder};

use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
use crate::notes_models::{CreateFolder, NoteFolder, ReorderFolders, UpdateFolder};
use crate::state::AppState;
use crate::util::{non_empty, ValidJson};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/", axum::routing::get(list).post(create))
        .route("/reorder", post(reorder))
        .route("/{id}", patch(update).delete(remove))
}

async fn list(
    State(st): State<AppState>,
    user: AuthUser,
    Query(q): Query<HashMap<String, String>>,
) -> ApiResult<Json<Vec<NoteFolder>>> {
    let rows = sqlx::query_as::<_, NoteFolder>(
        r#"SELECT * FROM note_folders WHERE user_id = $1 AND ($2::text IS NULL OR workspace_id = $2)
           ORDER BY "order" ASC, created_at DESC"#,
    )
    .bind(user.owner_id())
    .bind(q.get("workspaceId").filter(|w| !w.is_empty()))
    .fetch_all(&st.db)
    .await?;
    Ok(Json(rows))
}

async fn create(
    State(st): State<AppState>,
    user: AuthUser,
    ValidJson(b): ValidJson<CreateFolder>,
) -> ApiResult<(StatusCode, Json<NoteFolder>)> {
    if b.name.is_empty() || b.name.chars().count() > 120 {
        return Err(ApiError::bad_request("name deve ter de 1 a 120 caracteres"));
    }
    let row = sqlx::query_as::<_, NoteFolder>(
        r#"INSERT INTO note_folders (id, user_id, name, parent_id, workspace_id, icon, "order")
           VALUES ($1,$2,$3,$4,$5,$6,$7) RETURNING *"#,
    )
    .bind(uuid::Uuid::new_v4().to_string())
    .bind(user.owner_id())
    .bind(&b.name)
    .bind(non_empty(b.parent_id))
    .bind(non_empty(b.workspace_id))
    .bind(non_empty(b.icon))
    .bind(b.order.unwrap_or(0))
    .fetch_one(&st.db)
    .await?;
    Ok((StatusCode::CREATED, Json(row)))
}

async fn update(
    State(st): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
    ValidJson(p): ValidJson<UpdateFolder>,
) -> ApiResult<Json<NoteFolder>> {
    if p.name.as_deref().is_some_and(|n| n.is_empty() || n.chars().count() > 120) {
        return Err(ApiError::bad_request("name deve ter de 1 a 120 caracteres"));
    }
    let mut qb = QueryBuilder::<Postgres>::new("UPDATE note_folders SET ");
    let mut sets = qb.separated(", ");
    let mut any = false;
    if let Some(v) = &p.name {
        sets.push("name = ").push_bind_unseparated(v.clone());
        any = true;
    }
    if let Some(v) = &p.parent_id {
        sets.push("parent_id = ").push_bind_unseparated(non_empty(v.clone()));
        any = true;
    }
    if let Some(v) = &p.workspace_id {
        sets.push("workspace_id = ").push_bind_unseparated(non_empty(v.clone()));
        any = true;
    }
    if let Some(v) = &p.icon {
        sets.push("icon = ").push_bind_unseparated(non_empty(v.clone()));
        any = true;
    }
    if let Some(v) = p.order {
        sets.push("\"order\" = ").push_bind_unseparated(v);
        any = true;
    }
    let row = if any {
        qb.push(" WHERE id = ").push_bind(id).push(" AND user_id = ").push_bind(user.owner_id());
        qb.push(" RETURNING *");
        qb.build_query_as::<NoteFolder>().fetch_optional(&st.db).await?
    } else {
        sqlx::query_as::<_, NoteFolder>("SELECT * FROM note_folders WHERE id = $1 AND user_id = $2")
            .bind(id)
            .bind(user.owner_id())
            .fetch_optional(&st.db)
            .await?
    };
    row.map(Json).ok_or_else(ApiError::not_found)
}

async fn remove(State(st): State<AppState>, user: AuthUser, Path(id): Path<String>) -> ApiResult<StatusCode> {
    sqlx::query("DELETE FROM note_folders WHERE id = $1 AND user_id = $2")
        .bind(id)
        .bind(user.owner_id())
        .execute(&st.db)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn reorder(
    State(st): State<AppState>,
    user: AuthUser,
    ValidJson(b): ValidJson<ReorderFolders>,
) -> ApiResult<StatusCode> {
    let owner = user.owner_id();
    let mut tx = st.db.begin().await?;
    for (i, id) in b.folder_ids.iter().enumerate() {
        sqlx::query(r#"UPDATE note_folders SET "order" = $1 WHERE id = $2 AND user_id = $3"#)
            .bind(i as i32)
            .bind(id)
            .bind(&owner)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
