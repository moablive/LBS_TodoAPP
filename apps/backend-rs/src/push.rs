//! Envio de Web Push (VAPID) em Rust puro — sem OpenSSL.

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use web_push_native::jwt_simple::algorithms::ES256KeyPair;
use web_push_native::p256::PublicKey;
use web_push_native::{Auth, WebPushBuilder};

use crate::state::AppState;

fn b64(s: &str) -> Result<Vec<u8>, String> {
    URL_SAFE_NO_PAD.decode(s.trim_end_matches('=')).map_err(|e| format!("base64: {e}"))
}

/// Envia `payload` (JSON) a uma assinatura. `Ok(false)` = a assinatura morreu
/// (404/410) e pode ser apagada pelo chamador.
pub async fn send(state: &AppState, endpoint: &str, p256dh: &str, auth: &str, payload: &[u8]) -> Result<bool, String> {
    let private = state.config.vapid_private_key.as_deref().ok_or("VAPID_PRIVATE_KEY ausente")?;
    let key_pair = ES256KeyPair::from_bytes(&b64(private)?).map_err(|e| format!("chave VAPID: {e}"))?;

    let auth_bytes = b64(auth)?;
    if auth_bytes.len() != 16 {
        return Err("segredo auth da assinatura deve ter 16 bytes".into());
    }
    let public = PublicKey::from_sec1_bytes(&b64(p256dh)?).map_err(|e| format!("p256dh: {e}"))?;

    let request = WebPushBuilder::new(endpoint.parse().map_err(|e| format!("endpoint: {e}"))?, public, Auth::clone_from_slice(&auth_bytes))
        .with_vapid(&key_pair, &state.config.vapid_subject)
        .build(payload.to_vec())
        .map_err(|e| format!("montar push: {e}"))?;

    let (parts, body) = request.into_parts();
    let mut req = state.http.post(parts.uri.to_string()).body(body);
    for (name, value) in &parts.headers {
        req = req.header(name.as_str(), value.as_bytes());
    }
    let res = req.send().await.map_err(|e| format!("envio: {e}"))?;
    let status = res.status();
    if status.as_u16() == 404 || status.as_u16() == 410 {
        return Ok(false);
    }
    if !status.is_success() {
        return Err(format!("serviço de push respondeu {status}"));
    }
    Ok(true)
}

/// Envia a todos os aparelhos do usuário e apaga as assinaturas mortas (404/410).
/// Devolve quantos receberam.
pub async fn send_to_user(state: &AppState, user_id: &str, payload: &[u8]) -> usize {
    if !state.config.push_configured() {
        return 0;
    }
    let subs: Vec<(String, String, String)> =
        match sqlx::query_as("SELECT endpoint, p256dh, auth FROM push_subscriptions WHERE user_id = $1")
            .bind(user_id)
            .fetch_all(&state.db)
            .await
        {
            Ok(s) => s,
            Err(e) => {
                tracing::error!(error = %e, "não consegui listar as assinaturas de push");
                return 0;
            }
        };
    let mut delivered = 0;
    for (endpoint, p256dh, auth) in subs {
        match send(state, &endpoint, &p256dh, &auth, payload).await {
            Ok(true) => delivered += 1,
            Ok(false) => {
                let _ = sqlx::query("DELETE FROM push_subscriptions WHERE endpoint = $1").bind(&endpoint).execute(&state.db).await;
            }
            Err(e) => tracing::warn!(error = %e, "falha ao enviar push"),
        }
    }
    delivered
}
