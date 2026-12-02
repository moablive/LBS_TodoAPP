//! Resumo diário das notas (`/api/note-reminders`). Contrato do `/api/reminders` do NotesAPP.

use axum::extract::State;
use axum::routing::get;
use axum::{Json, Router};
use regex::Regex;
use serde::{Deserialize, Serialize};
use sqlx::FromRow;

use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;
use crate::util::{double_option, ValidJson};

pub fn router() -> Router<AppState> {
    Router::new().route("/", get(get_settings).patch(patch_settings))
}

#[derive(Debug, Clone, Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
struct Settings {
    notify_push: bool,
    notify_telegram: bool,
    display_name: Option<String>,
    daily_digest_enabled: bool,
    daily_digest_time: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            notify_push: true,
            notify_telegram: true,
            display_name: None,
            daily_digest_enabled: true,
            daily_digest_time: "08:00".into(),
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Update {
    notify_push: Option<bool>,
    notify_telegram: Option<bool>,
    #[serde(default, deserialize_with = "double_option")]
    display_name: Option<Option<String>>,
    daily_digest_enabled: Option<bool>,
    daily_digest_time: Option<String>,
}

const COLUMNS: &str = "notify_push, notify_telegram, display_name, daily_digest_enabled, daily_digest_time";

async fn load(st: &AppState, owner: &str) -> Result<Option<Settings>, sqlx::Error> {
    sqlx::query_as::<_, Settings>(&format!("SELECT {COLUMNS} FROM note_reminder_settings WHERE user_id = $1"))
        .bind(owner)
        .fetch_optional(&st.db)
        .await
}

async fn get_settings(State(st): State<AppState>, user: AuthUser) -> ApiResult<Json<Settings>> {
    Ok(Json(load(&st, &user.owner_id()).await?.unwrap_or_default()))
}

async fn patch_settings(
    State(st): State<AppState>,
    user: AuthUser,
    ValidJson(p): ValidJson<Update>,
) -> ApiResult<Json<Settings>> {
    let owner = user.owner_id();
    let mut s = load(&st, &owner).await?.unwrap_or_default();
    if let Some(v) = p.notify_push {
        s.notify_push = v;
    }
    if let Some(v) = p.notify_telegram {
        s.notify_telegram = v;
    }
    if let Some(v) = p.display_name {
        s.display_name = v;
    }
    if let Some(v) = p.daily_digest_enabled {
        s.daily_digest_enabled = v;
    }
    if let Some(v) = p.daily_digest_time {
        s.daily_digest_time = v;
    }
    if s.display_name.as_deref().is_some_and(|n| n.chars().count() > 60) {
        return Err(ApiError::bad_request("displayName passa de 60 caracteres"));
    }
    if !Regex::new(r"^([01]\d|2[0-3]):([0-5]\d)$").is_ok_and(|re| re.is_match(&s.daily_digest_time)) {
        return Err(ApiError::bad_request("dailyDigestTime deve ser HH:MM"));
    }

    let row = sqlx::query_as::<_, Settings>(&format!(
        "INSERT INTO note_reminder_settings (user_id, {COLUMNS}) VALUES ($1,$2,$3,$4,$5,$6) \
         ON CONFLICT (user_id) DO UPDATE SET notify_push = EXCLUDED.notify_push, notify_telegram = EXCLUDED.notify_telegram, \
           display_name = EXCLUDED.display_name, daily_digest_enabled = EXCLUDED.daily_digest_enabled, \
           daily_digest_time = EXCLUDED.daily_digest_time, updated_at = now() \
         RETURNING {COLUMNS}"
    ))
    .bind(&owner)
    .bind(s.notify_push)
    .bind(s.notify_telegram)
    .bind(&s.display_name)
    .bind(s.daily_digest_enabled)
    .bind(&s.daily_digest_time)
    .fetch_one(&st.db)
    .await?;
    Ok(Json(row))
}
