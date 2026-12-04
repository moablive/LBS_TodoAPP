//! Financeiro no bot do TodoAPP: porte do bot do MoneyAPP (`apps/bot-rs` de lá) para dentro deste.
//!
//! O bot do MoneyAPP era um cliente HTTP do back-end dele; aqui continua sendo: nada de banco,
//! tudo passa pelo back-end do TodoAPP (`/api/bot/money/*` e `/api/money/*`, ver `api.rs`).
//! O vínculo do Telegram é o do Todo (`/start <passe>` e `user_settings`), então aqui não há vínculo.
//!
//! Peças: `router` (entrada, chamada por `bot.rs`), `scenes` (fluxos passo a passo: registrar, anexar,
//! IA comprovante, ver e trocar categoria), `handlers` (dashboard, relatórios, empréstimos, próximos
//! lançamentos, voz), `cron` (aviso diário 08:00) e as ferramentas (`api`, `chart`, `format`, `jsdate`…).

pub mod api;
pub mod chart;
pub mod cron;
pub mod format;
pub mod handlers;
pub mod icons;
pub mod jsdate;
pub mod router;
pub mod scenes;
mod tg;
pub mod ui;
pub mod upcoming;

use std::collections::HashMap;
use std::sync::atomic::AtomicBool;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use teloxide::types::{CallbackQuery, Message};

use crate::config::Config;
use api::Api;
use scenes::Scene;

/// Quanto tempo a cache de `telegram_id → loginhub_id` vale (o "Desvincular" do app precisa pegar).
const TTL_USUARIO: Duration = Duration::from_secs(60);
/// Quanto tempo o botão "Transação por Voz" espera o áudio antes de desarmar.
const TTL_VOZ: Duration = Duration::from_secs(10 * 60);

/// Mensagem recebida, só com o que o financeiro lê.
#[derive(Debug, Clone, Default)]
pub struct Msg {
    pub id: i32,
    pub text: Option<String>,
    /// file_id da maior foto.
    pub photo: Option<String>,
    /// (file_id, mime_type)
    pub document: Option<(String, Option<String>)>,
    pub voice: Option<String>,
}

/// Callback de botão inline.
#[derive(Debug)]
pub struct Cb {
    pub id: String,
    pub data: String,
    /// Mensagem em que o botão estava (para `editMessageText`).
    pub message_id: Option<i32>,
    pub message_text: Option<String>,
    /// O Telegram só aceita uma resposta por callback: marca quando já respondemos.
    pub answered: AtomicBool,
}

/// Update normalizado (um dos dois campos é `Some`).
#[derive(Debug)]
pub struct Ev {
    pub chat_id: i64,
    pub from_id: i64,
    pub msg: Option<Msg>,
    pub cb: Option<Cb>,
}

impl Ev {
    pub fn from_message(m: &Message) -> Option<Ev> {
        let from = m.from.as_ref()?;
        Some(Ev {
            chat_id: m.chat.id.0,
            from_id: from.id.0 as i64,
            msg: Some(Msg {
                id: m.id.0,
                text: m.text().map(String::from),
                photo: m.photo().and_then(|p| p.last()).map(|p| p.file.id.0.clone()),
                document: m
                    .document()
                    .map(|d| (d.file.id.0.clone(), d.mime_type.as_ref().map(|t| t.to_string()))),
                voice: m.voice().map(|v| v.file.id.0.clone()),
            }),
            cb: None,
        })
    }

    pub fn from_callback(q: &CallbackQuery) -> Option<Ev> {
        let m = q.message.as_ref()?;
        Some(Ev {
            chat_id: m.chat().id.0,
            from_id: q.from.id.0 as i64,
            msg: None,
            cb: Some(Cb {
                id: q.id.0.clone(),
                data: q.data.clone()?,
                message_id: Some(m.id().0),
                message_text: m.regular_message().and_then(|m| m.text()).map(String::from),
                answered: AtomicBool::new(false),
            }),
        })
    }

    pub fn text(&self) -> Option<&str> {
        self.msg.as_ref().and_then(|m| m.text.as_deref())
    }

    pub fn cb_data(&self) -> Option<&str> {
        self.cb.as_ref().map(|c| c.data.as_str())
    }
}

fn travar<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Estado do financeiro dentro do `App` do bot.
pub struct Money {
    pub api: Api,
    /// Cena ativa por chat. Só é tocada sem `await` segurando o lock.
    scenes: Mutex<HashMap<i64, Scene>>,
    /// telegram_id → (loginhub_id, validade).
    usuarios: Mutex<HashMap<i64, (String, Instant)>>,
    /// Chats que apertaram "Transação por Voz": o próximo áudio vira lançamento, não tarefa.
    voz: Mutex<HashMap<i64, Instant>>,
    /// Arquivo das notificações desligadas (o mesmo do bot do Todo).
    arquivo_notificacoes: String,
}

impl Money {
    pub fn new(cfg: &Config, http: reqwest::Client) -> Self {
        Money {
            api: Api::new(cfg, http),
            scenes: Mutex::new(HashMap::new()),
            usuarios: Mutex::new(HashMap::new()),
            voz: Mutex::new(HashMap::new()),
            arquivo_notificacoes: cfg.disabled_notifications_file.clone(),
        }
    }

    // ── cenas ──────────────────────────────────────────────────────────────

    pub fn take_scene(&self, chat: i64) -> Option<Scene> {
        travar(&self.scenes).remove(&chat)
    }

    pub fn put_scene(&self, chat: i64, s: Scene) {
        travar(&self.scenes).insert(chat, s);
    }

    pub fn tem_cena(&self, chat: i64) -> bool {
        travar(&self.scenes).contains_key(&chat)
    }

    // ── voz ────────────────────────────────────────────────────────────────

    pub fn armar_voz(&self, chat: i64) {
        travar(&self.voz).insert(chat, Instant::now() + TTL_VOZ);
    }

    pub fn desarmar_voz(&self, chat: i64) {
        travar(&self.voz).remove(&chat);
    }

    /// Consome o "armado" do chat: `true` se o botão foi apertado há pouco.
    pub fn voz_armada(&self, chat: i64) -> bool {
        matches!(travar(&self.voz).remove(&chat), Some(validade) if validade > Instant::now())
    }

    // ── usuário ────────────────────────────────────────────────────────────

    /// `loginhub_id` do Telegram (cache curto; `None` sem vínculo).
    pub async fn user_id(&self, telegram_id: i64) -> Option<String> {
        if let Some((id, validade)) = travar(&self.usuarios).get(&telegram_id)
            && *validade > Instant::now()
        {
            return Some(id.clone());
        }
        match self.api.user_id_by_telegram(&telegram_id.to_string()).await {
            Ok(Some(id)) => {
                travar(&self.usuarios).insert(telegram_id, (id.clone(), Instant::now() + TTL_USUARIO));
                Some(id)
            }
            Ok(None) => {
                travar(&self.usuarios).remove(&telegram_id);
                None
            }
            Err(e) => {
                tracing::error!("erro ao consultar vínculo: {e}");
                None
            }
        }
    }

    // ── notificações (mesmo interruptor do bot do Todo) ────────────────────

    pub fn notificacao_ligada(&self, telegram_id: &str) -> bool {
        crate::notify::notificacao_ligada(&self.arquivo_notificacoes, telegram_id)
    }

    /// Alterna o interruptor; devolve `true` se ficou ligado.
    pub fn alternar_notificacao(&self, telegram_id: &str) -> bool {
        alternar_no_arquivo(&self.arquivo_notificacoes, telegram_id)
    }
}

/// Liga/desliga `telegram_id` na lista de desligados do arquivo (JSON `["123", …]`).
/// Devolve `true` se o aviso ficou ligado. Serializa a leitura-modifica-grava do processo.
pub fn alternar_no_arquivo(arquivo: &str, telegram_id: &str) -> bool {
    static TRAVA: Mutex<()> = Mutex::new(());
    let _g = travar(&TRAVA);
    let mut desligados: Vec<String> = std::fs::read_to_string(arquivo)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default();
    let ligado = match desligados.iter().position(|d| d == telegram_id) {
        Some(i) => {
            desligados.remove(i);
            true
        }
        None => {
            desligados.push(telegram_id.to_string());
            false
        }
    };
    desligados.sort();
    let json = serde_json::to_string(&desligados).unwrap_or_else(|_| "[]".into());
    if let Err(e) = std::fs::write(arquivo, json) {
        tracing::error!("não consegui gravar {arquivo}: {e}");
    }
    ligado
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn alterna_e_persiste() {
        let p = std::env::temp_dir().join(format!("dn-money-{}.json", std::process::id()));
        let arq = p.to_string_lossy().to_string();
        let _ = std::fs::remove_file(&p);
        assert!(crate::notify::notificacao_ligada(&arq, "1"));
        assert!(!alternar_no_arquivo(&arq, "1"));
        assert!(!crate::notify::notificacao_ligada(&arq, "1"));
        assert!(crate::notify::notificacao_ligada(&arq, "2"));
        assert!(alternar_no_arquivo(&arq, "1"));
        assert!(crate::notify::notificacao_ligada(&arq, "1"));
        let _ = std::fs::remove_file(&p);
    }
}
