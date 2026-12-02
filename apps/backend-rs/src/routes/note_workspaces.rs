use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, patch};
use axum::{Json, Router};
use sqlx::{PgPool, Postgres, QueryBuilder};

use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
use crate::notes_models::{CreateWorkspace, NoteWorkspace, UpdateWorkspace};
use crate::state::AppState;
use crate::util::ValidJson;

pub fn router() -> Router<AppState> {
    Router::new().route("/", get(list).post(create)).route("/{id}", patch(update).delete(remove))
}

const DEFAULT_NAME: &str = "Pessoal";
const DEFAULT_ICON: &str = "🗂️";

async fn list_for(db: &PgPool, owner: &str) -> Result<Vec<NoteWorkspace>, sqlx::Error> {
    sqlx::query_as::<_, NoteWorkspace>(
        r#"SELECT * FROM note_workspaces WHERE user_id = $1 ORDER BY "order" ASC, created_at ASC"#,
    )
    .bind(owner)
    .fetch_all(db)
    .await
}

async fn insert(db: &PgPool, owner: &str, name: &str, icon: Option<&str>) -> Result<NoteWorkspace, sqlx::Error> {
    sqlx::query_as::<_, NoteWorkspace>(
        r#"INSERT INTO note_workspaces (id, user_id, name, icon, "order")
           VALUES ($1, $2, $3, $4, COALESCE((SELECT MAX("order") + 1 FROM note_workspaces WHERE user_id = $2), 0))
           RETURNING *"#,
    )
    .bind(uuid::Uuid::new_v4().to_string())
    .bind(owner)
    .bind(name)
    .bind(icon)
    .fetch_one(db)
    .await
}

/// Garante ao menos um workspace e que nenhuma nota/pasta fique órfã
/// (workspace_id NULL = invisível na barra lateral).
pub async fn ensure_workspace(db: &PgPool, owner: &str) -> Result<Vec<NoteWorkspace>, sqlx::Error> {
    let mut all = list_for(db, owner).await?;
    if all.is_empty() {
        all.push(insert(db, owner, DEFAULT_NAME, Some(DEFAULT_ICON)).await?);
    }
    let first = &all[0].id;
    sqlx::query("UPDATE notes SET workspace_id = $1 WHERE user_id = $2 AND workspace_id IS NULL")
        .bind(first)
        .bind(owner)
        .execute(db)
        .await?;
    sqlx::query("UPDATE note_folders SET workspace_id = $1 WHERE user_id = $2 AND workspace_id IS NULL")
        .bind(first)
        .bind(owner)
        .execute(db)
        .await?;
    Ok(all)
}

async fn list(State(st): State<AppState>, user: AuthUser) -> ApiResult<Json<Vec<NoteWorkspace>>> {
    Ok(Json(ensure_workspace(&st.db, &user.owner_id()).await?))
}

async fn create(
    State(st): State<AppState>,
    user: AuthUser,
    ValidJson(b): ValidJson<CreateWorkspace>,
) -> ApiResult<(StatusCode, Json<NoteWorkspace>)> {
    if b.name.is_empty() || b.name.chars().count() > 120 {
        return Err(ApiError::bad_request("name deve ter de 1 a 120 caracteres"));
    }
    let created = insert(&st.db, &user.owner_id(), &b.name, b.icon.as_deref().filter(|i| !i.is_empty())).await?;
    Ok((StatusCode::CREATED, Json(created)))
}

async fn update(
    State(st): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
    ValidJson(p): ValidJson<UpdateWorkspace>,
) -> ApiResult<Json<NoteWorkspace>> {
    if p.name.as_deref().is_some_and(|n| n.is_empty() || n.chars().count() > 120) {
        return Err(ApiError::bad_request("name deve ter de 1 a 120 caracteres"));
    }
    let mut qb = QueryBuilder::<Postgres>::new("UPDATE note_workspaces SET ");
    let mut sets = qb.separated(", ");
    let mut any = false;
    if let Some(v) = &p.name {
        sets.push("name = ").push_bind_unseparated(v.clone());
        any = true;
    }
    if let Some(v) = &p.icon {
        sets.push("icon = ").push_bind_unseparated(v.clone().filter(|i| !i.is_empty()));
        any = true;
    }
    if let Some(v) = p.order {
        sets.push("\"order\" = ").push_bind_unseparated(v);
        any = true;
    }
    let row = if any {
        qb.push(" WHERE id = ").push_bind(id).push(" AND user_id = ").push_bind(user.owner_id());
        qb.push(" RETURNING *");
        qb.build_query_as::<NoteWorkspace>().fetch_optional(&st.db).await?
    } else {
        sqlx::query_as::<_, NoteWorkspace>("SELECT * FROM note_workspaces WHERE id = $1 AND user_id = $2")
            .bind(id)
            .bind(user.owner_id())
            .fetch_optional(&st.db)
            .await?
    };
    row.map(Json).ok_or_else(ApiError::not_found)
}

/// Apagar um workspace leva as notas dele (FK ON DELETE CASCADE). O último não
/// pode ser apagado: o app precisa de algum lugar para as notas existirem.
async fn remove(State(st): State<AppState>, user: AuthUser, Path(id): Path<String>) -> ApiResult<StatusCode> {
    let owner = user.owner_id();
    let all = list_for(&st.db, &owner).await?;
    if !all.iter().any(|w| w.id == id) {
        return Err(ApiError::not_found());
    }
    if all.len() <= 1 {
        return Err(ApiError::with_message(
            StatusCode::BAD_REQUEST,
            "last_workspace",
            "não é possível apagar o único workspace",
        ));
    }
    sqlx::query("DELETE FROM note_workspaces WHERE id = $1 AND user_id = $2")
        .bind(id)
        .bind(owner)
        .execute(&st.db)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}
