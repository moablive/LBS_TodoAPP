//! Porta de `routes/auth.ts`: provisiona o lado financeiro do usuário do TodoAPP.
use axum::{extract::State, http::HeaderMap, routing::post, Json, Router};
use serde_json::{json, Value};

use crate::{
    money::auth::AuthUser, money::error::AppResult,
    money::services::categories::ensure_default_categories, state::AppState,
};

pub fn router() -> Router<AppState> {
    Router::new().route("/bootstrap", post(bootstrap))
}

/// Cria `money_user_settings` e as categorias padrão na primeira vez que o usuário do TodoAPP abre o financeiro.
/// Idempotente. Devolve `{ id, name, email, settings }` como o MoneyAPP devolvia.
async fn bootstrap(
    State(st): State<AppState>,
    user: AuthUser,
    headers: HeaderMap,
    body: Option<Json<Value>>,
) -> AppResult<Json<Value>> {
    let id = user.loginhub_id;
    let existente: Option<(Value,)> =
        sqlx::query_as("select settings from money_user_settings where loginhub_id = $1")
            .bind(id)
            .fetch_optional(&st.db)
            .await?;
    let settings = match existente {
        Some((s,)) => s,
        None => {
            // `user_settings` do TodoAPP já existe (criada pela guarda); o upsert cobre a corrida entre duas abas.
            let (s,): (Value,) = sqlx::query_as(
                "insert into money_user_settings (loginhub_id) values ($1)
                 on conflict (loginhub_id) do update set loginhub_id = excluded.loginhub_id returning settings",
            )
            .bind(id)
            .fetch_one(&st.db)
            .await?;
            ensure_default_categories(&st.db, id).await?;
            s
        }
    };
    let name = body
        .as_ref()
        .and_then(|b| b.get("name"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let email = email_da_sessao(&st, &headers).unwrap_or_default();
    Ok(Json(
        json!({ "id": id, "name": name, "email": email, "settings": settings }),
    ))
}

/// E-mail do token do LoginHUB (a guarda do TodoAPP já o validou; aqui só se lê o claim).
fn email_da_sessao(st: &AppState, headers: &HeaderMap) -> Option<String> {
    let token = crate::auth::bearer(headers)?;
    let sessao =
        crate::auth::verify_hub_token(token, &st.config.jwt_secret, st.config.loginhub_app_id)
            .ok()?;
    sessao.email
}
