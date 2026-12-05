//! Camadas de outros apps no calendário (MoneyAPP e Astral Wave Label).
//!
//! O vínculo é uma linha em `user_integrations` cadastrada uma a uma: no hub a
//! unicidade é `(email, app_id)`, então a mesma pessoa tem um id por app. Sem a
//! linha não há como afirmar que as contas são da mesma pessoa — por isso ninguém
//! entra vinculado por convite, e a tela só mostra a camada a quem tem o vínculo.

use std::collections::HashMap;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::Response;
use axum::routing::get;
use axum::{Json, Router};
use regex::Regex;
use serde_json::{json, Value};

use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
use crate::money::error::AppError as MoneyError;
use crate::money::routes::{calendar as calendario, loans as emprestimos, transactions as transacoes};
use crate::state::AppState;

/// Astral Wave Label = aplicativo 8 no LoginHUB (o MoneyAPP virou módulo do próprio TodoAPP).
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

/// O financeiro agora mora no próprio TodoAPP (`money_*`): o vínculo é ter dados lá, sob o mesmo id do LoginHUB.
fn dono_money(user: &AuthUser) -> i32 {
    i32::try_from(user.login_hub_id).unwrap_or(0)
}

async fn moneyapp_status(State(st): State<AppState>, user: AuthUser) -> ApiResult<Json<Value>> {
    let tem: bool = sqlx::query_scalar(
        "select exists(select 1 from money_accounts where loginhub_id = $1) \
             or exists(select 1 from money_transactions where loginhub_id = $1)",
    )
    .bind(dono_money(&user))
    .fetch_one(&st.db)
    .await?;
    Ok(Json(json!({ "linked": tem })))
}

async fn moneyapp_calendar(
    State(st): State<AppState>,
    user: AuthUser,
    Query(q): Query<HashMap<String, String>>,
) -> Result<Json<Vec<Value>>, MoneyError> {
    let (start, end) = range(&q).map_err(|_| MoneyError::bad_request("Missing start or end date"))?;
    Ok(Json(
        calendario::itens_periodo(&st, dono_money(&user), start, end).await?,
    ))
}

/// Foto de perfil do dono (Configurações do financeiro). Sem foto devolve `{ "foto": null }` e a tela cai na inicial/ícone.
async fn moneyapp_foto(State(st): State<AppState>, user: AuthUser) -> ApiResult<Json<Value>> {
    let row: Option<(Value,)> =
        sqlx::query_as("select settings from money_user_settings where loginhub_id = $1")
            .bind(dono_money(&user))
            .fetch_optional(&st.db)
            .await?;
    let foto = row.and_then(|(cfg,)| {
        cfg.get("foto")
            .and_then(Value::as_str)
            .filter(|f| f.starts_with("data:image/"))
            .map(str::to_string)
    });
    Ok(Json(json!({ "foto": foto })))
}

/// Comprovante de um item do calendário do financeiro: id `tx-<uuid>` ou `loan-<uuid>`.
async fn moneyapp_receipt(
    State(st): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
) -> Result<Response, MoneyError> {
    let re = Regex::new(r"^(tx|loan)-([A-Za-z0-9_-]+)$").map_err(MoneyError::from)?;
    let Some(caps) = re.captures(&id) else {
        return Err(MoneyError::bad_request("Invalid receipt id"));
    };
    if &caps[1] == "tx" {
        transacoes::enviar_comprovante(&st, dono_money(&user), &caps[2]).await
    } else {
        emprestimos::enviar_recibo(&st, dono_money(&user), &caps[2], false).await
    }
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
