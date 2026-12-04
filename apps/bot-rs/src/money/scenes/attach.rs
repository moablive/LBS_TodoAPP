//! Anexar comprovante a uma das últimas transações da categoria Controle sem recibo (`/anexar`).

use super::{Flow, MD, grande_demais};
use crate::app::App;
use crate::money::Ev;
use crate::money::api::{num, texto};
use crate::money::ui::{cancelar, cb, main_menu, so_cancelar};
use base64::Engine;
use serde_json::{Value, json};
use teloxide::types::{InlineKeyboardMarkup, ReplyMarkup};

#[derive(Debug, Default)]
pub struct State {
    cursor: u8,
    tx_id: Option<String>,
}

fn menu(_app: &App) -> Option<ReplyMarkup> {
    Some(ReplyMarkup::Keyboard(main_menu()))
}

pub async fn step(app: &App, ev: &Ev, st: &mut State) -> anyhow::Result<Flow> {
    match st.cursor {
        0 => passo0(app, ev, st).await,
        1 => passo1(app, ev, st).await,
        _ => passo2(app, ev, st).await,
    }
}

async fn passo0(app: &App, ev: &Ev, st: &mut State) -> anyhow::Result<Flow> {
    let Some(id) = app.uid(ev).await else {
        app.reply(ev.chat_id, "Seu usuário não está vinculado!", None, menu(app))
            .await?;
        return Ok(Flow::Leave);
    };
    let txs = app.money.api.recent_without_receipt(&id, 10).await?;
    if txs.is_empty() {
        app.reply(
            ev.chat_id,
            "Nenhuma transação recente da categoria Controle 📊 sem comprovante foi encontrada.",
            None,
            menu(app),
        )
        .await?;
        return Ok(Flow::Leave);
    }
    let mut rows: Vec<Vec<_>> = txs
        .iter()
        .map(|tx| {
            let g = |k: &str| tx.get(k).unwrap_or(&Value::Null);
            vec![cb(
                format!("{} - R$ {:.2}", texto(g("description")), num(g("amount")).abs()),
                texto(g("id")),
            )]
        })
        .collect();
    rows.push(cancelar());
    app.reply(
        ev.chat_id,
        "Selecione a transação (Controle 📊) para anexar um comprovante:",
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
    app.answer_cb(ev, None).await;
    st.tx_id = Some(dados.to_string());
    app.edit_cb(
        ev,
        "Agora envie a **FOTO** ou **ARQUIVO** (PDF, imagem) do comprovante:",
        Some(MD),
        Some(so_cancelar()),
    )
    .await?;
    st.cursor = 2;
    Ok(Flow::Stay)
}

async fn passo2(app: &App, ev: &Ev, st: &mut State) -> anyhow::Result<Flow> {
    let Some(m) = &ev.msg else { return Ok(Flow::Stay) };
    let arquivo = if let Some(f) = &m.photo {
        Some((f.clone(), "image/jpeg".to_string()))
    } else {
        m.document.as_ref().map(|(f, mime)| {
            (
                f.clone(),
                mime.clone().unwrap_or_else(|| "application/octet-stream".into()),
            )
        })
    };
    let Some((file_id, mime)) = arquivo else {
        app.reply(
            ev.chat_id,
            "Formato não suportado. Por favor, envie uma foto ou documento (ex: PDF):",
            None,
            Some(ReplyMarkup::InlineKeyboard(so_cancelar())),
        )
        .await?;
        return Ok(Flow::Stay);
    };
    let bytes = app.download(&file_id).await?;
    if grande_demais(bytes.len()) {
        app.reply(
            ev.chat_id,
            "Arquivo muito grande! O limite para comprovantes é de 5MB.",
            None,
            menu(app),
        )
        .await?;
        return Ok(Flow::Leave);
    }
    let Some(id) = app.uid(ev).await else {
        app.reply(ev.chat_id, "Seu usuário não está vinculado!", None, menu(app))
            .await?;
        return Ok(Flow::Leave);
    };
    let base64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
    let tx = st.tx_id.clone().unwrap_or_default();
    app.money
        .api
        .patch(
            &format!("/transactions/{tx}"),
            &id,
            &json!({ "receipt": { "base64": base64, "mimeType": mime } }),
        )
        .await?;
    app.reply(ev.chat_id, "✅ Comprovante anexado com sucesso!", None, menu(app))
        .await?;
    Ok(Flow::Leave)
}
