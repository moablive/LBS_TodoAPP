use axum::extract::State;
use axum::routing::get;
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::auth::AuthUser;
use crate::error::ApiResult;
use crate::models::UserSettings;
use crate::state::AppState;
use crate::util::{double_option, ValidJson};

pub fn router() -> Router<AppState> {
    Router::new().route("/me", get(me).patch(update_me))
}

async fn me(State(st): State<AppState>, user: AuthUser) -> ApiResult<Json<Value>> {
    let row = sqlx::query_as::<_, UserSettings>("SELECT loginhub_id, telegram_id FROM user_settings WHERE loginhub_id = $1")
        .bind(user.login_hub_id as i32)
        .fetch_optional(&st.db)
        .await?;
    Ok(Json(row.map_or(Value::Null, |r| json!(r))))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct UpdateMe {
    #[serde(default, deserialize_with = "double_option")]
    telegram_id: Option<Option<String>>,
}

async fn update_me(
    State(st): State<AppState>,
    user: AuthUser,
    ValidJson(body): ValidJson<UpdateMe>,
) -> ApiResult<Json<Value>> {
    let Some(telegram_id) = body.telegram_id else {
        return me(State(st), user).await;
    };
    let row = sqlx::query_as::<_, UserSettings>(
        "UPDATE user_settings SET telegram_id = $2 WHERE loginhub_id = $1 RETURNING loginhub_id, telegram_id",
    )
    .bind(user.login_hub_id as i32)
    .bind(telegram_id)
    .fetch_optional(&st.db)
    .await?;
    Ok(Json(row.map_or(Value::Null, |r| json!(r))))
}
