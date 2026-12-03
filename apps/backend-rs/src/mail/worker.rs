//! Sincronização periódica das caixas e triagem das mensagens novas.
//!
//! Ordem de segurança: o cursor só avança depois que o lote foi gravado; repetir um lote é inofensivo
//! (chave única por conta/pasta/uidvalidity/uid).

use std::time::Duration;

use chrono::{NaiveDateTime, Utc};
use chrono_tz::Tz;
use sqlx::FromRow;

use super::imap::{self, ImapError, Target};
use super::{crypto, parse, triage};
use crate::state::AppState;

const FOLDER: &str = "INBOX";
const TRIAGE_BATCH: i64 = 20;
const MAX_TRIES: i32 = 3;
const RETENTION_DAYS: i64 = 180;

#[derive(Debug, FromRow)]
struct AccountToSync {
    id: String,
    user_id: String,
    imap_host: String,
    imap_port: i32,
    imap_user: String,
    secret_enc: String,
    sync_days: i32,
}

struct BusyGuard<'a> {
    state: &'a AppState,
    id: String,
}

impl<'a> BusyGuard<'a> {
    fn acquire(state: &'a AppState, id: &str) -> Option<Self> {
        let mut busy = state.mail_busy.lock().ok()?;
        busy.insert(id.to_string()).then(|| Self { state, id: id.to_string() })
    }
}

impl Drop for BusyGuard<'_> {
    fn drop(&mut self) {
        if let Ok(mut busy) = self.state.mail_busy.lock() {
            busy.remove(&self.id);
        }
    }
}

fn short(msg: &str) -> String {
    msg.chars().filter(|c| !c.is_control()).take(300).collect()
}

/// Sincroniza uma conta e registra o resultado na própria conta (`status`, `last_error`).
pub async fn sync_account(state: &AppState, account_id: &str) {
    let Some(_guard) = BusyGuard::acquire(state, account_id) else { return };
    match run_sync(state, account_id).await {
        Ok(n) => {
            if n > 0 {
                tracing::info!(account = account_id, novas = n, "e-mail sincronizado");
            }
            let _ = sqlx::query("UPDATE mail_accounts SET status = 'ok', last_error = NULL, last_sync_at = now() WHERE id = $1")
                .bind(account_id)
                .execute(&state.db)
                .await;
        }
        Err(e) => {
            tracing::warn!(account = account_id, erro = %e, "sincronização de e-mail falhou");
            let _ = sqlx::query("UPDATE mail_accounts SET status = 'error', last_error = $2 WHERE id = $1")
                .bind(account_id)
                .bind(short(&e))
                .execute(&state.db)
                .await;
        }
    }
}

async fn run_sync(state: &AppState, account_id: &str) -> Result<usize, String> {
    let key = state.config.mail_secret_key.as_ref().ok_or("módulo de e-mail desligado")?;
    let acc: AccountToSync = sqlx::query_as(
        "SELECT id, user_id, imap_host, imap_port, imap_user, secret_enc, sync_days FROM mail_accounts WHERE id = $1 AND enabled",
    )
    .bind(account_id)
    .fetch_optional(&state.db)
    .await
    .map_err(|e| e.to_string())?
    .ok_or("conta inexistente ou desligada")?;

    let password = crypto::decrypt(key, &acc.secret_enc)?;
    let target = Target {
        host: acc.imap_host.clone(),
        port: u16::try_from(acc.imap_port).map_err(|_| "porta inválida")?,
        user: acc.imap_user.clone(),
        password,
        test_plain: state.config.mail_test_plain_imap,
    };

    let cursor: Option<(i64, i64)> = sqlx::query_as("SELECT uidvalidity, last_uid FROM mail_cursors WHERE account_id = $1 AND folder = $2")
        .bind(&acc.id)
        .bind(FOLDER)
        .fetch_optional(&state.db)
        .await
        .map_err(|e| e.to_string())?;
    let cursor_u32 = cursor.map(|(v, l)| (u32::try_from(v).unwrap_or(0), u32::try_from(l).unwrap_or(0)));

    let batch = imap::fetch_new(&target, FOLDER, cursor_u32, i64::from(acc.sync_days), state.config.mail_max_per_sync)
        .await
        .map_err(|e: ImapError| e.to_string())?;

    if batch.reset && cursor.is_some() {
        // UIDVALIDITY mudou: os UIDs guardados não apontam mais para as mesmas mensagens.
        sqlx::query("DELETE FROM mail_messages WHERE account_id = $1 AND folder = $2 AND uidvalidity <> $3")
            .bind(&acc.id)
            .bind(FOLDER)
            .bind(i64::from(batch.uidvalidity))
            .execute(&state.db)
            .await
            .map_err(|e| e.to_string())?;
    }

    let rules = load_rules(state, &acc.user_id).await.map_err(|e| e.to_string())?;
    let mut inserted = 0usize;
    let mut max_uid = 0u32;
    for mail in &batch.mails {
        max_uid = max_uid.max(mail.uid);
        let Some(p) = parse::parse(&mail.raw) else { continue };
        let received = mail.internal_date.or(p.sent_at).unwrap_or_else(|| Utc::now().naive_utc());
        let (category, triage_state) = match triage::match_rules(&rules, &p.from_email) {
            triage::RuleHit::Ignore => (triage::CAT_NOISE, "done"),
            _ if p.is_bulk => (triage::CAT_NEWSLETTER, "done"),
            _ => ("pending", "pending"),
        };
        let res = sqlx::query(
            "INSERT INTO mail_messages (id, account_id, user_id, folder, uidvalidity, uid, message_id, from_name, from_email, to_text,
                                        subject, snippet, body_text, received_at, is_read, is_bulk, category, triage_state)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18)
             ON CONFLICT (account_id, folder, uidvalidity, uid) DO NOTHING",
        )
        .bind(uuid::Uuid::new_v4().to_string())
        .bind(&acc.id)
        .bind(&acc.user_id)
        .bind(FOLDER)
        .bind(i64::from(batch.uidvalidity))
        .bind(i64::from(mail.uid))
        .bind(&p.message_id)
        .bind(&p.from_name)
        .bind(&p.from_email)
        .bind(&p.to_text)
        .bind(&p.subject)
        .bind(&p.snippet)
        .bind(&p.body_text)
        .bind(received)
        .bind(mail.seen)
        .bind(p.is_bulk)
        .bind(category)
        .bind(triage_state)
        .execute(&state.db)
        .await
        .map_err(|e| e.to_string())?;
        inserted += usize::try_from(res.rows_affected()).unwrap_or(0);
    }

    // Primeira sincronização pegou só as mais recentes: o cursor vai ao topo. Nas seguintes, até onde processou.
    let new_last = if batch.reset { batch.highest_uid } else { max_uid.max(cursor_u32.map_or(0, |(_, l)| l)) };
    sqlx::query(
        "INSERT INTO mail_cursors (account_id, folder, uidvalidity, last_uid) VALUES ($1,$2,$3,$4)
         ON CONFLICT (account_id, folder) DO UPDATE SET uidvalidity = EXCLUDED.uidvalidity, last_uid = EXCLUDED.last_uid",
    )
    .bind(&acc.id)
    .bind(FOLDER)
    .bind(i64::from(batch.uidvalidity))
    .bind(i64::from(new_last))
    .execute(&state.db)
    .await
    .map_err(|e| e.to_string())?;
    Ok(inserted)
}

async fn load_rules(state: &AppState, user_id: &str) -> Result<Vec<triage::RuleRow>, sqlx::Error> {
    let rows: Vec<(String, String, String)> = sqlx::query_as("SELECT kind, match_type, pattern FROM mail_rules WHERE user_id = $1")
        .bind(user_id)
        .fetch_all(&state.db)
        .await?;
    Ok(rows.into_iter().map(|(kind, match_type, pattern)| triage::RuleRow { kind, match_type, pattern }).collect())
}

#[derive(Debug, FromRow)]
struct PendingMail {
    id: String,
    user_id: String,
    from_email: String,
    from_name: Option<String>,
    subject: String,
    body_text: String,
    triage_tries: i32,
}

/// Classifica as mensagens pendentes (uma de cada vez: o Ollama local é o gargalo). Devolve quantas processou.
pub async fn triage_pending(state: &AppState) -> usize {
    let rows: Vec<PendingMail> = match sqlx::query_as(
        "SELECT id, user_id, from_email, from_name, subject, body_text, triage_tries
           FROM mail_messages WHERE triage_state = 'pending' AND triage_tries < $1
          ORDER BY received_at DESC LIMIT $2",
    )
    .bind(MAX_TRIES)
    .bind(TRIAGE_BATCH)
    .fetch_all(&state.db)
    .await
    {
        Ok(r) => r,
        Err(e) => {
            tracing::error!(erro = %e, "triagem: leitura falhou");
            return 0;
        }
    };

    let tz: Tz = state.config.calendar_tz.parse().unwrap_or(chrono_tz::America::Sao_Paulo);
    let today = Utc::now().with_timezone(&tz).date_naive();
    let mut done = 0;
    for m in rows {
        let llm_on: bool = sqlx::query_scalar("SELECT llm_enabled FROM mail_settings WHERE user_id = $1")
            .bind(&m.user_id)
            .fetch_optional(&state.db)
            .await
            .ok()
            .flatten()
            .unwrap_or(true);
        let rules = load_rules(state, &m.user_id).await.unwrap_or_default();
        let hit = triage::match_rules(&rules, &m.from_email);

        let verdict = if !llm_on {
            Ok(triage::Verdict { category: triage::CAT_FYI, suggestion: None })
        } else if hit == triage::RuleHit::Ignore {
            Ok(triage::Verdict { category: triage::CAT_NOISE, suggestion: None })
        } else if triage::looks_like_injection(&format!("{} {}", m.subject, m.body_text)) {
            tracing::warn!(mensagem = %m.id, "e-mail com cara de injeção de prompt: não vai ao modelo");
            Ok(triage::Verdict { category: triage::CAT_FYI, suggestion: None })
        } else {
            let from = m.from_name.as_deref().map_or(m.from_email.clone(), |n| format!("{n} <{}>", m.from_email));
            let mail = triage::EmailForLlm { from: &from, subject: &m.subject, body: &m.body_text, vip: hit == triage::RuleHit::Vip };
            triage::ask_llm(&state.http, &state.config.ollama_url, &state.config.mail_llm_model, &mail, today)
                .await
                .map(|out| triage::validate(out, today))
        };

        match verdict {
            Ok(v) => {
                if save_verdict(state, &m, &v).await.is_ok() {
                    done += 1;
                }
            }
            Err(e) => {
                tracing::warn!(mensagem = %m.id, erro = %e, "triagem falhou, tenta de novo depois");
                let last = m.triage_tries + 1 >= MAX_TRIES;
                let _ = sqlx::query(
                    "UPDATE mail_messages SET triage_tries = triage_tries + 1,
                            triage_state = CASE WHEN $2 THEN 'error' ELSE triage_state END,
                            category = CASE WHEN $2 THEN 'fyi' ELSE category END
                      WHERE id = $1",
                )
                .bind(&m.id)
                .bind(last)
                .execute(&state.db)
                .await;
                // Ollama fora do ar: não adianta insistir nas outras agora.
                break;
            }
        }
    }
    done
}

async fn save_verdict(state: &AppState, m: &PendingMail, v: &triage::Verdict) -> Result<(), sqlx::Error> {
    let mut tx = state.db.begin().await?;
    sqlx::query("UPDATE mail_messages SET category = $2, triage_state = 'done' WHERE id = $1")
        .bind(&m.id)
        .bind(v.category)
        .execute(&mut *tx)
        .await?;
    if let Some(s) = &v.suggestion {
        sqlx::query(
            "INSERT INTO mail_suggestions (id, user_id, message_id, title, due_at, priority, summary, confidence)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8) ON CONFLICT (message_id) DO NOTHING",
        )
        .bind(uuid::Uuid::new_v4().to_string())
        .bind(&m.user_id)
        .bind(&m.id)
        .bind(&s.title)
        .bind(s.due_at)
        .bind(s.priority)
        .bind(&s.summary)
        .bind(s.confidence)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await
}

async fn tick(state: &AppState) {
    let ids: Vec<String> = sqlx::query_scalar("SELECT id FROM mail_accounts WHERE enabled ORDER BY last_sync_at NULLS FIRST")
        .fetch_all(&state.db)
        .await
        .unwrap_or_default();
    for id in ids {
        sync_account(state, &id).await;
    }
    while triage_pending(state).await > 0 {}
    let cutoff: NaiveDateTime = (Utc::now() - chrono::Duration::days(RETENTION_DAYS)).naive_utc();
    let _ = sqlx::query(
        "DELETE FROM mail_messages m WHERE m.received_at < $1
            AND NOT EXISTS (SELECT 1 FROM mail_suggestions s WHERE s.message_id = m.id AND s.status = 'pending')",
    )
    .bind(cutoff)
    .execute(&state.db)
    .await;
}

/// Liga o ciclo periódico. Sem `MAIL_SECRET_KEY` o módulo inteiro fica desligado.
pub fn start(state: AppState) {
    if state.config.mail_secret_key.is_none() {
        tracing::info!("módulo de e-mail desligado (MAIL_SECRET_KEY ausente)");
        return;
    }
    let every = Duration::from_secs(state.config.mail_sync_minutes * 60);
    tokio::spawn(async move {
        // Dá tempo do servidor subir antes da primeira rodada.
        tokio::time::sleep(Duration::from_secs(20)).await;
        loop {
            tick(&state).await;
            tokio::time::sleep(every).await;
        }
    });
}
