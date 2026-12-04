use crate::app::App;
use crate::money::Ev;
use crate::money::api::{num, texto};
use crate::money::chart::{Slice, render_chart_png};
use crate::money::format::brl;
use crate::money::handlers::reports::somar;
use serde_json::Value;
use teloxide::types::ParseMode;

fn campo<'a>(v: &'a Value, k: &str) -> &'a Value {
    v.get(k).unwrap_or(&Value::Null)
}

pub fn texto_dashboard(saldo: f64, receitas: f64, despesas: f64) -> String {
    format!(
        "🌐 <b>Dashboard Geral</b>\n\n💰 <b>Saldo Atual:</b> {}\n📈 <b>Receitas do Mês:</b> {}\n📉 <b>Despesas do Mês:</b> {}\n\n<i>Balanço do Mês: {}</i>",
        brl(saldo),
        brl(receitas),
        brl(despesas),
        brl(receitas - despesas)
    )
}

pub async fn show_dashboard(app: &App, ev: &Ev) -> anyhow::Result<()> {
    let Some(id) = app.uid(ev).await else {
        app.reply_plain(ev.chat_id, "Seu usuário não está vinculado!").await?;
        return Ok(());
    };
    let resumo = app.money.api.all_summaries(&id).await?;
    let dash = app.money.api.dashboard_summary(&id).await?;
    let (rec, desp) = somar(&resumo);
    let msg = texto_dashboard(num(campo(&dash, "currentBalance")), rec, desp);
    app.reply(ev.chat_id, &msg, Some(ParseMode::Html), None).await?;
    Ok(())
}

pub fn texto_cartoes(cards: &[Value]) -> String {
    let mut msg = String::from("💳 <b>Meus Cartões</b>\n\n");
    let mut total = 0.0;
    for c in cards {
        let saldo = num(campo(c, "currentBalance"));
        total += saldo;
        let limite = match campo(c, "creditLimit") {
            Value::Null => String::new(),
            l => format!(" (Limite: {})", brl(num(l))),
        };
        msg += &format!(
            "• <b>{}</b>\n  Fatura Atual: {}{}\n\n",
            texto(campo(c, "name")),
            brl(saldo),
            limite
        );
    }
    msg += &format!("<b>Total em Faturas:</b> {}", brl(total));
    msg
}

pub async fn show_cards(app: &App, ev: &Ev) -> anyhow::Result<()> {
    let Some(id) = app.uid(ev).await else {
        app.reply_plain(ev.chat_id, "Seu usuário não está vinculado!").await?;
        return Ok(());
    };
    let cards = app.money.api.cards_summary(&id).await?;
    if cards.is_empty() {
        app.reply_plain(ev.chat_id, "Você não possui cartões de crédito cadastrados.")
            .await?;
        return Ok(());
    }
    app.reply(ev.chat_id, &texto_cartoes(&cards), Some(ParseMode::Html), None)
        .await?;
    Ok(())
}

pub async fn show_balances(app: &App, ev: &Ev) -> anyhow::Result<()> {
    let Some(id) = app.uid(ev).await else {
        app.reply_plain(ev.chat_id, "Seu usuário não está vinculado!").await?;
        return Ok(());
    };
    let contas = app.money.api.accounts_summary(&id).await?;
    if contas.is_empty() {
        app.reply_plain(ev.chat_id, "Você não possui contas cadastradas.")
            .await?;
        return Ok(());
    }
    let fatias: Vec<Slice> = contas
        .iter()
        .map(|a| Slice {
            name: texto(campo(a, "name")),
            value: num(campo(a, "currentBalance")),
            color: None,
        })
        .collect();
    let png = tokio::task::spawn_blocking(move || render_chart_png(&fatias, "Saldos das Contas")).await??;
    match png {
        None => {
            app.reply_plain(
                ev.chat_id,
                "Nenhuma conta com saldo positivo ou zerado para exibir no momento.",
            )
            .await?;
        }
        Some(png) => {
            app.send_photo(ev.chat_id, png, "Aqui estão os saldos das suas contas.")
                .await?
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn dashboard_texto() {
        let t = texto_dashboard(100.0, 50.0, 20.0);
        assert!(t.contains("💰 <b>Saldo Atual:</b> R$ 100.00"));
        assert!(t.ends_with("<i>Balanço do Mês: R$ 30.00</i>"));
    }

    #[test]
    fn cartoes_com_e_sem_limite() {
        let t = texto_cartoes(&[
            json!({"name":"Nubank","currentBalance":120.5,"creditLimit":1000}),
            json!({"name":"Itaú","currentBalance":10,"creditLimit":null}),
        ]);
        assert!(t.contains("• <b>Nubank</b>\n  Fatura Atual: R$ 120.50 (Limite: R$ 1000.00)\n\n"));
        assert!(t.contains("• <b>Itaú</b>\n  Fatura Atual: R$ 10.00\n\n"));
        assert!(t.ends_with("<b>Total em Faturas:</b> R$ 130.50"));
    }
}
