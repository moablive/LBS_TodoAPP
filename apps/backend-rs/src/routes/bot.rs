//! Rotas de serviço do bot do Telegram (guardadas pela chave de serviço).

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::calendar::sync::ensure_agenda_group;
use crate::error::{ApiError, ApiResult};
use crate::models::Task;
use crate::state::AppState;
use crate::util::{new_id, parse_date, ValidJson};

pub fn router() -> Router<AppState> {
    Router::new().route("/tasks", get(tasks)).route("/calendar-events", post(calendar_event))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TasksQuery {
    telegram_id: Option<String>,
}

async fn tasks(State(st): State<AppState>, Query(q): Query<TasksQuery>) -> ApiResult<Json<Vec<Task>>> {
    let Some(telegram_id) = q.telegram_id.filter(|t| !t.is_empty()) else {
        return Err(ApiError::Body(StatusCode::BAD_REQUEST, json!({ "error": "telegramId is required" })));
    };
    let rows = sqlx::query_as::<_, Task>(r#"SELECT * FROM tasks WHERE user_id = $1 ORDER BY "order" ASC, created_at DESC"#)
        .bind(telegram_id)
        .fetch_all(&st.db)
        .await?;
    Ok(Json(rows))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CalendarEvent {
    summary: Option<String>,
    start: Option<String>,
    end: Option<String>,
    duration_minutes: Option<i64>,
    description: Option<String>,
    details: Option<String>,
    external_uid: Option<String>,
    telegram_id: Option<String>,
}

async fn calendar_event(
    State(st): State<AppState>,
    ValidJson(b): ValidJson<CalendarEvent>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let (Some(summary), Some(start_raw)) =
        (b.summary.filter(|s| !s.is_empty()), b.start.filter(|s| !s.is_empty()))
    else {
        return Err(ApiError::Body(StatusCode::BAD_REQUEST, json!({ "error": "summary and start are required" })));
    };
    let start = parse_date(&start_raw).ok_or_else(|| ApiError::bad_request("start inválido"))?;

    let target_user = match b.telegram_id.filter(|t| !t.is_empty()) {
        Some(id) => id,
        None => {
            // Sem destino explícito: a primeira conta cadastrada (comportamento herdado).
            let first: Option<(i32, Option<String>)> =
                sqlx::query_as("SELECT loginhub_id, telegram_id FROM user_settings LIMIT 1").fetch_optional(&st.db).await?;
            match first {
                Some((_, Some(t))) if !t.is_empty() => t,
                Some((id, _)) => id.to_string(),
                None => "1".to_string(),
            }
        }
    };

    let group_id = ensure_agenda_group(&st.db, &target_user, Some("#5b8cff")).await?;

    let mut duration = b.duration_minutes.filter(|d| *d != 0);
    if duration.is_none() {
        if let Some(end) = b.end.as_deref().and_then(parse_date) {
            let diff_ms = (end - start).num_milliseconds();
            if diff_ms > 0 {
                duration = Some((diff_ms as f64 / 60_000.0).round() as i64);
            }
        }
    }
    let duration = i32::try_from(duration.unwrap_or(60)).map_err(|_| ApiError::bad_request("durationMinutes inválido"))?;

    let uid_key = b.external_uid.filter(|u| !u.is_empty()).unwrap_or_else(|| {
        let head: String = summary.chars().take(30).collect();
        format!("mail-event-{}-{head}", start.and_utc().timestamp_millis())
    });
    let description: String = summary.chars().take(500).collect();
    let details = b.details.filter(|d| !d.is_empty()).or(b.description.filter(|d| !d.is_empty()));

    let updated = sqlx::query_as::<_, Task>(
        "UPDATE tasks SET description = $3, scheduled_at = $4, duration_minutes = $5, details = $6 \
         WHERE id = (SELECT id FROM tasks WHERE user_id = $1 AND external_uid = $2 LIMIT 1) RETURNING *",
    )
    .bind(&target_user)
    .bind(&uid_key)
    .bind(&description)
    .bind(start)
    .bind(duration)
    .bind(&details)
    .fetch_optional(&st.db)
    .await?;
    if let Some(task) = updated {
        return Ok((StatusCode::OK, Json(json!({ "status": "updated", "task": task }))));
    }

    let task = sqlx::query_as::<_, Task>(
        "INSERT INTO tasks (id, user_id, description, scheduled_at, duration_minutes, details, group_id, source, external_uid) \
         VALUES ($1,$2,$3,$4,$5,$6,$7,'ics',$8) RETURNING *",
    )
    .bind(new_id())
    .bind(&target_user)
    .bind(&description)
    .bind(start)
    .bind(duration)
    .bind(&details)
    .bind(&group_id)
    .bind(&uid_key)
    .fetch_one(&st.db)
    .await?;
    Ok((StatusCode::CREATED, Json(json!({ "status": "created", "task": task }))))
}
