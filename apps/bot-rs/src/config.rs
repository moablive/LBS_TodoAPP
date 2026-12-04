//! Configuração do bot, lida do ambiente (`../shared.env` + `.env` do app).
//!
//! Mesmos nomes do `config.ts` do bot em TypeScript. Falha fechada: sem token
//! do Telegram, chave de serviço ou banco, o processo não sobe.

use anyhow::{Context, Result, bail};

#[derive(Clone)]
pub struct Config {
    pub telegram_token: String,
    pub database_url: String,
    /// API interna do app; só o vínculo híbrido passa por aqui.
    pub backend_api_url: String,
    /// Mesma chave do backend: autoriza o bot em `/api/bot/*`.
    pub bot_service_key: String,
    pub groq_api_key: Option<String>,
    pub omniroute_url: String,
    pub omniroute_model: String,
    pub omniroute_key: String,
    /// Visão (IA Comprovante do financeiro): Ollama local.
    pub ollama_url: String,
    pub ollama_model: String,
    /// Com segredo, o hub (@moabinho_bot) entrega os updates por HTTP.
    pub gateway_secret: Option<String>,
    pub gateway_port: u16,
    pub vapid_public: Option<String>,
    pub vapid_private: Option<String>,
    pub vapid_subject: String,
    pub disabled_notifications_file: String,
}

fn opt(nome: &str) -> Option<String> {
    std::env::var(nome).ok().filter(|v| !v.trim().is_empty())
}

fn or_default(nome: &str, padrao: &str) -> String {
    opt(nome).unwrap_or_else(|| padrao.to_string())
}

impl Config {
    pub fn from_env() -> Result<Self> {
        let telegram_token = opt("TELEGRAM_BOT_TOKEN").context("TELEGRAM_BOT_TOKEN is required")?;
        let database_url = opt("DATABASE_URL").context("DATABASE_URL is required")?;
        let bot_service_key = opt("BOT_SERVICE_KEY").context("BOT_SERVICE_KEY is required")?;

        let gateway_port = match opt("MOABINHOIA_PORTA") {
            Some(p) => match p.trim().parse::<u16>() {
                Ok(v) => v,
                Err(_) => bail!("MOABINHOIA_PORTA inválida: {p}"),
            },
            None => 8090,
        };

        Ok(Self {
            telegram_token,
            database_url,
            backend_api_url: or_default("BACKEND_API_URL", "http://todoapp_backend:3000/api"),
            bot_service_key,
            groq_api_key: opt("GROQ_API_KEY"),
            omniroute_url: or_default("OMNIROUTE_URL", "http://172.18.0.1:20128/v1"),
            omniroute_model: or_default("OMNIROUTE_TEXT_MODEL", "auto/best-fast"),
            omniroute_key: or_default("OMNIROUTE_API_KEY", "local-key"),
            ollama_url: or_default("OLLAMA_URL", "http://server_ollama:11434").trim_end_matches('/').to_string(),
            ollama_model: or_default("OLLAMA_MODEL", "qwen2.5vl:7b"),
            gateway_secret: opt("MOABINHOIA_GATEWAY_SECRET"),
            gateway_port,
            vapid_public: opt("VAPID_PUBLIC_KEY"),
            vapid_private: opt("VAPID_PRIVATE_KEY"),
            vapid_subject: or_default("VAPID_SUBJECT", "mailto:admin@astralwavelabel.com"),
            disabled_notifications_file: or_default(
                "DISABLED_NOTIFICATIONS_FILE",
                "disabled-notifications.json",
            ),
        })
    }
}
