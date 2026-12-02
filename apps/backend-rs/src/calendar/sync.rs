//! Sincroniza calendários externos (.ics) materializando cada ocorrência como uma
//! tarefa comum — assim o evento entra no calendário, no Kanban, nos lembretes e
//! no bot sem caminho paralelo. O preço é manter a sync idempotente:
//!
//!  - a chave de cada ocorrência (`tasks.external_uid`) é estável entre syncs;
//!  - o que o usuário controla (concluir, sinalizar, prioridade, grupo) nunca é
//!    sobrescrito — só descrição/horário/duração/detalhes vêm do feed;
//!  - ocorrência que sumiu do feed é apagada; tarefa apagada à mão vira lápide
//!    (`calendar_ignored_events`) para não ressuscitar.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use chrono::{Duration as ChronoDuration, NaiveDateTime, Utc};
use chrono_tz::Tz;
use serde::Serialize;
use sqlx::PgPool;

use crate::calendar::fetch::fetch_ics_feed;
use crate::ics::{occurrence_details, parse_ics, ParseOptions};
use crate::models::CalendarSubscription;
use crate::state::AppState;
use crate::util::new_id;

const AGENDA_GROUP_NAME: &str = "📅 Agenda";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CalendarSyncResult {
    pub calendar_id: String,
    pub ok: bool,
    pub created: u32,
    pub updated: u32,
    pub deleted: u32,
    pub events: u32,
    pub truncated: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Garante um grupo destino para o calendário (reaproveita o "📅 Agenda").
pub async fn ensure_agenda_group(db: &PgPool, user_id: &str, color: Option<&str>) -> Result<String, sqlx::Error> {
    let groups: Vec<(String, String)> =
        sqlx::query_as(r#"SELECT id, name FROM task_groups WHERE user_id = $1 ORDER BY "order" ASC"#)
            .bind(user_id)
            .fetch_all(db)
            .await?;
    if let Some((id, _)) = groups.iter().find(|(_, name)| name == AGENDA_GROUP_NAME) {
        return Ok(id.clone());
    }
    let id = new_id();
    sqlx::query(r#"INSERT INTO task_groups (id, user_id, name, color, icon, "order") VALUES ($1,$2,$3,$4,'📅',$5)"#)
        .bind(&id)
        .bind(user_id)
        .bind(AGENDA_GROUP_NAME)
        .bind(color.filter(|c| !c.is_empty()).unwrap_or("#5b8cff"))
        .bind(groups.len() as i32)
        .execute(db)
        .await?;
    Ok(id)
}

/// Baixa o feed e reconcilia as tarefas do calendário. Nunca falha: o erro vai no resultado.
pub async fn sync_subscription(state: &AppState, sub: &CalendarSubscription) -> CalendarSyncResult {
    let mut result = CalendarSyncResult {
        calendar_id: sub.id.clone(),
        ok: false,
        created: 0,
        updated: 0,
        deleted: 0,
        events: 0,
        truncated: false,
        error: None,
    };

    match run(state, sub, &mut result).await {
        Ok(group_id) => {
            result.ok = true;
            let saved = sqlx::query(
                "UPDATE calendar_subscriptions SET last_sync_at = now(), last_status = 'ok', last_error = NULL, \
                 last_event_count = $2, group_id = $3 WHERE id = $1",
            )
            .bind(&sub.id)
            .bind(result.events as i32)
            .bind(group_id)
            .execute(&state.db)
            .await;
            if let Err(e) = saved {
                tracing::error!(calendar = %sub.id, error = %e, "não gravei o status da sync");
            }
        }
        Err(message) => {
            let message: String = message.chars().take(500).collect();
            tracing::error!(calendar = %sub.id, name = %sub.name, error = %message, "sync falhou");
            result.error = Some(message.clone());
            let _ = sqlx::query(
                "UPDATE calendar_subscriptions SET last_sync_at = now(), last_status = 'error', last_error = $2 WHERE id = $1",
            )
            .bind(&sub.id)
            .bind(message)
            .execute(&state.db)
            .await;
        }
    }
    result
}

async fn run(state: &AppState, sub: &CalendarSubscription, result: &mut CalendarSyncResult) -> Result<String, String> {
    let cfg = &state.config;
    let raw = fetch_ics_feed(cfg, &sub.url).await.map_err(|e| e.to_string())?;

    let tz: Tz = cfg.calendar_tz.parse().unwrap_or(chrono_tz::America::Sao_Paulo);
    let now = Utc::now();
    let opts = ParseOptions::new(
        tz,
        now - ChronoDuration::days(cfg.calendar_past_days),
        now + ChronoDuration::days(cfg.calendar_future_days),
    );
    let parsed = parse_ics(&raw, &opts);

    let db_err = |e: sqlx::Error| e.to_string();

    let ignored: HashSet<String> =
        sqlx::query_scalar("SELECT external_uid FROM calendar_ignored_events WHERE calendar_id = $1")
            .bind(&sub.id)
            .fetch_all(&state.db)
            .await
            .map_err(db_err)?
            .into_iter()
            .collect();

    type Existing = (String, String, Option<NaiveDateTime>, Option<i32>, Option<String>, Option<String>);
    let existing: Vec<Existing> = sqlx::query_as(
        "SELECT id, description, scheduled_at, duration_minutes, details, external_uid FROM tasks WHERE calendar_id = $1",
    )
    .bind(&sub.id)
    .fetch_all(&state.db)
    .await
    .map_err(db_err)?;
    let by_key: HashMap<&str, &Existing> =
        existing.iter().filter_map(|t| t.5.as_deref().map(|k| (k, t))).collect();

    let group_id = match &sub.group_id {
        Some(g) => g.clone(),
        None => ensure_agenda_group(&state.db, &sub.user_id, sub.color.as_deref()).await.map_err(db_err)?,
    };

    let mut tx = state.db.begin().await.map_err(db_err)?;
    let mut keep: HashSet<&str> = HashSet::new();

    for occ in &parsed.occurrences {
        if ignored.contains(&occ.key) {
            continue;
        }
        keep.insert(&occ.key);
        result.events += 1;

        let description: String = occ.summary.chars().take(500).collect();
        let details = occurrence_details(occ, 2000);
        let duration = occ.duration_minutes.clamp(1, 24 * 60) as i32;
        let start = occ.start.naive_utc();

        match by_key.get(occ.key.as_str()) {
            None => {
                // Corrida entre a sync agendada e a manual: o índice único
                // (calendar_id, external_uid) segura a segunda.
                sqlx::query(
                    "INSERT INTO tasks (id, user_id, description, scheduled_at, duration_minutes, details, group_id, \
                                        source, calendar_id, external_uid) \
                     VALUES ($1,$2,$3,$4,$5,$6,$7,'ics',$8,$9) ON CONFLICT DO NOTHING",
                )
                .bind(new_id())
                .bind(&sub.user_id)
                .bind(&description)
                .bind(start)
                .bind(duration)
                .bind(&details)
                .bind(&group_id)
                .bind(&sub.id)
                .bind(&occ.key)
                .execute(&mut *tx)
                .await
                .map_err(db_err)?;
                result.created += 1;
            }
            Some((id, cur_desc, cur_start, cur_duration, cur_details, _)) => {
                let changed = *cur_desc != description
                    || *cur_start != Some(start)
                    || *cur_duration != Some(duration)
                    || *cur_details != details;
                if changed {
                    // Só os campos que o feed manda; o resto continua sendo do usuário.
                    sqlx::query(
                        "UPDATE tasks SET description = $2, scheduled_at = $3, duration_minutes = $4, details = $5 WHERE id = $1",
                    )
                    .bind(id)
                    .bind(&description)
                    .bind(start)
                    .bind(duration)
                    .bind(&details)
                    .execute(&mut *tx)
                    .await
                    .map_err(db_err)?;
                    result.updated += 1;
                }
            }
        }
    }

    let stale: Vec<&String> =
        existing.iter().filter(|t| t.5.as_deref().is_none_or(|k| !keep.contains(k))).map(|t| &t.0).collect();
    if !stale.is_empty() {
        sqlx::query("DELETE FROM tasks WHERE id = ANY($1)")
            .bind(&stale)
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
        result.deleted = stale.len() as u32;
    }
    tx.commit().await.map_err(db_err)?;

    result.truncated = parsed.truncated;
    Ok(group_id)
}

const SUBSCRIPTION_COLUMNS: &str = "id, user_id, name, url, color, group_id, enabled, last_sync_at, last_status, \
                                    last_error, last_event_count, created_at";

/// Sincroniza todos os calendários ativos de um usuário.
pub async fn sync_user_calendars(state: &AppState, user_id: &str) -> Result<Vec<CalendarSyncResult>, sqlx::Error> {
    let subs = sqlx::query_as::<_, CalendarSubscription>(&format!(
        "SELECT {SUBSCRIPTION_COLUMNS} FROM calendar_subscriptions WHERE user_id = $1 AND enabled = true"
    ))
    .bind(user_id)
    .fetch_all(&state.db)
    .await?;
    let mut out = Vec::with_capacity(subs.len());
    for sub in &subs {
        out.push(sync_subscription(state, sub).await);
    }
    Ok(out)
}

static RUNNING: AtomicBool = AtomicBool::new(false);

/// Uma rodada em TODOS os calendários ativos (de todos os usuários).
pub async fn sync_all_calendars(state: &AppState) {
    // Uma rodada por vez: feed lento não empilha timers.
    if RUNNING.swap(true, Ordering::AcqRel) {
        return;
    }
    let subs = sqlx::query_as::<_, CalendarSubscription>(&format!(
        "SELECT {SUBSCRIPTION_COLUMNS} FROM calendar_subscriptions WHERE enabled = true"
    ))
    .fetch_all(&state.db)
    .await;

    match subs {
        Ok(subs) if !subs.is_empty() => {
            let (mut events, mut failed) = (0u32, 0u32);
            for sub in &subs {
                let r = sync_subscription(state, sub).await;
                events += r.events;
                if !r.ok {
                    failed += 1;
                }
            }
            tracing::info!(calendars = subs.len(), events, failed, "sync de calendários concluída");
        }
        Ok(_) => {}
        Err(e) => tracing::error!(error = %e, "não consegui listar os calendários"),
    }
    RUNNING.store(false, Ordering::Release);
}

/// Agendador periódico — chamado uma vez na subida do servidor.
pub fn start_scheduler(state: AppState) {
    let minutes = state.config.calendar_sync_minutes;
    if minutes == 0 {
        tracing::info!("sync de calendários externos desativada (CALENDAR_SYNC_MINUTES=0)");
        return;
    }
    tracing::info!(minutes, "sync de calendários externos ativa");
    tokio::spawn(async move {
        // Espera o processo estabilizar antes da primeira rodada.
        tokio::time::sleep(Duration::from_secs(30)).await;
        let mut ticker = tokio::time::interval(Duration::from_secs(minutes * 60));
        loop {
            ticker.tick().await;
            sync_all_calendars(&state).await;
        }
    });
}
