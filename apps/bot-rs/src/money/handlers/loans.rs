use crate::app::App;
use crate::money::Ev;
use crate::money::api::{num, texto};
use crate::money::format::{brl, esc_html, len16, pedacos};
use crate::money::handlers::upcoming::{cabecalho_mes, icone_dia};
use crate::money::icons;
use crate::money::jsdate;
use crate::money::ui::cb;
use serde_json::Value;
use teloxide::types::{InlineKeyboardMarkup, ParseMode, ReplyMarkup};

/// Menu de empréstimos.
pub async fn show_loans(app: &App, ev: &Ev) -> anyhow::Result<()> {
    let kb = InlineKeyboardMarkup::new(vec![
        vec![cb("A Receber", "LOANS_given")],
        vec![cb("A Pagar", "LOANS_received")],
    ]);
    app.reply(
        ev.chat_id,
        "Qual tipo de empréstimo você quer ver?",
        None,
        Some(ReplyMarkup::InlineKeyboard(kb)),
    )
    .await?;
    Ok(())
}

fn campo<'a>(v: &'a Value, k: &str) -> &'a Value {
    v.get(k).unwrap_or(&Value::Null)
}

/// Mensagem da lista (itens já filtrados e ordenados por data).
pub fn montar_lista(label: &str, total: f64, itens: &[&Value]) -> String {
    let mut msg = format!(
        "{} <b>Empréstimos {label}</b>\n\n{} <b>Total:</b> {}\n\n",
        icons::CALENDAR_TITLE,
        icons::BALANCES,
        brl(total)
    );
    let mut mes_atual = String::new();
    for t in itens {
        let data = texto(campo(t, "date"));
        let mes = data.get(..7).unwrap_or("").to_string();
        if mes != mes_atual {
            mes_atual = mes.clone();
            if let Some(h) = cabecalho_mes(&mes) {
                msg += &h;
            }
        }
        msg += &format!(
            "{} - {} {} <b>{}</b>\n",
            icone_dia(&data),
            icons::LOAN,
            esc_html(&texto(campo(t, "description"))),
            brl(num(campo(t, "amount")))
        );
    }
    msg
}

pub async fn show_loan_list(app: &App, ev: &Ev, tipo: &str) -> anyhow::Result<()> {
    app.answer_cb(ev, None).await;
    let Some(id) = app.uid(ev).await else {
        app.edit_cb(ev, "Seu usuário não está vinculado!", None, None).await?;
        return Ok(());
    };
    let resumo = app.money.api.loans_summary(&id).await?;
    let vazio = vec![];
    let mut itens: Vec<&Value> = resumo
        .get("items")
        .and_then(Value::as_array)
        .unwrap_or(&vazio)
        .iter()
        .filter(|i| texto(campo(i, "type")) == tipo)
        .collect();
    itens.sort_by_key(|i| jsdate::parse(&texto(campo(i, "date"))).map(|d| d.timestamp_millis()));

    let label = if tipo == "given" { "A Receber" } else { "A Pagar" };
    let total = num(campo(
        &resumo,
        if tipo == "given" {
            "totalActiveAmountGiven"
        } else {
            "totalActiveAmountReceived"
        },
    ));

    if itens.is_empty() {
        app.edit_cb(
            ev,
            &format!("Você não possui empréstimos {} ativos.", label.to_lowercase()),
            None,
            None,
        )
        .await?;
        return Ok(());
    }
    let msg = montar_lista(label, total, &itens);
    if len16(&msg) > 4000 {
        app.edit_cb(
            ev,
            &format!(
                "{} <b>Empréstimos {label}</b>\n\n{} <b>Total:</b> {}\n\n(A lista é muito longa, exibindo apenas os primeiros...)",
                icons::CALENDAR_TITLE,
                icons::BALANCES,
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
        app.edit_cb(ev, &msg, Some(ParseMode::Html), None).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn lista_formata() {
        let a = json!({"date":"2026-12-05T00:00:00.000Z","description":"João & cia","amount":300});
        let m = montar_lista("A Receber", 300.0, &[&a]);
        assert!(m.starts_with("🗓 <b>Empréstimos A Receber</b>\n\n💰 <b>Total:</b> R$ 300.00\n\n"));
        assert!(m.contains("🗓 <b>MÊS 12 • DEZEMBRO</b>\n0️⃣5️⃣ - 🏦 João &amp; cia <b>R$ 300.00</b>\n"));
    }
}
