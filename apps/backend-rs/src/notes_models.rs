//! Linhas e DTOs do módulo de notas (ex-NotesAPP), serializados em camelCase.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;

use crate::util::{double_option, ser_iso_utc, ser_iso_utc_opt};

#[derive(Debug, Clone, Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Note {
    pub id: String,
    pub user_id: String,
    pub title: String,
    pub content: Option<String>,
    pub folder_id: Option<String>,
    pub workspace_id: Option<String>,
    pub is_evergreen: bool,
    pub is_favorite: bool,
    pub cover_image: Option<String>,
    pub cover_position_y: i32,
    pub icon: Option<String>,
    #[serde(serialize_with = "ser_iso_utc_opt")]
    pub remind_at: Option<DateTime<Utc>>,
    #[serde(serialize_with = "ser_iso_utc_opt")]
    pub reminder_sent_at: Option<DateTime<Utc>>,
    pub parent_id: Option<String>,
    pub order: i32,
    #[serde(serialize_with = "ser_iso_utc_opt")]
    pub deleted_at: Option<DateTime<Utc>>,
    #[serde(serialize_with = "ser_iso_utc")]
    pub created_at: DateTime<Utc>,
    #[serde(serialize_with = "ser_iso_utc")]
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct NoteFolder {
    pub id: String,
    pub user_id: String,
    pub name: String,
    pub parent_id: Option<String>,
    pub workspace_id: Option<String>,
    pub icon: Option<String>,
    pub order: i32,
    #[serde(serialize_with = "ser_iso_utc")]
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct NoteWorkspace {
    pub id: String,
    pub user_id: String,
    pub name: String,
    pub icon: Option<String>,
    pub order: i32,
    #[serde(serialize_with = "ser_iso_utc")]
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateNote {
    pub title: String,
    pub content: Option<String>,
    pub folder_id: Option<String>,
    pub parent_id: Option<String>,
    pub workspace_id: Option<String>,
    pub is_evergreen: Option<bool>,
    pub is_favorite: Option<bool>,
    pub cover_image: Option<String>,
    pub cover_position_y: Option<i32>,
    pub icon: Option<String>,
    pub order: Option<i32>,
    pub remind_at: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateNote {
    pub title: Option<String>,
    #[serde(default, deserialize_with = "double_option")]
    pub content: Option<Option<String>>,
    #[serde(default, deserialize_with = "double_option")]
    pub folder_id: Option<Option<String>>,
    #[serde(default, deserialize_with = "double_option")]
    pub parent_id: Option<Option<String>>,
    #[serde(default, deserialize_with = "double_option")]
    pub workspace_id: Option<Option<String>>,
    pub is_evergreen: Option<bool>,
    pub is_favorite: Option<bool>,
    #[serde(default, deserialize_with = "double_option")]
    pub cover_image: Option<Option<String>>,
    pub cover_position_y: Option<i32>,
    #[serde(default, deserialize_with = "double_option")]
    pub icon: Option<Option<String>>,
    pub order: Option<i32>,
    #[serde(default, deserialize_with = "double_option")]
    pub remind_at: Option<Option<String>>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReorderNotes {
    pub parent_id: Option<String>,
    pub note_ids: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateFolder {
    pub name: String,
    pub parent_id: Option<String>,
    pub workspace_id: Option<String>,
    pub icon: Option<String>,
    pub order: Option<i32>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateFolder {
    pub name: Option<String>,
    #[serde(default, deserialize_with = "double_option")]
    pub parent_id: Option<Option<String>>,
    #[serde(default, deserialize_with = "double_option")]
    pub workspace_id: Option<Option<String>>,
    #[serde(default, deserialize_with = "double_option")]
    pub icon: Option<Option<String>>,
    pub order: Option<i32>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReorderFolders {
    pub folder_ids: Vec<String>,
}

#[derive(Debug, Deserialize)]
pub struct CreateWorkspace {
    pub name: String,
    pub icon: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct UpdateWorkspace {
    pub name: Option<String>,
    #[serde(default, deserialize_with = "double_option")]
    pub icon: Option<Option<String>>,
    pub order: Option<i32>,
}
