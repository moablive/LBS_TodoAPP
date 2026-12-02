//! Web Push (VAPID) para os aparelhos inscritos no app. Sem as chaves VAPID o
//! bot só envia lembretes pelo Telegram.

use anyhow::{Context, Result, anyhow};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde_json::{Value, json};
use web_push_native::jwt_simple::algorithms::ES256KeyPair;
use web_push_native::p256::PublicKey;
use web_push_native::{Auth, WebPushBuilder};

use crate::db::Db;

pub struct Pusher {
    chave: Option<ES256KeyPair>,
    subject: String,
    http: reqwest::Client,
}

enum Resultado {
    Enviado,
    /// 404/410: a inscrição expirou ou foi revogada pelo navegador.
    Expirada,
    Falhou(String),
}

impl Pusher {
    pub fn new(http: reqwest::Client, publica: Option<&str>, privada: Option<&str>, subject: &str) -> Self {
        let chave = match (publica, privada) {
            (Some(_), Some(priv_b64)) => match carregar_chave(priv_b64) {
                Ok(k) => Some(k),
                Err(e) => {
                    tracing::warn!("[push] chave VAPID inválida ({e:#}) — web push desativado.");
                    None
                }
            },
            _ => {
                tracing::warn!("[push] VAPID keys ausentes — web push desativado, apenas Telegram.");
                None
            }
        };
        Self { chave, subject: subject.to_string(), http }
    }

    /// Envia para todos os aparelhos inscritos do usuário. Erros são logados.
    pub async fn enviar_ao_usuario(&self, db: &Db, user_id: &str, titulo: &str, corpo: &str) {
        let Some(chave) = &self.chave else { return };

        let subs = match db.push_subscriptions(user_id).await {
            Ok(s) => s,
            Err(e) => {
                tracing::error!("[push] lendo inscrições de {user_id}: {e:#}");
                return;
            }
        };

        let payload: Value = json!({ "url": "/", "title": titulo, "body": corpo });
        for sub in subs {
            match self.enviar_um(chave, &sub.endpoint, &sub.p256dh, &sub.auth, &payload.to_string()).await {
                Resultado::Enviado => {}
                Resultado::Expirada => {
                    if let Err(e) = db.delete_push_subscription(&sub.endpoint).await {
                        tracing::error!("[push] apagando inscrição expirada: {e:#}");
                    }
                    tracing::info!("[push] inscrição expirada removida ({user_id})");
                }
                Resultado::Falhou(m) => tracing::error!("[push] erro ao enviar para {user_id}: {m}"),
            }
        }
    }

    async fn enviar_um(&self, chave: &ES256KeyPair, endpoint: &str, p256dh: &str, auth: &str, corpo: &str) -> Resultado {
        let req = match montar(chave, &self.subject, endpoint, p256dh, auth, corpo) {
            Ok(r) => r,
            Err(e) => return Resultado::Falhou(format!("{e:#}")),
        };

        let (partes, body) = req.into_parts();
        let mut rb = self.http.post(partes.uri.to_string());
        for (nome, valor) in &partes.headers {
            rb = rb.header(nome, valor);
        }
        match rb.body(body).send().await {
            Ok(r) if r.status().is_success() => Resultado::Enviado,
            Ok(r) if matches!(r.status().as_u16(), 404 | 410) => Resultado::Expirada,
            Ok(r) => Resultado::Falhou(format!("HTTP {}", r.status())),
            Err(e) => Resultado::Falhou(e.to_string()),
        }
    }
}

fn carregar_chave(privada_b64: &str) -> Result<ES256KeyPair> {
    let bytes = URL_SAFE_NO_PAD
        .decode(privada_b64.trim().trim_end_matches('='))
        .context("VAPID_PRIVATE_KEY não é base64url")?;
    ES256KeyPair::from_bytes(&bytes).map_err(|e| anyhow!("{e}"))
}

fn montar(
    chave: &ES256KeyPair,
    subject: &str,
    endpoint: &str,
    p256dh: &str,
    auth: &str,
    corpo: &str,
) -> Result<http::Request<Vec<u8>>> {
    let ua_public = URL_SAFE_NO_PAD
        .decode(p256dh.trim_end_matches('='))
        .context("p256dh inválido")?;
    let ua_public = PublicKey::from_sec1_bytes(&ua_public).map_err(|e| anyhow!("p256dh: {e}"))?;

    let auth_bytes = URL_SAFE_NO_PAD
        .decode(auth.trim_end_matches('='))
        .context("auth inválido")?;
    // `clone_from_slice` entra em pânico com tamanho errado: confere antes.
    if auth_bytes.len() != 16 {
        return Err(anyhow!("auth com {} bytes (esperado 16)", auth_bytes.len()));
    }
    let auth = Auth::clone_from_slice(&auth_bytes);

    WebPushBuilder::new(endpoint.parse().context("endpoint inválido")?, ua_public, auth)
        .with_vapid(chave, subject)
        .build(corpo.as_bytes().to_vec())
        .map_err(|e| anyhow!("{e}"))
}
