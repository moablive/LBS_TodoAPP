//! Trocar a categoria de um lançamento do mês (só se ele já tiver comprovante).

use super::Flow;
use crate::app::App;
use crate::money::Ev;
use crate::money::api::{num, texto};
use crate::money::format::{brl, trunca16};
use crate::money::handlers::start::send_main_menu;
use crate::money::jsdate;
use crate::money::ui::{cancelar, cb, id_nome, pares};
use chrono::Datelike;
use serde_json::{Value, json};
use teloxide::types::{InlineKeyboardMarkup, ReplyMarkup};

#[derive(Debug, Default)]
pub struct State {
    cursor: u8,
    transaction_id: Option<String>,
}

pub async fn step(app: &App, ev: &Ev, st: &mut State) -> anyhow::Result<Flow> {
    match st.cursor {
        0 => passo0(app, ev, st).await,
        1 => passo1(app, ev, st).await,
        _ => passo2(app, ev, st).await,
    }
}

/// Rótulo do botão: `[dd] descrição - R$ x`, cortado em 60 unidades.
pub fn rotulo(dia: u32, descricao: &str, valor: f64) -> String {
    let texto = format!("[{dia:02}] {descricao} - {}", brl(valor));
    if texto.encode_utf16().count() > 60 {
        format!("{}...", trunca16(&texto, 57))
    } else {
        texto
    }
}

async fn passo0(app: &App, ev: &Ev, st: &mut State) -> anyhow::Result<Flow> {
    let Some(id) = app.uid(ev).await else {
        app.reply_plain(ev.chat_id, "Seu usuário não está vinculado!").await?;
        return Ok(Flow::Leave);
    };
    let agora = jsdate::now_local();
    let mes = format!("{}-{:02}", agora.year(), agora.month());
    let transacoes = match app
        .money
        .api
        .get(&format!("/transactions?month={mes}&limit=80"), &id)
        .await
    {
        Ok(v) => v.as_array().cloned().unwrap_or_default(),
        Err(e) => {
            tracing::error!("{e:#}");
            app.reply_plain(ev.chat_id, "Ocorreu um erro ao buscar suas transações.")
                .await?;
            return Ok(Flow::Leave);
        }
    };
    if transacoes.is_empty() {
        app.reply(
            ev.chat_id,
            "Você não tem lançamentos neste mês.",
            None,
            Some(ReplyMarkup::Keyboard(crate::money::ui::main_menu())),
        )
        .await?;
        return Ok(Flow::Leave);
    }
    let mut rows = Vec::new();
    for t in &transacoes {
        let g = |k: &str| t.get(k).unwrap_or(&Value::Null);
        let dia = jsdate::parse(&texto(g("occurredAt")))
            .map(|d| jsdate::to_local(&d).day())
            .unwrap_or(0);
        let label = rotulo(dia, &texto(g("description")), num(g("amount")));
        let tem = if g("hasReceipt").as_bool().unwrap_or(false) || g("hasReceipt").as_i64().unwrap_or(0) != 0 {
            '1'
        } else {
            '0'
        };
        rows.push(vec![cb(
            label,
            format!("CHCAT_{}_{}_{}", texto(g("id")), texto(g("type")), tem),
        )]);
    }
    rows.push(cancelar());
    app.reply(
        ev.chat_id,
        "Selecione o lançamento deste mês para trocar a categoria:",
        None,
        Some(ReplyMarkup::InlineKeyboard(InlineKeyboardMarkup::new(rows))),
    )
    .await?;
    st.cursor = 1;
    Ok(Flow::Stay)
}

async fn passo1(app: &App, ev: &Ev, st: &mut State) -> anyhow::Result<Flow> {
    let Some(dados) = ev.cb_data() else {
        return Ok(Flow::Stay);
    };
    if dados == "cancel_wizard" {
        app.answer_cb(ev, None).await;
        app.edit_cb(ev, "Operação cancelada.", None, None).await?;
        send_main_menu(app, ev).await?;
        return Ok(Flow::Leave);
    }
    let Some(resto) = dados.strip_prefix("CHCAT_") else {
        return Ok(Flow::Stay);
    };
    let partes: Vec<&str> = resto.split('_').collect();
    let (tx_id, tx_tipo, tem_recibo) = (
        partes.first().copied().unwrap_or(""),
        partes.get(1).copied().unwrap_or(""),
        partes.get(2).copied().unwrap_or(""),
    );
    app.answer_cb(ev, None).await;

    if tem_recibo == "0" {
        app.edit_cb(
            ev,
            "⚠️ Este lançamento não possui comprovante!\n\nPara manter a organização, não é possível trocar a categoria de um lançamento sem comprovante. Use o comando /anexar primeiro!",
            None,
            None,
        )
        .await?;
        send_main_menu(app, ev).await?;
        return Ok(Flow::Leave);
    }
    let Some(id) = app.uid(ev).await else {
        return Ok(Flow::Leave);
    };
    st.transaction_id = Some(tx_id.to_string());

    let cats = match app.money.api.get(&format!("/categories?type={tx_tipo}"), &id).await {
        Ok(v) => id_nome(&v),
        Err(e) => {
            tracing::error!("{e:#}");
            app.edit_cb(ev, "Erro ao buscar categorias.", None, None).await?;
            return Ok(Flow::Leave);
        }
    };
    if cats.is_empty() {
        app.edit_cb(
            ev,
            &format!(
                "Você não tem categorias do tipo {} cadastradas.",
                if tx_tipo == "income" { "Receita" } else { "Despesa" }
            ),
            None,
            None,
        )
        .await?;
        return Ok(Flow::Leave);
    }
    app.edit_cb(
        ev,
        "Escolha a nova categoria para a transação:",
        Some(super::MD),
        Some(pares(&cats, true)),
    )
    .await?;
    st.cursor = 2;
    Ok(Flow::Stay)
}

async fn passo2(app: &App, ev: &Ev, st: &mut State) -> anyhow::Result<Flow> {
    let Some(dados) = ev.cb_data() else {
        return Ok(Flow::Stay);
    };
    if dados == "cancel_wizard" {
        app.answer_cb(ev, None).await;
        app.edit_cb(ev, "Operação cancelada.", None, None).await?;
        send_main_menu(app, ev).await?;
        return Ok(Flow::Leave);
    }
    app.answer_cb(ev, None).await;
    let (Some(id), Some(tx)) = (app.uid(ev).await, st.transaction_id.clone()) else {
        return Ok(Flow::Leave);
    };
    match app
        .money
        .api
        .patch(&format!("/transactions/{tx}"), &id, &json!({ "categoryId": dados }))
        .await
    {
        Ok(_) => {
            app.edit_cb(ev, "✅ Categoria da transação atualizada com sucesso!", None, None)
                .await?
        }
        Err(e) => {
            tracing::error!("Erro ao trocar categoria: {e:#}");
            app.edit_cb(ev, "Ocorreu um erro ao salvar a nova categoria.", None, None)
                .await?;
        }
    }
    send_main_menu(app, ev).await?;
    Ok(Flow::Leave)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotulo_curto_e_longo() {
        assert_eq!(rotulo(5, "Mercado", -12.5), "[05] Mercado - R$ -12.50");
        let longo = rotulo(5, &"x".repeat(80), 1.0);
        assert_eq!(longo.encode_utf16().count(), 60);
        assert!(longo.ends_with("..."));
    }
}
