use axum::extract::{Request, State};
use axum::http::StatusCode;
use axum::middleware::{from_fn_with_state, Next};
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use url::Url;

use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;
use crate::util::{new_id, ValidJson};

pub fn router(state: AppState) -> Router<AppState> {
    Router::new()
        .route("/public-key", get(public_key))
        .route("/subscribe", post(subscribe))
        .route("/unsubscribe", post(unsubscribe))
        .route_layer(from_fn_with_state(state, require_configured))
}

async fn require_configured(State(st): State<AppState>, req: Request, next: Next) -> Result<Response, ApiError> {
    if !st.config.push_configured() {
        return Err(ApiError::status(StatusCode::SERVICE_UNAVAILABLE, "push_not_configured"));
    }
    Ok(next.run(req).await)
}

async fn public_key(State(st): State<AppState>) -> Json<Value> {
    Json(json!({ "publicKey": st.config.vapid_public_key }))
}

#[derive(Debug, Deserialize)]
struct Keys {
    p256dh: String,
    auth: String,
}

#[derive(Debug, Deserialize)]
struct Subscribe {
    endpoint: String,
    keys: Keys,
}

/// Endpoint de push é sempre https; qualquer outra coisa vira SSRF disfarçado.
fn valid_endpoint(raw: &str) -> bool {
    Url::parse(raw).is_ok_and(|u| u.scheme() == "https" && u.host_str().is_some())
}

async fn subscribe(
    State(st): State<AppState>,
    user: AuthUser,
    ValidJson(body): ValidJson<Subscribe>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    if !valid_endpoint(&body.endpoint) || body.keys.p256dh.is_empty() || body.keys.auth.is_empty() {
        return Err(ApiError::bad_request("assinatura de push inválida"));
    }

    sqlx::query(
        "INSERT INTO push_subscriptions (id, user_id, endpoint, p256dh, auth) VALUES ($1,$2,$3,$4,$5) \
         ON CONFLICT (endpoint) DO UPDATE SET user_id = EXCLUDED.user_id, p256dh = EXCLUDED.p256dh, auth = EXCLUDED.auth",
    )
    .bind(new_id())
    .bind(user.owner_id())
    .bind(&body.endpoint)
    .bind(&body.keys.p256dh)
    .bind(&body.keys.auth)
    .execute(&st.db)
    .await?;

    // Push de confirmação, para a pessoa ver funcionando no aparelho na hora.
    let payload = json!({ "title": "Não Te Esquece", "body": "🔔 Notificações ativadas neste aparelho!", "url": "/" });
    if let Err(e) = crate::push::send(&st, &body.endpoint, &body.keys.p256dh, &body.keys.auth, payload.to_string().as_bytes()).await {
        tracing::warn!(error = %e, "falha ao enviar push de confirmação");
    }

    Ok((StatusCode::CREATED, Json(json!({ "ok": true }))))
}

#[derive(Debug, Deserialize)]
struct Unsubscribe {
    endpoint: String,
}

async fn unsubscribe(
    State(st): State<AppState>,
    user: AuthUser,
    ValidJson(body): ValidJson<Unsubscribe>,
) -> ApiResult<StatusCode> {
    if !valid_endpoint(&body.endpoint) {
        return Err(ApiError::bad_request("endpoint inválido"));
    }
    sqlx::query("DELETE FROM push_subscriptions WHERE endpoint = $1 AND user_id = $2")
        .bind(&body.endpoint)
        .bind(user.owner_id())
        .execute(&st.db)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}
