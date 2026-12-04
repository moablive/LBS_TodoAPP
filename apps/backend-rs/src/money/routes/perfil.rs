//! Porta de `routes/perfil.ts`: foto de perfil para outro app do dono (selo da conta no OmegaShell).
//! Só consumidor de serviço com o escopo `perfil.foto` e conta que consentiu; devolve a foto e mais nada.
use axum::{
    extract::{FromRequestParts, State},
    http::{header, request::Parts, HeaderValue},
    response::{IntoResponse, Response},
    routing::get,
    Json, Router,
};
use serde_json::{json, Value};

use crate::{
    money::auth::{somente_consumidor, AuthUser},
    money::error::{AppError, AppResult},
    state::AppState,
};

pub fn router() -> Router<AppState> {
    Router::new().route("/foto", get(foto))
}

/// `somenteConsumidor('perfil.foto')`.
struct ConsumidorFoto(AuthUser);

impl FromRequestParts<AppState> for ConsumidorFoto {
    type Rejection = AppError;
    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        somente_consumidor(parts, state, &["perfil.foto"])
            .await
            .map(Self)
    }
}

async fn foto(
    State(st): State<AppState>,
    ConsumidorFoto(user): ConsumidorFoto,
) -> AppResult<Response> {
    let row: Option<(Value,)> =
        sqlx::query_as("select settings from money_user_settings where loginhub_id = $1")
            .bind(user.loginhub_id)
            .fetch_optional(&st.db)
            .await?;
    let foto = row.and_then(|(s,)| {
        s.get("foto")
            .and_then(Value::as_str)
            .filter(|f| f.starts_with("data:image/"))
            .map(str::to_string)
    });
    let mut r = Json(json!({ "foto": foto })).into_response();
    r.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Ok(r)
}
