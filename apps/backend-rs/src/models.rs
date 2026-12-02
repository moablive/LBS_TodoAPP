//! Linhas do banco (serializadas em camelCase, como o Drizzle devolvia) e DTOs.

use chrono::{DateTime, NaiveDateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;

use crate::util::{double_option, ser_iso_opt, ser_iso_utc, ser_iso_utc_opt};

#[derive(Debug, Clone, Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Task {
    pub id: String,
    pub user_id: String,
    pub description: String,
    #[serde(serialize_with = "ser_iso_opt")]
    pub scheduled_at: Option<NaiveDateTime>,
    #[serde(serialize_with = "ser_iso_opt")]
    pub created_at: Option<NaiveDateTime>,
    pub group_id: Option<String>,
    #[serde(serialize_with = "ser_iso_opt")]
    pub completed_at: Option<NaiveDateTime>,
    pub is_flagged: bool,
    pub is_urgent: bool,
    pub priority: String,
    pub kanban_column: Option<String>,
    pub order: i32,
    pub recurrence: Option<String>,
    pub details: Option<String>,
    pub duration_minutes: Option<i32>,
    pub source: String,
    pub calendar_id: Option<String>,
    pub external_uid: Option<String>,
}

#[derive(Debug, Clone, Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct TaskGroup {
    pub id: String,
    pub user_id: String,
    pub name: String,
    pub color: Option<String>,
    pub icon: Option<String>,
    pub order: i32,
    #[serde(serialize_with = "ser_iso_opt")]
    pub created_at: Option<NaiveDateTime>,
}

#[derive(Debug, Clone, Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct CalendarSubscription {
    pub id: String,
    pub user_id: String,
    pub name: String,
    pub url: String,
    pub color: Option<String>,
    pub group_id: Option<String>,
    pub enabled: bool,
    #[serde(serialize_with = "ser_iso_utc_opt")]
    pub last_sync_at: Option<DateTime<Utc>>,
    pub last_status: Option<String>,
    pub last_error: Option<String>,
    pub last_event_count: i32,
    #[serde(serialize_with = "ser_iso_utc")]
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct UserSettings {
    #[serde(rename = "loginhubId")]
    pub loginhub_id: i32,
    pub telegram_id: Option<String>,
}

// ── Enums validados na desserialização (o zod do app antigo) ────────────────

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Priority {
    Low,
    Medium,
    High,
}

impl Priority {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
        }
    }
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum KanbanColumn {
    High,
    Medium,
    Low,
}

impl KanbanColumn {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::High => "high",
            Self::Medium => "medium",
            Self::Low => "low",
        }
    }
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Recurrence {
    Daily,
    Weekdays,
    Weekly,
    Monthly,
    Yearly,
}

impl Recurrence {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Daily => "daily",
            Self::Weekdays => "weekdays",
            Self::Weekly => "weekly",
            Self::Monthly => "monthly",
            Self::Yearly => "yearly",
        }
    }
}

// ── DTOs de tarefas ──────────────────────────────────────────────────────────

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateTask {
    pub description: String,
    #[serde(default)]
    pub scheduled_at: Option<String>,
    #[serde(default)]
    pub group_id: Option<String>,
    #[serde(default)]
    pub is_flagged: Option<bool>,
    #[serde(default)]
    pub is_urgent: Option<bool>,
    #[serde(default)]
    pub priority: Option<Priority>,
    #[serde(default)]
    pub kanban_column: Option<KanbanColumn>,
    #[serde(default)]
    pub order: Option<i32>,
    #[serde(default)]
    pub recurrence: Option<Recurrence>,
    #[serde(default)]
    pub details: Option<String>,
    #[serde(default)]
    pub duration_minutes: Option<i32>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateTask {
    pub description: Option<String>,
    #[serde(default, deserialize_with = "double_option")]
    pub scheduled_at: Option<Option<String>>,
    #[serde(default, deserialize_with = "double_option")]
    pub group_id: Option<Option<String>>,
    #[serde(default, deserialize_with = "double_option")]
    pub completed_at: Option<Option<String>>,
    pub is_flagged: Option<bool>,
    pub is_urgent: Option<bool>,
    pub priority: Option<Priority>,
    #[serde(default, deserialize_with = "double_option")]
    pub kanban_column: Option<Option<KanbanColumn>>,
    pub order: Option<i32>,
    #[serde(default, deserialize_with = "double_option")]
    pub recurrence: Option<Option<Recurrence>>,
    #[serde(default, deserialize_with = "double_option")]
    pub details: Option<Option<String>>,
    #[serde(default, deserialize_with = "double_option")]
    pub duration_minutes: Option<Option<i32>>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReorderTasks {
    pub task_ids: Vec<String>,
}

#[derive(Debug, Deserialize)]
pub struct CreateGroup {
    pub name: String,
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default)]
    pub icon: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct UpdateGroup {
    pub name: Option<String>,
    pub color: Option<String>,
    pub icon: Option<String>,
    pub order: Option<i32>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReorderGroups {
    pub group_ids: Vec<String>,
}

/// Duração em minutos precisa ser positiva (zod `.positive()`).
pub fn check_duration(v: Option<i32>) -> Result<(), crate::error::ApiError> {
    match v {
        Some(n) if n <= 0 => Err(crate::error::ApiError::bad_request("durationMinutes deve ser positivo")),
        _ => Ok(()),
    }
}
