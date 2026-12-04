use crate::app::App;
use crate::money::Ev;
use crate::money::api::texto;
use crate::money::format::{brl, esc_html, len16, nome_mes, pedacos};
use crate::money::icons;
use crate::money::jsdate;
use crate::money::ui::cb;
use crate::money::upcoming::{Upcoming, UpcomingResult, get_upcoming};
use chrono::{Datelike, NaiveDate};
use teloxide::types::{InlineKeyboardMarkup, ParseMode};

/// "\n🗓 <b>MÊS 05 • MAIO</b>\n" a partir de "2026-05".
pub fn cabecalho_mes(ano_mes: &str) -> Option<String> {
    let d = NaiveDate::parse_from_str(&format!("{ano_mes}-01"), "%Y-%m-%d").ok()?;
    Some(format!(
        "\n{} <b>MÊS {:02} • {}</b>\n",
        icons::CALENDAR_MONTH,
        d.month(),
        nome_mes(d.month()).to_uppercase()
    ))
}

/// Ícone do dia ("0️⃣5️⃣") ou o número cru.
pub fn icone_dia(iso: &str) -> String {
    let dia_norm = NaiveDate::parse_from_str(iso.get(..10).unwrap_or(""), "%Y-%m-%d")
        .map(|d| format!("{:02}", d.day()))
        .unwrap_or_else(|_| "Invalid Date".into());
    icons::dia(&dia_norm).unwrap_or(dia_norm)
}

fn selo(t: &Upcoming) -> String {
    let i = if t.is_credit_card {
        icons::CREDIT_CARD
    } else if t.is_subscription {
        icons::SUBSCRIPTION
    } else if t.is_loan {
        icons::LOAN
    } else if t.kind == "expense" {
        icons::EXPENSE
    } else {
        icons::INCOME
    };
    format!("{i} ")
}

/// Mensagem completa da lista de próximos lançamentos.
pub fn montar_mensagem(r: &UpcomingResult) -> (String, f64) {
    let total: f64 = r.items.iter().map(|t| t.amount).sum();
    let mut msg = format!(
        "{} <b>Próximos Lançamentos (30 dias)</b>\n\n{} <b>Total:</b> {}\n\n",
        icons::CALENDAR_TITLE,
        icons::BALANCES,
        brl(total)
    );
    let mut mes_atual = String::new();
    for t in &r.items {
        let mes = t.occurred_at.get(..7).unwrap_or("").to_string();
        if mes != mes_atual {
            mes_atual = mes.clone();
            if let Some(h) = cabecalho_mes(&mes) {
                msg += &h;
            }
        }
        let cat = t
            .category_id
            .as_ref()
            .and_then(|c| r.categorias.get(c))
            .map(|c| {
                format!(
                    " ({})",
                    esc_html(&texto(c.get("name").unwrap_or(&serde_json::Value::Null)))
                )
            })
            .unwrap_or_default();
        msg += &format!(
            "{} - {}{}{} <b>{}</b>\n",
            icone_dia(&t.occurred_at),
            selo(t),
            esc_html(&t.description),
            cat,
            brl(t.amount)
        );
    }
    (msg, total)
}

pub async fn show_upcoming(app: &App, ev: &Ev) -> anyhow::Result<()> {
    if let Err(e) = fluxo(app, ev).await {
        tracing::error!("próximos lançamentos: {e:#}");
        app.reply_plain(ev.chat_id, "Ocorreu um erro ao carregar os próximos lançamentos.")
            .await?;
    }
    Ok(())
}

async fn fluxo(app: &App, ev: &Ev) -> anyhow::Result<()> {
    let Some(id) = app.uid(ev).await else {
        app.reply_plain(ev.chat_id, "Seu usuário não está vinculado!").await?;
        return Ok(());
    };
    let mid = app
        .reply_plain(ev.chat_id, "⏳ Buscando próximos lançamentos...")
        .await?;

    let de = jsdate::set_hours(&jsdate::now_local(), 0, 0, 0);
    let ate = jsdate::add_month(&de);
    let ate = jsdate::set_hours(&ate, 23, 59, 59);
    let ate = ate + chrono::Duration::milliseconds(999);
    let (de_utc, ate_utc) = (jsdate::to_utc(&de), jsdate::to_utc(&ate));

    let r = get_upcoming(&app.money.api, &id, de_utc, ate_utc).await?;
    if r.items.is_empty() {
        app.edit(
            ev.chat_id,
            mid,
            &format!(
                "{} <b>Nenhum lançamento pendente pros próximos 30 dias.</b>",
                icons::CALENDAR_TITLE
            ),
            Some(ParseMode::Html),
            None,
        )
        .await?;
        return Ok(());
    }

    let (msg, total) = montar_mensagem(&r);
    if len16(&msg) > 4000 {
        app.edit(
            ev.chat_id,
            mid,
            &format!(
                "{} <b>Próximos Lançamentos (30 dias)</b>\n\n💰 <b>Total:</b> {}\n\n(A lista é muito longa, exibindo apenas as primeiras transações...)",
                icons::CALENDAR_TITLE,
                brl(total)
            ),
            Some(ParseMode::Html),
            None,
        )
        .await?;
        for p in pedacos(&msg, 4000) {
            app.reply_html(ev.chat_id, &p).await?;
        }
    } else {
        let ativa = app.money.notificacao_ligada(&ev.from_id.to_string());
        let kb = InlineKeyboardMarkup::new(vec![vec![cb(
            if ativa {
                "🔕 Desativar Notificações"
            } else {
                "🔔 Ativar Notificações"
            },
            "TOGGLE_NOTIFY",
        )]]);
        app.edit(ev.chat_id, mid, &msg, Some(ParseMode::Html), Some(kb)).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn item(desc: &str, amt: f64, kind: &str, data: &str) -> Upcoming {
        Upcoming {
            description: desc.into(),
            amount: amt,
            kind: kind.into(),
            occurred_at: data.into(),
            category_id: None,
            is_loan: false,
            is_credit_card: false,
            is_subscription: false,
        }
    }

    #[test]
    fn cabecalho() {
        assert_eq!(cabecalho_mes("2026-03").unwrap(), "\n🗓 <b>MÊS 03 • MARÇO</b>\n");
    }

    #[test]
    fn mensagem_agrupa_por_mes() {
        let mut cats = HashMap::new();
        cats.insert("c1".to_string(), serde_json::json!({"name": "Casa"}));
        let mut a = item("Aluguel <1>", -1000.0, "expense", "2026-12-05T12:00:00.000Z");
        a.category_id = Some("c1".into());
        let mut f = item("Fatura Nubank", -200.0, "expense", "2027-01-10T12:00:00.000Z");
        f.is_credit_card = true;
        let r = UpcomingResult {
            items: vec![a, f],
            categorias: cats,
        };
        let (msg, total) = montar_mensagem(&r);
        assert_eq!(total, -1200.0);
        assert!(msg.starts_with("🗓 <b>Próximos Lançamentos (30 dias)</b>\n\n💰 <b>Total:</b> R$ -1200.00\n\n"));
        assert!(msg.contains("\n🗓 <b>MÊS 12 • DEZEMBRO</b>\n0️⃣5️⃣ - 🔴 Aluguel &lt;1&gt; (Casa) <b>R$ -1000.00</b>\n"));
        assert!(msg.contains("🗓 <b>MÊS 01 • JANEIRO</b>\n1️⃣0️⃣ - 💳 Fatura Nubank <b>R$ -200.00</b>\n"));
    }
}
