//! Única chamada HTTP ao backend: troca o passe do deep link pelo vínculo
//! `telegram_id → loginhub_id`. A regra do passe (hash, validade, uso único)
//! mora no backend, que é o dono do schema.

use anyhow::{Result, anyhow};
use serde::Deserialize;
use serde_json::json;

use crate::config::Config;

#[derive(Deserialize)]
struct Vinculo {
    #[serde(rename = "loginhubId")]
    loginhub_id: i64,
}

#[derive(Deserialize)]
struct CorpoErro {
    message: Option<String>,
}

pub async fn consumir_passe_de_vinculo(
    http: &reqwest::Client,
    cfg: &Config,
    token: &str,
    telegram_id: &str,
) -> Result<i64> {
    let resp = http
        .post(format!("{}/bot/consume-link-token", cfg.backend_api_url.trim_end_matches('/')))
        .header("x-api-key", &cfg.bot_service_key)
        .json(&json!({ "token": token, "telegramId": telegram_id }))
        .send()
        .await?;

    if !resp.status().is_success() {
        let status = resp.status();
        let msg = resp.json::<CorpoErro>().await.ok().and_then(|c| c.message);
        return Err(anyhow!(msg.unwrap_or_else(|| format!("HTTP {status}"))));
    }
    Ok(resp.json::<Vinculo>().await?.loginhub_id)
}
