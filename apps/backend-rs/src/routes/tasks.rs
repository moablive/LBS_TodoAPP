use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, patch, post};
use axum::{Json, Router};
use chrono::NaiveDateTime;
use sqlx::{Postgres, QueryBuilder};

use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
use crate::models::{check_duration, CreateTask, ReorderTasks, Task, UpdateTask};
use crate::state::AppState;
use crate::util::{new_id, non_empty, parse_date, ValidJson};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/", get(list).post(create))
        .route("/reorder", post(reorder))
        .route("/{id}", patch(update).delete(remove))
}

/// `x ? new Date(x) : null` — vazio vira nulo, data inválida é erro do cliente.
fn date_or_null(v: Option<&str>) -> ApiResult<Option<NaiveDateTime>> {
    match v.filter(|s| !s.is_empty()) {
        None => Ok(None),
        Some(s) => parse_date(s).map(Some).ok_or_else(|| ApiError::bad_request(format!("data inválida: {s}"))),
    }
}

async fn list(State(st): State<AppState>, user: AuthUser) -> ApiResult<Json<Vec<Task>>> {
    let rows = sqlx::query_as::<_, Task>(
        r#"SELECT * FROM tasks WHERE user_id = $1 ORDER BY "order" ASC, created_at DESC"#,
    )
    .bind(user.owner_id())
    .fetch_all(&st.db)
    .await?;
    Ok(Json(rows))
}

async fn create(
    State(st): State<AppState>,
    user: AuthUser,
    ValidJson(body): ValidJson<CreateTask>,
) -> ApiResult<(StatusCode, Json<Task>)> {
    if body.description.is_empty() {
        return Err(ApiError::bad_request("description é obrigatório"));
    }
    check_duration(body.duration_minutes)?;
    let scheduled_at = date_or_null(body.scheduled_at.as_deref())?;

    let row = sqlx::query_as::<_, Task>(
        r#"INSERT INTO tasks
             (id, user_id, description, scheduled_at, group_id, is_flagged, is_urgent,
              priority, kanban_column, "order", recurrence, details, duration_minutes)
           VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13)
           RETURNING *"#,
    )
    .bind(new_id())
    .bind(user.owner_id())
    .bind(&body.description)
    .bind(scheduled_at)
    .bind(non_empty(body.group_id))
    .bind(body.is_flagged.unwrap_or(false))
    .bind(body.is_urgent.unwrap_or(false))
    .bind(body.priority.map_or("low", |p| p.as_str()))
    // Nasce fora do quadro, a menos que tenha sido criada dentro de uma coluna.
    .bind(body.kanban_column.map(|c| c.as_str()))
    .bind(body.order.unwrap_or(0))
    .bind(body.recurrence.map(|r| r.as_str()))
    .bind(non_empty(body.details))
    .bind(body.duration_minutes)
    .fetch_one(&st.db)
    .await?;

    Ok((StatusCode::CREATED, Json(row)))
}

async fn update(
    State(st): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
    ValidJson(p): ValidJson<UpdateTask>,
) -> ApiResult<Json<Task>> {
    if p.description.as_deref().is_some_and(str::is_empty) {
        return Err(ApiError::bad_request("description não pode ser vazio"));
    }
    if let Some(Some(n)) = p.duration_minutes {
        check_duration(Some(n))?;
    }

    let mut qb = QueryBuilder::<Postgres>::new("UPDATE tasks SET ");
    let mut sets = qb.separated(", ");
    let mut any = false;

    if let Some(v) = &p.description {
        sets.push("description = ").push_bind_unseparated(v.clone());
        any = true;
    }
    if let Some(v) = &p.scheduled_at {
        sets.push("scheduled_at = ").push_bind_unseparated(date_or_null(v.as_deref())?);
        any = true;
    }
    if let Some(v) = &p.group_id {
        sets.push("group_id = ").push_bind_unseparated(non_empty(v.clone()));
        any = true;
    }
    if let Some(v) = &p.completed_at {
        sets.push("completed_at = ").push_bind_unseparated(date_or_null(v.as_deref())?);
        any = true;
    }
    if let Some(v) = p.is_flagged {
        sets.push("is_flagged = ").push_bind_unseparated(v);
        any = true;
    }
    if let Some(v) = p.is_urgent {
        sets.push("is_urgent = ").push_bind_unseparated(v);
        any = true;
    }
    if let Some(v) = p.priority {
        sets.push("priority = ").push_bind_unseparated(v.as_str());
        any = true;
    }
    if let Some(v) = p.kanban_column {
        // null tem significado aqui: tirar a tarefa do quadro.
        sets.push("kanban_column = ").push_bind_unseparated(v.map(|c| c.as_str()));
        any = true;
    }
    if let Some(v) = p.order {
        sets.push("\"order\" = ").push_bind_unseparated(v);
        any = true;
    }
    if let Some(v) = p.recurrence {
        sets.push("recurrence = ").push_bind_unseparated(v.map(|r| r.as_str()));
        any = true;
    }
    if let Some(v) = &p.details {
        sets.push("details = ").push_bind_unseparated(non_empty(v.clone()));
        any = true;
    }
    if let Some(v) = p.duration_minutes {
        sets.push("duration_minutes = ").push_bind_unseparated(v);
        any = true;
    }

    let row = if any {
        qb.push(" WHERE id = ").push_bind(id).push(" AND user_id = ").push_bind(user.owner_id());
        qb.push(" RETURNING *");
        qb.build_query_as::<Task>().fetch_optional(&st.db).await?
    } else {
        sqlx::query_as::<_, Task>("SELECT * FROM tasks WHERE id = $1 AND user_id = $2")
            .bind(id)
            .bind(user.owner_id())
            .fetch_optional(&st.db)
            .await?
    };

    row.map(Json).ok_or_else(ApiError::not_found)
}

async fn remove(State(st): State<AppState>, user: AuthUser, Path(id): Path<String>) -> ApiResult<StatusCode> {
    let owner = user.owner_id();
    let mut tx = st.db.begin().await?;

    // Tarefa espelhada de um calendário externo: registra a lápide antes, senão
    // a próxima sync a recria (o evento continua no feed).
    let mirrored: Option<(Option<String>, Option<String>)> =
        sqlx::query_as("SELECT calendar_id, external_uid FROM tasks WHERE id = $1 AND user_id = $2")
            .bind(&id)
            .bind(&owner)
            .fetch_optional(&mut *tx)
            .await?;
    if let Some((Some(calendar_id), Some(uid))) = mirrored {
        sqlx::query(
            "INSERT INTO calendar_ignored_events (calendar_id, external_uid) VALUES ($1, $2) ON CONFLICT DO NOTHING",
        )
        .bind(calendar_id)
        .bind(uid)
        .execute(&mut *tx)
        .await?;
    }

    sqlx::query("DELETE FROM tasks WHERE id = $1 AND user_id = $2")
        .bind(&id)
        .bind(&owner)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn reorder(
    State(st): State<AppState>,
    user: AuthUser,
    ValidJson(body): ValidJson<ReorderTasks>,
) -> ApiResult<StatusCode> {
    let owner = user.owner_id();
    let mut tx = st.db.begin().await?;
    for (order, task_id) in body.task_ids.iter().enumerate() {
        sqlx::query(r#"UPDATE tasks SET "order" = $1 WHERE id = $2 AND user_id = $3"#)
            .bind(order as i32)
            .bind(task_id)
            .bind(&owner)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
