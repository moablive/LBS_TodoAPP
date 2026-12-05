//! Ver categoria: tipo → categoria → total do mês e últimas 5 movimentações.

use super::Flow;
use crate::app::App;
use crate::money::Ev;
use crate::money::api::{num, texto};
use crate::money::format::{brl, dmyt, esc_html};
use crate::money::ui::{cb, id_nome, pares};
use serde_json::Value;
use teloxide::types::{InlineKeyboardMarkup, ParseMode, ReplyMarkup};

#[derive(Debug, Default)]
pub struct State {
    cursor: u8,
}

pub async fn step(app: &App, ev: &Ev, st: &mut State) -> anyhow::Result<Flow> {
    match st.cursor {
        0 => {
            let kb = InlineKeyboardMarkup::new(vec![
                vec![cb("🟢 Receitas", "income"), cb("🔴 Despesas", "expense")],
                crate::money::ui::cancelar(),
            ]);
            app.reply(
                ev.chat_id,
                "Deseja ver categorias de Receita ou Despesa?",
                None,
                Some(ReplyMarkup::InlineKeyboard(kb)),
            )
            .await?;
            st.cursor = 1;
            Ok(Flow::Stay)
        }
        1 => passo1(app, ev, st).await,
        _ => passo2(app, ev).await,
    }
}

async fn passo1(app: &App, ev: &Ev, st: &mut State) -> anyhow::Result<Flow> {
    let Some(tipo) = ev.cb_data() else {
        return Ok(Flow::Stay);
    };
    if tipo != "income" && tipo != "expense" {
        return Ok(Flow::Stay);
    }
    app.answer_cb(ev, None).await;
    let Some(id) = app.uid(ev).await else {
        app.edit_cb(ev, "Seu usuário não está vinculado!", None, None).await?;
        return Ok(Flow::Leave);
    };
    let cats = id_nome(&app.money.api.get(&format!("/categories?type={tipo}"), &id).await?);
    if cats.is_empty() {
        app.edit_cb(
            ev,
            "Você ainda não tem categorias cadastradas no Não Te Esquece para esse tipo!",
            None,
            None,
        )
        .await?;
        return Ok(Flow::Leave);
    }
    let label = if tipo == "income" { "Receitas" } else { "Despesas" };
    app.edit_cb(
        ev,
        &format!("Mostrando suas categorias de {label}. Escolha uma para ver os detalhes:"),
        None,
        Some(pares(&cats, true)),
    )
    .await?;
    st.cursor = 2;
    Ok(Flow::Stay)
}

/// Texto do resumo da categoria (HTML).
pub fn texto_resumo(total: f64, transacoes: &[Value]) -> String {
    let mut msg = format!(
        "📊 <b>Resumo da Categoria (Mês Atual)</b>\n\n💰 <b>Total:</b> {}\n\n",
        brl(total)
    );
    if transacoes.is_empty() {
        msg += "Nenhuma transação nesta categoria neste mês.";
    } else {
        msg += "📝 <b>Últimas 5 movimentações:</b>\n";
        for t in transacoes {
            let g = |k: &str| t.get(k).unwrap_or(&Value::Null);
            msg += &format!(
                "- {} ({}) em {}\n",
                esc_html(&texto(g("description"))),
                brl(num(g("amount"))),
                dmyt(&texto(g("occurredAt")))
            );
        }
    }
    msg
}

async fn passo2(app: &App, ev: &Ev) -> anyhow::Result<Flow> {
    let Some(categoria) = ev.cb_data() else {
        return Ok(Flow::Stay);
    };
    app.answer_cb(ev, None).await;
    let Some(id) = app.uid(ev).await else {
        app.edit_cb(ev, "Seu usuário não está vinculado!", None, None).await?;
        return Ok(Flow::Leave);
    };
    let r = app.money.api.transactions_by_category(&id, categoria).await?;
    let total = num(r.get("total").unwrap_or(&Value::Null));
    let txs = r
        .get("transactions")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let kb = InlineKeyboardMarkup::new(vec![vec![cb(
        "🔗 Compartilhar Categoria",
        format!("share_{categoria}"),
    )]]);
    app.edit_cb(ev, &texto_resumo(total, &txs), Some(ParseMode::Html), Some(kb))
        .await?;
    Ok(Flow::Leave)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn resumo_com_e_sem_transacoes() {
        // SAFETY: só os testes de data leem TZ; remover uma variável ausente não corre risco.
        unsafe { std::env::remove_var("TZ") };
        let vazio = texto_resumo(0.0, &[]);
        assert!(vazio.ends_with("Nenhuma transação nesta categoria neste mês."));
        let t = texto_resumo(
            50.0,
            &[json!({"description":"A&B","amount":50,"occurredAt":"2026-12-02T15:04:00.000Z"})],
        );
        assert!(t.contains("- A&amp;B (R$ 50.00) em 02/12/2026 12:04\n"));
    }
}
