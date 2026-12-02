//! Login híbrido: o PC autentica, o Telegram só recebe o vínculo.
//!
//! A pessoa entra no app (com 2FA), pede um passe de uso único, o deep link abre
//! o bot com o passe no `/start`, e o bot o troca pelo vínculo com a chave de
//! serviço. Só o passe atravessa o chat: vale poucos minutos e morre no primeiro
//! uso. Guardamos o SHA-256, nunca o passe.

use axum::extract::State;
use axum::routing::{get, post};
use axum::{Json, Router};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use chrono::{Duration, Utc};
use rand::RngCore;
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;
use crate::util::{iso_utc, ValidJson};

/// Janela curta de propósito: o passe atravessa um canal que guarda histórico.
const TTL_MINUTES: i64 = 10;

pub fn router() -> Router<AppState> {
    Router::new().route("/link", get(link_status).delete(unlink)).route("/link-token", post(link_token))
}

pub fn bot_router() -> Router<AppState> {
    Router::new().route("/consume-link-token", post(consume))
}

fn hash(token: &str) -> String {
    Sha256::digest(token.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

fn bot_username(st: &AppState) -> Option<String> {
    st.config.telegram_bot_username.as_deref().map(|u| u.trim_start_matches('@').to_string()).filter(|u| !u.is_empty())
}

async fn link_status(State(st): State<AppState>, user: AuthUser) -> ApiResult<Json<Value>> {
    let telegram_id: Option<Option<String>> =
        sqlx::query_scalar("SELECT telegram_id FROM user_settings WHERE loginhub_id = $1")
            .bind(user.login_hub_id as i32)
            .fetch_optional(&st.db)
            .await?;
    Ok(Json(json!({ "telegramId": telegram_id.flatten(), "bot": bot_username(&st) })))
}

async fn link_token(State(st): State<AppState>, user: AuthUser) -> ApiResult<Json<Value>> {
    let Some(bot) = bot_username(&st) else {
        return Err(ApiError::with_message(
            axum::http::StatusCode::INTERNAL_SERVER_ERROR,
            "CONFIG_AUSENTE",
            "TELEGRAM_BOT_USERNAME nao esta configurado neste servico.",
        ));
    };
    let id = user.login_hub_id as i32;

    // Dois QR válidos ao mesmo tempo é convite a vincular o aparelho errado.
    sqlx::query("DELETE FROM telegram_link_tokens WHERE loginhub_id = $1 AND usado_em IS NULL")
        .bind(id)
        .execute(&st.db)
        .await?;

    // 32 bytes do CSPRNG em base64url: o payload do /start só aceita [A-Za-z0-9_-], até 64.
    let mut raw = [0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut raw);
    let pass = URL_SAFE_NO_PAD.encode(raw);
    let expires = Utc::now() + Duration::minutes(TTL_MINUTES);

    sqlx::query("INSERT INTO telegram_link_tokens (token_hash, loginhub_id, expira_em) VALUES ($1,$2,$3)")
        .bind(hash(&pass))
        .bind(id)
        .bind(expires)
        .execute(&st.db)
        .await?;

    Ok(Json(json!({
        "deepLink": format!("https://t.me/{bot}?start={}{pass}", st.config.telegram_start_prefix),
        "bot": bot,
        "expiresIn": TTL_MINUTES * 60,
        "expiraEm": iso_utc(&expires),
    })))
}

async fn unlink(State(st): State<AppState>, user: AuthUser) -> ApiResult<Json<Value>> {
    sqlx::query("UPDATE user_settings SET telegram_id = NULL WHERE loginhub_id = $1")
        .bind(user.login_hub_id as i32)
        .execute(&st.db)
        .await?;
    Ok(Json(json!({ "telegramId": null })))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Consume {
    token: Option<Value>,
    telegram_id: Option<Value>,
}

fn invalid_pass() -> ApiError {
    // Uma mensagem só para inexistente, expirado e já usado: distinguir só ajudaria
    // quem tenta adivinhar passe.
    ApiError::with_message(
        axum::http::StatusCode::UNAUTHORIZED,
        "PASSE_INVALIDO",
        "Este link de vinculo nao vale mais. Gere outro no app.",
    )
}

async fn consume(State(st): State<AppState>, ValidJson(body): ValidJson<Consume>) -> ApiResult<Json<Value>> {
    let (Some(token), Some(telegram_id)) = (
        body.token.as_ref().and_then(Value::as_str).filter(|s| !s.is_empty()),
        body.telegram_id.as_ref().and_then(Value::as_str).filter(|s| !s.is_empty()),
    ) else {
        return Err(ApiError::with_message(
            axum::http::StatusCode::BAD_REQUEST,
            "DADOS_INCOMPLETOS",
            "token e telegramId sao obrigatorios.",
        ));
    };

    let mut tx = st.db.begin().await?;

    // Limpeza oportunista: passe vencido não serve para nada.
    sqlx::query("DELETE FROM telegram_link_tokens WHERE expira_em < now()").execute(&mut *tx).await?;

    // Marca ANTES de vincular e de forma atômica: zero linhas = outra requisição
    // consumiu no meio do caminho (passe de uso único funcionando).
    let loginhub_id: Option<i32> = sqlx::query_scalar(
        "UPDATE telegram_link_tokens SET usado_em = now() \
         WHERE token_hash = $1 AND usado_em IS NULL AND expira_em > now() RETURNING loginhub_id",
    )
    .bind(hash(token))
    .fetch_optional(&mut *tx)
    .await?;
    let loginhub_id = loginhub_id.ok_or_else(invalid_pass)?;

    // `telegram_id` tem UNIQUE próprio: solta o vínculo antigo antes de gravar o novo,
    // senão revincular depois de recriar a conta estoura 23505.
    sqlx::query("DELETE FROM user_settings WHERE telegram_id = $1 AND loginhub_id <> $2")
        .bind(telegram_id)
        .bind(loginhub_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO user_settings (loginhub_id, telegram_id) VALUES ($1,$2) \
         ON CONFLICT (loginhub_id) DO UPDATE SET telegram_id = EXCLUDED.telegram_id",
    )
    .bind(loginhub_id)
    .bind(telegram_id)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;

    Ok(Json(json!({ "loginhubId": loginhub_id, "telegramId": telegram_id })))
}

#[cfg(test)]
mod tests {
    use super::hash;

    #[test]
    fn sha256_hex_matches_known_vector() {
        assert_eq!(hash("abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }
}
