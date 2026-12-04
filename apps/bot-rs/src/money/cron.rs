//! Notificações de vencimento (equivale a `cron/notifications.ts`): todo dia às 08:00
//! avisa pelo Telegram o que vence hoje e o que vence em exatos 7 dias.
//!
//! Sem `tokio-cron-scheduler`: um laço dorme até o próximo 08:00 (fuso do bot), como o cron de lembretes do Todo.

use crate::app::App;
use crate::money::api::texto;
use crate::money::format::{brl, esc_html};
use crate::money::jsdate;
use crate::money::upcoming::{Upcoming, UpcomingResult, get_upcoming};
use chrono::{DateTime, NaiveTime, Utc};
use serde_json::Value;
use std::sync::Arc;
use std::time::Duration as StdDuration;
use teloxide::payloads::SendMessageSetters;
use teloxide::prelude::*;
use teloxide::types::ParseMode;

/// Texto do aviso de uma data (`None` se nada vence nela).
pub fn montar_aviso(
    nome: &str,
    itens: &[Upcoming],
    categorias: &std::collections::HashMap<String, Value>,
    data_alvo: &str,
    titulo: &str,
    data_txt: &str,
) -> Option<String> {
    let do_dia: Vec<&Upcoming> = itens
        .iter()
        .filter(|t| t.occurred_at.get(..10) == Some(data_alvo))
        .collect();
    if do_dia.is_empty() {
        return None;
    }
    let nome = nome.trim();
    let sujeito = if nome.is_empty() {
        "Você".to_string()
    } else {
        format!("{}, você", esc_html(nome))
    };
    let mut msg = format!("⚠️ <b>{titulo}</b> ⚠️\n\n{sujeito} tem lançamentos vencendo {data_txt}:\n\n");
    let mut total = 0.0;
    for t in do_dia {
        total += t.amount;
        let selo = if t.is_credit_card {
            "💳 "
        } else if t.is_subscription {
            "🔁 "
        } else if t.is_loan {
            "🏦 "
        } else if t.kind == "expense" {
            "🔴 "
        } else {
            "🟢 "
        };
        let cat = t
            .category_id
            .as_ref()
            .and_then(|c| categorias.get(c))
            .map(|c| format!(" ({})", texto(c.get("name").unwrap_or(&Value::Null))))
            .unwrap_or_default();
        msg += &format!(
            "- {selo}{}{}: <b>{}</b>\n",
            esc_html(&t.description),
            esc_html(&cat),
            brl(t.amount)
        );
    }
    msg += &format!("\n💰 <b>Total vencendo:</b> {}", brl(total));
    Some(msg)
}

async fn enviar(app: &App, telegram_id: &str, msg: &str, alvo: &str) {
    let Ok(chat) = telegram_id.parse::<i64>() else { return };
    match app
        .bot
        .send_message(ChatId(chat), msg)
        .parse_mode(ParseMode::Html)
        .await
    {
        Ok(_) => tracing::info!("✅ Notificação Telegram enviada para {telegram_id} ({alvo})"),
        Err(e) => tracing::error!("falha ao enviar notificação para {telegram_id}: {e}"),
    }
}

/// Uma rodada completa (separada do agendador para poder ser chamada em teste).
pub async fn rodar(app: &App) {
    tracing::info!("⏰ Executando Cron Job: Notificações de Vencimento (Hoje e 7 dias)...");
    let usuarios = match app.money.api.all_bot_users().await {
        Ok(u) => u,
        Err(e) => {
            tracing::error!("Erro no Cron Job de Notificações: {e}");
            return;
        }
    };
    if usuarios.is_empty() {
        return;
    }
    let de = jsdate::set_hours(&jsdate::now_local(), 0, 0, 0);
    let ate = jsdate::set_hours(&jsdate::add_days(&de, 8), 23, 59, 59) + chrono::Duration::milliseconds(999);
    let (de_utc, ate_utc) = (jsdate::to_utc(&de), jsdate::to_utc(&ate));
    let hoje_ymd = de_utc.format("%Y-%m-%d").to_string();
    let hoje_txt = format!("<b>HOJE</b> ({})", de.format("%d/%m/%Y"));
    let alvo = jsdate::add_days(&de, 7);
    let alvo_ymd = jsdate::to_utc(&alvo).format("%Y-%m-%d").to_string();
    let alvo_txt = format!("daqui a <b>exatos 7 dias</b> ({})", alvo.format("%d/%m/%Y"));

    for u in usuarios {
        let tg = texto(u.get("telegramId").unwrap_or(&Value::Null));
        if tg.is_empty() || !app.money.notificacao_ligada(&tg) {
            continue;
        }
        let id = texto(u.get("id").unwrap_or(&Value::Null));
        let nome = texto(u.get("displayName").unwrap_or(&Value::Null));
        match get_upcoming(&app.money.api, &id, de_utc, ate_utc).await {
            Ok(UpcomingResult { items, categorias }) => {
                if let Some(m) = montar_aviso(&nome, &items, &categorias, &alvo_ymd, "Aviso de Vencimento", &alvo_txt) {
                    enviar(app, &tg, &m, &alvo_ymd).await;
                }
                if let Some(m) = montar_aviso(&nome, &items, &categorias, &hoje_ymd, "Vencimentos de Hoje", &hoje_txt) {
                    enviar(app, &tg, &m, &hoje_ymd).await;
                }
            }
            Err(e) => tracing::error!("Erro ao processar notificações para usuário {id}: {e:#}"),
        }
    }
}

/// Hora do aviso diário (local, fuso do bot).
const HORA_DO_AVISO: u32 = 8;

/// Próximo 08:00 local depois de `agora` (em UTC).
pub fn proxima_execucao(agora: DateTime<Utc>) -> DateTime<Utc> {
    let local = jsdate::to_local(&agora);
    let hoje_8h = local
        .date()
        .and_time(NaiveTime::from_hms_opt(HORA_DO_AVISO, 0, 0).unwrap_or(NaiveTime::MIN));
    let alvo = if hoje_8h > local {
        hoje_8h
    } else {
        jsdate::add_days(&hoje_8h, 1)
    };
    jsdate::to_utc(&alvo)
}

/// Agenda a rodada diária às 08:00 (fuso do bot) numa tarefa em segundo plano.
pub fn iniciar(app: Arc<App>) {
    tokio::spawn(async move {
        tracing::info!("✅ Cron de vencimentos (financeiro) agendado para as 08:00 diárias (Avisos de Hoje e 7 dias).");
        loop {
            let agora = Utc::now();
            let espera = (proxima_execucao(agora) - agora)
                .to_std()
                .unwrap_or(StdDuration::from_secs(60));
            tokio::time::sleep(espera).await;
            rodar(&app).await;
            // Passa do segundo exato para a próxima volta não cair no mesmo 08:00.
            tokio::time::sleep(StdDuration::from_secs(1)).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn item(desc: &str, amt: f64, data: &str) -> Upcoming {
        Upcoming {
            description: desc.into(),
            amount: amt,
            kind: "expense".into(),
            occurred_at: data.into(),
            category_id: Some("c".into()),
            is_loan: false,
            is_credit_card: false,
            is_subscription: false,
        }
    }

    #[test]
    fn aviso_so_da_data_alvo() {
        let mut cats = HashMap::new();
        cats.insert("c".to_string(), serde_json::json!({"name":"Casa"}));
        let itens = vec![
            item("Luz", -100.0, "2026-12-09T12:00:00.000Z"),
            item("Água", -50.0, "2026-12-10T12:00:00.000Z"),
        ];
        let m = montar_aviso(
            "Ana",
            &itens,
            &cats,
            "2026-12-09",
            "Aviso de Vencimento",
            "daqui a <b>exatos 7 dias</b> (09/12/2026)",
        )
        .unwrap();
        assert_eq!(
            m,
            "⚠️ <b>Aviso de Vencimento</b> ⚠️\n\nAna, você tem lançamentos vencendo daqui a <b>exatos 7 dias</b> (09/12/2026):\n\n- 🔴 Luz (Casa): <b>R$ -100.00</b>\n\n💰 <b>Total vencendo:</b> R$ -100.00"
        );
        assert!(montar_aviso("", &itens, &cats, "2026-12-11", "t", "d").is_none());
        assert!(
            montar_aviso("", &itens, &cats, "2026-12-10", "t", "d")
                .unwrap()
                .contains("\n\nVocê tem lançamentos")
        );
    }

    #[test]
    fn proximo_aviso_e_as_8h_de_sao_paulo() {
        use chrono::TimeZone;
        // SAFETY: só os testes de data leem TZ; remover uma variável ausente não corre risco.
        unsafe { std::env::remove_var("TZ") };
        // 02/12/2026 10:00 UTC = 07:00 em SP: ainda dá tempo hoje (11:00 UTC).
        let antes = Utc.with_ymd_and_hms(2026, 12, 2, 10, 0, 0).unwrap();
        assert_eq!(
            proxima_execucao(antes),
            Utc.with_ymd_and_hms(2026, 12, 2, 11, 0, 0).unwrap()
        );
        // 12:00 UTC = 09:00 em SP: já passou, vai para amanhã.
        let depois = Utc.with_ymd_and_hms(2026, 12, 2, 12, 0, 0).unwrap();
        assert_eq!(
            proxima_execucao(depois),
            Utc.with_ymd_and_hms(2026, 12, 3, 11, 0, 0).unwrap()
        );
        // exatamente 08:00 local: a próxima é a de amanhã.
        let exato = Utc.with_ymd_and_hms(2026, 12, 2, 11, 0, 0).unwrap();
        assert_eq!(
            proxima_execucao(exato),
            Utc.with_ymd_and_hms(2026, 12, 3, 11, 0, 0).unwrap()
        );
        assert!(chrono::Duration::hours(24) >= proxima_execucao(exato) - exato);
    }
}
