use axum::extract::State;
use axum::routing::get;
use axum::{Json, Router};
use regex::Regex;
use serde::{Deserialize, Serialize};
use sqlx::types::Json as PgJson;
use sqlx::FromRow;
use std::sync::OnceLock;

use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;
use crate::util::{double_option, ValidJson};

pub fn router() -> Router<AppState> {
    Router::new().route("/", get(get_settings).patch(patch_settings))
}

#[derive(Debug, Clone, Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
struct ReminderSettings {
    remind_at_time: bool,
    remind_before_enabled: bool,
    remind_before_minutes: i32,
    remind_days_enabled: bool,
    remind_days_before: i32,
    notify_push: bool,
    notify_telegram: bool,
    display_name: Option<String>,
    morning_digest_enabled: bool,
    morning_digest_time: String,
    afternoon_digest_enabled: bool,
    afternoon_digest_time: String,
    night_digest_enabled: bool,
    night_digest_time: String,
    notification_style: String,
    #[serde(serialize_with = "ser_json")]
    notified_categories: PgJson<Vec<String>>,
    #[serde(serialize_with = "ser_json")]
    notified_priorities: PgJson<Vec<String>>,
    notification_period: String,
    digest_today_only: bool,
}

fn ser_json<S: serde::Serializer>(v: &PgJson<Vec<String>>, s: S) -> Result<S::Ok, S::Error> {
    v.0.serialize(s)
}

impl Default for ReminderSettings {
    fn default() -> Self {
        Self {
            remind_at_time: true,
            remind_before_enabled: true,
            remind_before_minutes: 30,
            remind_days_enabled: true,
            remind_days_before: 7,
            notify_push: true,
            notify_telegram: true,
            display_name: None,
            morning_digest_enabled: true,
            morning_digest_time: "08:00".into(),
            afternoon_digest_enabled: true,
            afternoon_digest_time: "13:00".into(),
            night_digest_enabled: false,
            night_digest_time: "20:00".into(),
            notification_style: "all".into(),
            notified_categories: PgJson(vec![]),
            notified_priorities: PgJson(vec![]),
            notification_period: "all".into(),
            digest_today_only: false,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct UpdateReminders {
    remind_at_time: Option<bool>,
    remind_before_enabled: Option<bool>,
    remind_before_minutes: Option<i32>,
    remind_days_enabled: Option<bool>,
    remind_days_before: Option<i32>,
    notify_push: Option<bool>,
    notify_telegram: Option<bool>,
    #[serde(default, deserialize_with = "double_option")]
    display_name: Option<Option<String>>,
    morning_digest_enabled: Option<bool>,
    morning_digest_time: Option<String>,
    afternoon_digest_enabled: Option<bool>,
    afternoon_digest_time: Option<String>,
    night_digest_enabled: Option<bool>,
    night_digest_time: Option<String>,
    notification_style: Option<String>,
    notified_categories: Option<Vec<String>>,
    notified_priorities: Option<Vec<String>>,
    notification_period: Option<String>,
    digest_today_only: Option<bool>,
}

const COLUMNS: &str = "remind_at_time, remind_before_enabled, remind_before_minutes, remind_days_enabled, \
    remind_days_before, notify_push, notify_telegram, display_name, morning_digest_enabled, morning_digest_time, \
    afternoon_digest_enabled, afternoon_digest_time, night_digest_enabled, night_digest_time, notification_style, \
    notified_categories, notified_priorities, notification_period, digest_today_only";

fn time_ok(v: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^([01]\d|2[0-3]):([0-5]\d)$").expect("regex fixa")).is_match(v)
}

fn validate(s: &ReminderSettings) -> Result<(), ApiError> {
    let bad = |m: &str| Err(ApiError::bad_request(m));
    if !(1..=1440).contains(&s.remind_before_minutes) {
        return bad("remindBeforeMinutes fora de 1..1440");
    }
    if !(1..=60).contains(&s.remind_days_before) {
        return bad("remindDaysBefore fora de 1..60");
    }
    if s.display_name.as_deref().is_some_and(|n| n.chars().count() > 60) {
        return bad("displayName passa de 60 caracteres");
    }
    for t in [&s.morning_digest_time, &s.afternoon_digest_time, &s.night_digest_time] {
        if !time_ok(t) {
            return bad("horário deve ser HH:MM");
        }
    }
    if !["all", "category", "priority"].contains(&s.notification_style.as_str()) {
        return bad("notificationStyle inválido");
    }
    if s.notified_priorities.0.iter().any(|p| !["low", "medium", "high"].contains(&p.as_str())) {
        return bad("notifiedPriorities inválido");
    }
    if !["today", "all"].contains(&s.notification_period.as_str()) {
        return bad("notificationPeriod inválido");
    }
    Ok(())
}

async fn load(st: &AppState, owner: &str) -> Result<Option<ReminderSettings>, sqlx::Error> {
    sqlx::query_as::<_, ReminderSettings>(&format!("SELECT {COLUMNS} FROM reminder_settings WHERE user_id = $1"))
        .bind(owner)
        .fetch_optional(&st.db)
        .await
}

async fn get_settings(State(st): State<AppState>, user: AuthUser) -> ApiResult<Json<ReminderSettings>> {
    Ok(Json(load(&st, &user.owner_id()).await?.unwrap_or_default()))
}

async fn patch_settings(
    State(st): State<AppState>,
    user: AuthUser,
    ValidJson(p): ValidJson<UpdateReminders>,
) -> ApiResult<Json<ReminderSettings>> {
    let owner = user.owner_id();
    let mut s = load(&st, &owner).await?.unwrap_or_default();

    macro_rules! merge {
        ($($f:ident),* $(,)?) => { $( if let Some(v) = p.$f { s.$f = v; } )* };
    }
    merge!(
        remind_at_time, remind_before_enabled, remind_before_minutes, remind_days_enabled, remind_days_before,
        notify_push, notify_telegram, display_name, morning_digest_enabled, morning_digest_time,
        afternoon_digest_enabled, afternoon_digest_time, night_digest_enabled, night_digest_time,
        notification_style, notification_period, digest_today_only,
    );
    if let Some(v) = p.notified_categories {
        s.notified_categories = PgJson(v);
    }
    if let Some(v) = p.notified_priorities {
        s.notified_priorities = PgJson(v);
    }
    validate(&s)?;

    let row = sqlx::query_as::<_, ReminderSettings>(&format!(
        "INSERT INTO reminder_settings (user_id, {COLUMNS}) \
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19,$20) \
         ON CONFLICT (user_id) DO UPDATE SET \
           remind_at_time = EXCLUDED.remind_at_time, remind_before_enabled = EXCLUDED.remind_before_enabled, \
           remind_before_minutes = EXCLUDED.remind_before_minutes, remind_days_enabled = EXCLUDED.remind_days_enabled, \
           remind_days_before = EXCLUDED.remind_days_before, notify_push = EXCLUDED.notify_push, \
           notify_telegram = EXCLUDED.notify_telegram, display_name = EXCLUDED.display_name, \
           morning_digest_enabled = EXCLUDED.morning_digest_enabled, morning_digest_time = EXCLUDED.morning_digest_time, \
           afternoon_digest_enabled = EXCLUDED.afternoon_digest_enabled, afternoon_digest_time = EXCLUDED.afternoon_digest_time, \
           night_digest_enabled = EXCLUDED.night_digest_enabled, night_digest_time = EXCLUDED.night_digest_time, \
           notification_style = EXCLUDED.notification_style, notified_categories = EXCLUDED.notified_categories, \
           notified_priorities = EXCLUDED.notified_priorities, notification_period = EXCLUDED.notification_period, \
           digest_today_only = EXCLUDED.digest_today_only, updated_at = now() \
         RETURNING {COLUMNS}"
    ))
    .bind(&owner)
    .bind(s.remind_at_time)
    .bind(s.remind_before_enabled)
    .bind(s.remind_before_minutes)
    .bind(s.remind_days_enabled)
    .bind(s.remind_days_before)
    .bind(s.notify_push)
    .bind(s.notify_telegram)
    .bind(&s.display_name)
    .bind(s.morning_digest_enabled)
    .bind(&s.morning_digest_time)
    .bind(s.afternoon_digest_enabled)
    .bind(&s.afternoon_digest_time)
    .bind(s.night_digest_enabled)
    .bind(&s.night_digest_time)
    .bind(&s.notification_style)
    .bind(&s.notified_categories)
    .bind(&s.notified_priorities)
    .bind(&s.notification_period)
    .bind(s.digest_today_only)
    .fetch_one(&st.db)
    .await?;

    Ok(Json(row))
}
