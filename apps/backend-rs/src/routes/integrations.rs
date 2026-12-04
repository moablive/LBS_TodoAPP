//! Camadas de outros apps no calendário (MoneyAPP e Astral Wave Label).
//!
//! O vínculo é uma linha em `user_integrations` cadastrada uma a uma: no hub a
//! unicidade é `(email, app_id)`, então a mesma pessoa tem um id por app. Sem a
//! linha não há como afirmar que as contas são da mesma pessoa — por isso ninguém
//! entra vinculado por convite, e a tela só mostra a camada a quem tem o vínculo.

use std::collections::HashMap;

use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::http::{header, StatusCode};
use axum::response::Response;
use axum::routing::get;
use axum::{Json, Router};
use regex::Regex;
use serde_json::{json, Value};

use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;

/// MoneyAPP = aplicativo 3 no LoginHUB; Astral Wave Label = aplicativo 8.
const MONEYAPP_APP_ID: i32 = 3;
const ASTRALWAVE_APP_ID: i32 = 8;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/moneyapp/status", get(moneyapp_status))
        .route("/moneyapp/calendar", get(moneyapp_calendar))
        .route("/moneyapp/receipt/{id}", get(moneyapp_receipt))
        .route("/moneyapp/foto", get(moneyapp_foto))
        .route("/astralwave/status", get(astralwave_status))
        .route("/astralwave/calendar", get(astralwave_calendar))
}

async fn link(st: &AppState, owner: &str, app_id: i32) -> Result<Option<i32>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT app_user_id FROM user_integrations WHERE loginhub_id = $1 AND app_id = $2",
    )
    .bind(owner)
    .bind(app_id)
    .fetch_optional(&st.db)
    .await
}

fn missing_range() -> ApiError {
    ApiError::Body(
        StatusCode::BAD_REQUEST,
        json!({ "error": "Missing start or end date" }),
    )
}

fn range(q: &HashMap<String, String>) -> Result<(&str, &str), ApiError> {
    match (
        q.get("start").filter(|s| !s.is_empty()),
        q.get("end").filter(|s| !s.is_empty()),
    ) {
        (Some(s), Some(e)) => Ok((s, e)),
        _ => Err(missing_range()),
    }
}

async fn moneyapp_status(State(st): State<AppState>, user: AuthUser) -> ApiResult<Json<Value>> {
    Ok(Json(
        json!({ "linked": link(&st, &user.owner_id(), MONEYAPP_APP_ID).await?.is_some() }),
    ))
}

async fn moneyapp_calendar(
    State(st): State<AppState>,
    user: AuthUser,
    Query(q): Query<HashMap<String, String>>,
) -> ApiResult<Json<Value>> {
    let (start, end) = range(&q)?;
    let Some(app_user_id) = link(&st, &user.owner_id(), MONEYAPP_APP_ID).await? else {
        return Ok(Json(json!([])));
    };
    let key = st.config.bot_service_key.clone().unwrap_or_default();

    let res = st
        .http
        .get(format!("{}/api/calendar", st.config.moneyapp_url))
        .query(&[("start", start), ("end", end)])
        .header("x-api-key", key)
        .header("x-user-id", app_user_id.to_string())
        .send()
        .await?;
    if !res.status().is_success() {
        tracing::error!(status = %res.status(), "MoneyApp backend respondeu erro");
        return Err(ApiError::Body(
            StatusCode::INTERNAL_SERVER_ERROR,
            json!({ "error": "Failed to fetch from MoneyApp" }),
        ));
    }
    Ok(Json(res.json().await?))
}

/// Foto de perfil do dono: a do MoneyAPP é a única, para os apps ficarem iguais. Sem vínculo, sem foto
/// ou com o MoneyAPP fora do ar devolve `{ "foto": null }` e a tela cai na inicial/ícone.
async fn moneyapp_foto(State(st): State<AppState>, user: AuthUser) -> ApiResult<Json<Value>> {
    let Some(app_user_id) = link(&st, &user.owner_id(), MONEYAPP_APP_ID).await? else {
        return Ok(Json(json!({ "foto": null })));
    };
    let res = st
        .http
        .get(format!("{}/api/perfil/foto", st.config.moneyapp_url))
        .header(
            "x-api-key",
            st.config.bot_service_key.clone().unwrap_or_default(),
        )
        .header("x-user-id", app_user_id.to_string())
        .send()
        .await;
    let settings: Value = match res {
        Ok(r) if r.status().is_success() => r.json().await.unwrap_or(Value::Null),
        _ => Value::Null,
    };
    let foto = settings
        .get("foto")
        .and_then(Value::as_str)
        .filter(|f| f.starts_with("data:image/"));
    Ok(Json(json!({ "foto": foto })))
}

/// Comprovante de um item do calendário do MoneyAPP: id `tx-<uuid>` ou `loan-<uuid>`.
async fn moneyapp_receipt(
    State(st): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    let re = Regex::new(r"^(tx|loan)-([A-Za-z0-9_-]+)$").map_err(ApiError::internal)?;
    let Some(caps) = re.captures(&id) else {
        return Err(ApiError::Body(
            StatusCode::BAD_REQUEST,
            json!({ "error": "Invalid receipt id" }),
        ));
    };
    let resource = if &caps[1] == "tx" {
        "transactions"
    } else {
        "loans"
    };

    let Some(app_user_id) = link(&st, &user.owner_id(), MONEYAPP_APP_ID).await? else {
        return Err(ApiError::Body(
            StatusCode::NOT_FOUND,
            json!({ "error": "No MoneyApp integration" }),
        ));
    };
    let res = st
        .http
        .get(format!(
            "{}/api/{resource}/{}/receipt",
            st.config.moneyapp_url, &caps[2]
        ))
        .header(
            "x-api-key",
            st.config.bot_service_key.clone().unwrap_or_default(),
        )
        .header("x-user-id", app_user_id.to_string())
        .send()
        .await?;
    if !res.status().is_success() {
        let status = StatusCode::from_u16(res.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
        return Err(ApiError::Body(
            status,
            json!({ "error": "Failed to fetch receipt" }),
        ));
    }

    let content_type = res
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("application/octet-stream")
        .to_string();
    let bytes = res.bytes().await?;
    Response::builder()
        .header(header::CONTENT_TYPE, content_type)
        .header(header::CACHE_CONTROL, "private, max-age=300")
        .body(Body::from(bytes))
        .map_err(ApiError::internal)
}

async fn astralwave_status(State(st): State<AppState>, user: AuthUser) -> ApiResult<Json<Value>> {
    let linked = st.config.astralwave_service_key.is_some()
        && link(&st, &user.owner_id(), ASTRALWAVE_APP_ID)
            .await?
            .is_some();
    Ok(Json(json!({ "linked": linked })))
}

/// A agenda de lançamentos da Astral Wave. Os releases continuam morando lá e são
/// lidos na hora, sem cópia; o recorte do que a pessoa pode ver é decidido do outro lado.
async fn astralwave_calendar(
    State(st): State<AppState>,
    user: AuthUser,
    Query(q): Query<HashMap<String, String>>,
) -> ApiResult<Json<Value>> {
    let (start, end) = range(&q)?;
    let (Some(app_user_id), Some(key)) = (
        link(&st, &user.owner_id(), ASTRALWAVE_APP_ID).await?,
        st.config.astralwave_service_key.clone(),
    ) else {
        return Ok(Json(json!([])));
    };

    let res = st
        .http
        .get(format!("{}/api/calendar", st.config.astralwave_url))
        .query(&[("start", start), ("end", end)])
        .header("x-api-key", key)
        .header("x-user-id", app_user_id.to_string())
        .send()
        .await?;
    if !res.status().is_success() {
        tracing::error!(status = %res.status(), "Astral Wave API respondeu erro");
        return Err(ApiError::Body(
            StatusCode::BAD_GATEWAY,
            json!({ "error": "Failed to fetch from Astral Wave" }),
        ));
    }
    Ok(Json(res.json().await?))
}
