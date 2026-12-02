//! Varredor de lembretes de nota (`notes.remind_at`), por Web Push.
//!
//! Carimba `reminder_sent_at` SEMPRE, mesmo sem aparelho inscrito: sem isso quem
//! nunca ativou notificação teria a nota varrida a cada minuto para sempre, e no
//! dia em que ativasse receberia o lembrete velho na hora. A janela é curta
//! (1 h) para o primeiro deploy não disparar todo lembrete vencido do histórico.

use std::time::Duration;

use chrono::{DateTime, Utc};
use serde_json::json;

use crate::state::AppState;

const WINDOW: chrono::Duration = chrono::Duration::hours(1);

pub async fn scan(state: &AppState) -> Result<usize, sqlx::Error> {
    let now = Utc::now();
    let due: Vec<(String, String, String, DateTime<Utc>)> = sqlx::query_as(
        "SELECT id, user_id, title, remind_at FROM notes
         WHERE remind_at <= $1 AND remind_at > $2 AND deleted_at IS NULL
           AND (reminder_sent_at IS NULL OR reminder_sent_at < remind_at)
         LIMIT 200",
    )
    .bind(now)
    .bind(now - WINDOW)
    .fetch_all(&state.db)
    .await?;

    for (id, user_id, title, _) in &due {
        let payload = json!({ "title": "📝 Lembrete de nota", "body": title, "url": "/" });
        crate::push::send_to_user(state, user_id, payload.to_string().as_bytes()).await;
        sqlx::query("UPDATE notes SET reminder_sent_at = now() WHERE id = $1").bind(id).execute(&state.db).await?;
    }
    Ok(due.len())
}

/// Liga o varredor periódico (a cada minuto).
pub fn start(state: AppState) {
    if !state.config.push_configured() {
        tracing::info!("varredor de lembretes de nota desligado (VAPID ausente)");
        return;
    }
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_secs(60));
        loop {
            ticker.tick().await;
            if let Err(e) = scan(&state).await {
                tracing::error!(error = %e, "varredura de lembretes de nota falhou");
            }
        }
    });
}
