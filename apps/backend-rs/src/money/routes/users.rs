//! Porta de `routes/users.ts` (a senha e os convites são do LoginHUB; aqui só as settings do app).
use axum::{extract::State, routing::get, Json, Router};
use serde_json::{Map, Value};

use crate::{
    money::auth::AuthUser,
    money::error::{AppError, AppResult},
    money::validate::ValidJson,
    state::AppState,
};

pub fn router() -> Router<AppState> {
    Router::new().route("/me/settings", get(ler).patch(atualizar))
}

async fn buscar(st: &AppState, id: i32) -> AppResult<Value> {
    let r: Option<(Value,)> =
        sqlx::query_as("select settings from money_user_settings where loginhub_id = $1")
            .bind(id)
            .fetch_optional(&st.db)
            .await?;
    r.map(|(s,)| s).ok_or_else(AppError::not_found)
}

async fn ler(State(st): State<AppState>, user: AuthUser) -> AppResult<Json<Value>> {
    Ok(Json(buscar(&st, user.loginhub_id).await?))
}

/// Foto de perfil: `data:image/(webp|jpeg|png);base64,<base64>` com até 400 000 caracteres.
fn foto_valida(f: &str) -> bool {
    let corpo = [
        "data:image/webp;base64,",
        "data:image/jpeg;base64,",
        "data:image/png;base64,",
    ]
    .iter()
    .find_map(|p| f.strip_prefix(p));
    f.len() <= 400_000
        && corpo.is_some_and(|c| {
            !c.is_empty()
                && c.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'='))
        })
}

/// `trim().slice(0, 60)` do JS (60 unidades UTF-16).
fn nome_exibicao(s: &str) -> Value {
    let u: Vec<u16> = s.trim().encode_utf16().take(60).collect();
    let t = String::from_utf16_lossy(&u);
    if t.is_empty() {
        Value::Null
    } else {
        Value::String(t)
    }
}

async fn atualizar(
    State(st): State<AppState>,
    user: AuthUser,
    ValidJson(body): ValidJson<Map<String, Value>>,
) -> AppResult<Json<Value>> {
    // null ou '' tira a foto; texto inválido é 400; outro tipo é ignorado (como no Node).
    let foto = match body.get("foto") {
        Some(Value::Null) => Some(Value::Null),
        Some(Value::String(s)) if s.is_empty() => Some(Value::Null),
        Some(Value::String(s)) if foto_valida(s) => Some(Value::String(s.clone())),
        Some(Value::String(_)) => return Err(AppError::bad_request("foto_invalida")),
        _ => None,
    };
    let atual = buscar(&st, user.loginhub_id).await?;
    let mut novo = match atual {
        Value::Object(m) => m,
        _ => Map::new(),
    };
    if let Some(Value::Bool(b)) = body.get("requireReceipts") {
        novo.insert("requireReceipts".into(), Value::Bool(*b));
    }
    if let Some(Value::String(n)) = body.get("displayName") {
        novo.insert("displayName".into(), nome_exibicao(n));
    }
    if let Some(f) = foto {
        novo.insert("foto".into(), f);
    }
    let novo = Value::Object(novo);
    sqlx::query("update money_user_settings set settings = $2 where loginhub_id = $1")
        .bind(user.loginhub_id)
        .bind(&novo)
        .execute(&st.db)
        .await?;
    Ok(Json(novo))
}
