use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, patch, post};
use axum::{Json, Router};
use regex::Regex;
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::{Postgres, QueryBuilder};

use crate::auth::AuthUser;
use crate::calendar::sync::{ensure_agenda_group, sync_subscription, sync_user_calendars};
use crate::error::{ApiError, ApiResult};
use crate::models::CalendarSubscription;
use crate::state::AppState;
use crate::util::{double_option, new_id, ValidJson};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/", get(list).post(create))
        .route("/sync", post(sync_all))
        .route("/{id}", patch(update).delete(remove))
        .route("/{id}/sync", post(sync_one))
}

const COLUMNS: &str = "id, user_id, name, url, color, group_id, enabled, last_sync_at, last_status, last_error, \
                       last_event_count, created_at";

async fn find_owned(st: &AppState, owner: &str, id: &str) -> Result<Option<CalendarSubscription>, sqlx::Error> {
    sqlx::query_as::<_, CalendarSubscription>(&format!(
        "SELECT {COLUMNS} FROM calendar_subscriptions WHERE id = $1 AND user_id = $2"
    ))
    .bind(id)
    .bind(owner)
    .fetch_optional(&st.db)
    .await
}

/// Só http(s) e webcal — nada de file://, ftp:// e afins.
fn valid_feed_url(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    !url.is_empty()
        && url.chars().count() <= 2000
        && ["https://", "http://", "webcal://"].iter().any(|p| lower.starts_with(p))
}

fn valid_color(c: &str) -> bool {
    Regex::new(r"^#[0-9a-fA-F]{6}$").is_ok_and(|re| re.is_match(c))
}

fn valid_name(n: &str) -> bool {
    !n.is_empty() && n.chars().count() <= 120
}

fn with_sync(sub: Option<CalendarSubscription>, sync: Option<Value>) -> Value {
    let mut v = serde_json::to_value(sub).unwrap_or(Value::Null);
    if let (Some(obj), Some(sync)) = (v.as_object_mut(), sync) {
        obj.insert("sync".into(), sync);
    }
    v
}

async fn list(State(st): State<AppState>, user: AuthUser) -> ApiResult<Json<Vec<CalendarSubscription>>> {
    let rows = sqlx::query_as::<_, CalendarSubscription>(&format!(
        "SELECT {COLUMNS} FROM calendar_subscriptions WHERE user_id = $1 ORDER BY created_at ASC"
    ))
    .bind(user.owner_id())
    .fetch_all(&st.db)
    .await?;
    Ok(Json(rows))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CreateCalendar {
    name: String,
    url: String,
    color: Option<String>,
    /// Grupo destino. Omitido ou nulo = o app cria/reaproveita o "📅 Agenda".
    group_id: Option<String>,
}

async fn create(
    State(st): State<AppState>,
    user: AuthUser,
    ValidJson(body): ValidJson<CreateCalendar>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let (name, url) = (body.name.trim().to_string(), body.url.trim().to_string());
    if !valid_name(&name) {
        return Err(ApiError::bad_request("name deve ter de 1 a 120 caracteres"));
    }
    if !valid_feed_url(&url) {
        return Err(ApiError::bad_request("A URL deve começar com https://, http:// ou webcal://"));
    }
    if body.color.as_deref().is_some_and(|c| !valid_color(c)) {
        return Err(ApiError::bad_request("Cor deve estar no formato #rrggbb"));
    }
    if body.group_id.as_deref().is_some_and(|g| g.chars().count() > 36) {
        return Err(ApiError::bad_request("groupId inválido"));
    }

    let owner = user.owner_id();
    let group_id = match body.group_id {
        Some(g) => g,
        None => ensure_agenda_group(&st.db, &owner, body.color.as_deref()).await?,
    };
    let created = sqlx::query_as::<_, CalendarSubscription>(&format!(
        "INSERT INTO calendar_subscriptions (id, user_id, name, url, color, group_id) VALUES ($1,$2,$3,$4,$5,$6) RETURNING {COLUMNS}"
    ))
    .bind(new_id())
    .bind(&owner)
    .bind(&name)
    .bind(&url)
    .bind(body.color.as_deref().unwrap_or("#5b8cff"))
    .bind(&group_id)
    .fetch_one(&st.db)
    .await?;

    // A primeira sync é síncrona: a pessoa acabou de colar a URL e precisa saber
    // agora se ela presta (URL errada, feed privado, host interno…).
    let sync = sync_subscription(&st, &created).await;
    let fresh = find_owned(&st, &owner, &created.id).await?;
    Ok((StatusCode::CREATED, Json(with_sync(fresh, Some(json!(sync))))))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct UpdateCalendar {
    name: Option<String>,
    url: Option<String>,
    color: Option<String>,
    #[serde(default, deserialize_with = "double_option")]
    group_id: Option<Option<String>>,
    enabled: Option<bool>,
}

async fn update(
    State(st): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
    ValidJson(p): ValidJson<UpdateCalendar>,
) -> ApiResult<Json<Value>> {
    let owner = user.owner_id();
    let sub = find_owned(&st, &owner, &id).await?.ok_or_else(ApiError::not_found)?;

    let name = p.name.as_deref().map(str::trim);
    let url = p.url.as_deref().map(str::trim);
    if name.is_some_and(|n| !valid_name(n)) {
        return Err(ApiError::bad_request("name deve ter de 1 a 120 caracteres"));
    }
    if url.is_some_and(|u| !valid_feed_url(u)) {
        return Err(ApiError::bad_request("A URL deve começar com https://, http:// ou webcal://"));
    }
    if p.color.as_deref().is_some_and(|c| !valid_color(c)) {
        return Err(ApiError::bad_request("Cor deve estar no formato #rrggbb"));
    }
    if matches!(&p.group_id, Some(Some(g)) if g.chars().count() > 36) {
        return Err(ApiError::bad_request("groupId inválido"));
    }

    let mut qb = QueryBuilder::<Postgres>::new("UPDATE calendar_subscriptions SET ");
    let mut sets = qb.separated(", ");
    let mut any = false;
    if let Some(v) = name {
        sets.push("name = ").push_bind_unseparated(v.to_string());
        any = true;
    }
    if let Some(v) = url {
        sets.push("url = ").push_bind_unseparated(v.to_string());
        any = true;
    }
    if let Some(v) = &p.color {
        sets.push("color = ").push_bind_unseparated(v.clone());
        any = true;
    }
    if let Some(v) = &p.group_id {
        sets.push("group_id = ").push_bind_unseparated(v.clone());
        any = true;
    }
    if let Some(v) = p.enabled {
        sets.push("enabled = ").push_bind_unseparated(v);
        any = true;
    }

    let updated = if any {
        qb.push(" WHERE id = ").push_bind(sub.id.clone());
        qb.push(format!(" RETURNING {COLUMNS}"));
        qb.build_query_as::<CalendarSubscription>().fetch_one(&st.db).await?
    } else {
        sub.clone()
    };

    // Trocar a URL invalida tudo que veio da anterior; ressincroniza na hora.
    let sync = match url {
        Some(u) if u != sub.url => Some(json!(sync_subscription(&st, &updated).await)),
        _ => None,
    };
    Ok(Json(with_sync(find_owned(&st, &owner, &sub.id).await?, sync)))
}

async fn remove(State(st): State<AppState>, user: AuthUser, Path(id): Path<String>) -> ApiResult<StatusCode> {
    let sub = find_owned(&st, &user.owner_id(), &id).await?.ok_or_else(ApiError::not_found)?;
    // As tarefas geradas somem junto (FK ON DELETE CASCADE), assim como as lápides;
    // o grupo "📅 Agenda" fica, pode ter tarefas manuais dentro.
    sqlx::query("DELETE FROM calendar_subscriptions WHERE id = $1").bind(sub.id).execute(&st.db).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn sync_one(State(st): State<AppState>, user: AuthUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    let sub = find_owned(&st, &user.owner_id(), &id).await?.ok_or_else(ApiError::not_found)?;
    Ok(Json(json!(sync_subscription(&st, &sub).await)))
}

async fn sync_all(State(st): State<AppState>, user: AuthUser) -> ApiResult<Json<Value>> {
    Ok(Json(json!(sync_user_calendars(&st, &user.owner_id()).await?)))
}
