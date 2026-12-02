use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, patch, post};
use axum::{Json, Router};
use serde_json::{json, Value};
use sqlx::{Postgres, QueryBuilder};

use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
use crate::models::{CreateGroup, ReorderGroups, TaskGroup, UpdateGroup};
use crate::state::AppState;
use crate::util::{new_id, ValidJson};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/", get(list).post(create))
        .route("/reorder", post(reorder))
        .route("/{id}", patch(update).delete(remove))
}

async fn list(State(st): State<AppState>, user: AuthUser) -> ApiResult<Json<Vec<TaskGroup>>> {
    let rows = sqlx::query_as::<_, TaskGroup>(
        r#"SELECT * FROM task_groups WHERE user_id = $1 ORDER BY "order" ASC, created_at ASC"#,
    )
    .bind(user.owner_id())
    .fetch_all(&st.db)
    .await?;
    Ok(Json(rows))
}

async fn create(
    State(st): State<AppState>,
    user: AuthUser,
    ValidJson(body): ValidJson<CreateGroup>,
) -> ApiResult<(StatusCode, Json<TaskGroup>)> {
    if body.name.is_empty() {
        return Err(ApiError::bad_request("name é obrigatório"));
    }
    let row = sqlx::query_as::<_, TaskGroup>(
        r#"INSERT INTO task_groups (id, user_id, name, color, icon, "order")
           VALUES ($1, $2, $3, $4, $5, (SELECT COUNT(*)::int FROM task_groups WHERE user_id = $2))
           RETURNING *"#,
    )
    .bind(new_id())
    .bind(user.owner_id())
    .bind(&body.name)
    .bind(&body.color)
    .bind(&body.icon)
    .fetch_one(&st.db)
    .await?;
    Ok((StatusCode::CREATED, Json(row)))
}

async fn reorder(
    State(st): State<AppState>,
    user: AuthUser,
    ValidJson(body): ValidJson<ReorderGroups>,
) -> ApiResult<Json<Value>> {
    let owner = user.owner_id();
    let mut tx = st.db.begin().await?;
    for (i, id) in body.group_ids.iter().enumerate() {
        sqlx::query(r#"UPDATE task_groups SET "order" = $1 WHERE id = $2 AND user_id = $3"#)
            .bind(i as i32)
            .bind(id)
            .bind(&owner)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(Json(json!({ "success": true })))
}

async fn update(
    State(st): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
    ValidJson(p): ValidJson<UpdateGroup>,
) -> ApiResult<Json<TaskGroup>> {
    if p.name.as_deref().is_some_and(str::is_empty) {
        return Err(ApiError::bad_request("name não pode ser vazio"));
    }

    let mut qb = QueryBuilder::<Postgres>::new("UPDATE task_groups SET ");
    let mut sets = qb.separated(", ");
    let mut any = false;
    if let Some(v) = &p.name {
        sets.push("name = ").push_bind_unseparated(v.clone());
        any = true;
    }
    if let Some(v) = &p.color {
        sets.push("color = ").push_bind_unseparated(v.clone());
        any = true;
    }
    if let Some(v) = &p.icon {
        sets.push("icon = ").push_bind_unseparated(v.clone());
        any = true;
    }
    if let Some(v) = p.order {
        sets.push("\"order\" = ").push_bind_unseparated(v);
        any = true;
    }

    let row = if any {
        qb.push(" WHERE id = ").push_bind(id).push(" AND user_id = ").push_bind(user.owner_id());
        qb.push(" RETURNING *");
        qb.build_query_as::<TaskGroup>().fetch_optional(&st.db).await?
    } else {
        sqlx::query_as::<_, TaskGroup>("SELECT * FROM task_groups WHERE id = $1 AND user_id = $2")
            .bind(id)
            .bind(user.owner_id())
            .fetch_optional(&st.db)
            .await?
    };
    row.map(Json).ok_or_else(ApiError::not_found)
}

async fn remove(State(st): State<AppState>, user: AuthUser, Path(id): Path<String>) -> ApiResult<StatusCode> {
    sqlx::query("DELETE FROM task_groups WHERE id = $1 AND user_id = $2")
        .bind(id)
        .bind(user.owner_id())
        .execute(&st.db)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}
