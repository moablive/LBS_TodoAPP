//! Registro manual de despesa: comprovante → categoria → descrição → valor → conta → data → hora.

use super::{Flow, MD, grande_demais};
use crate::app::App;
use crate::money::Ev;
use crate::money::api::texto;
use crate::money::format::brl;
use crate::money::handlers::start::send_main_menu;
use crate::money::jsdate;
use crate::money::ui::{cancelar, cb, id_nome, pares, so_cancelar};
use base64::Engine;
use chrono::{NaiveDateTime, Timelike};
use serde_json::{Value, json};
use teloxide::types::{InlineKeyboardMarkup, ReplyMarkup};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Wait {
    #[default]
    None,
    CategoryChangePrompt,
    CategorySelection,
    Description,
}

#[derive(Debug, Default)]
pub struct State {
    cursor: u8,
    wait: Wait,
    category_id: Option<String>,
    receipt_b64: Option<String>,
    receipt_mime: Option<String>,
    desc: String,
    valor: f64,
    /// (id, nome, tipo)
    contas: Vec<(String, String, String)>,
    account_id: Option<String>,
    data: Option<NaiveDateTime>,
}

/// `^(\d{1,2})<sep>(\d{1,2})$`: dois números de 1 ou 2 dígitos separados por `sep`.
fn par_de_numeros(t: &str, sep: char) -> Option<(i32, i32)> {
    let (a, b) = t.split_once(sep)?;
    let ok = |x: &str| (1..=2).contains(&x.len()) && x.bytes().all(|c| c.is_ascii_digit());
    (ok(a) && ok(b)).then(|| (a.parse().unwrap_or(0), b.parse().unwrap_or(0)))
}

fn kb_pular() -> InlineKeyboardMarkup {
    InlineKeyboardMarkup::new(vec![vec![cb("⏭ Pular Comprovante", "skip_receipt")], cancelar()])
}

fn inline(k: InlineKeyboardMarkup) -> Option<ReplyMarkup> {
    Some(ReplyMarkup::InlineKeyboard(k))
}

pub async fn step(app: &App, ev: &Ev, st: &mut State) -> anyhow::Result<Flow> {
    match st.cursor {
        0 => passo0(app, ev, st).await,
        1 => passo1(app, ev, st).await,
        2 => passo2(app, ev, st).await,
        3 => passo3(app, ev, st).await,
        4 => passo4(app, ev, st).await,
        5 => passo5(app, ev, st).await,
        _ => passo6(app, ev, st).await,
    }
}

async fn passo0(app: &App, ev: &Ev, st: &mut State) -> anyhow::Result<Flow> {
    app.reply(
        ev.chat_id,
        "Registrando nova **Despesa**.\n\nEnvie a **FOTO/PDF** do comprovante ou clique no botão abaixo para pular (apenas para categoria Controle):",
        Some(MD),
        inline(kb_pular()),
    )
    .await?;
    st.cursor = 1;
    Ok(Flow::Stay)
}

async fn passo1(app: &App, ev: &Ev, st: &mut State) -> anyhow::Result<Flow> {
    let mut pulou = false;
    if ev.cb_data() == Some("skip_receipt") {
        app.answer_cb(ev, None).await;
        pulou = true;
    } else if let Some(m) = &ev.msg {
        let arquivo: Option<(String, String)> = if let Some(f) = &m.photo {
            Some((f.clone(), "image/jpeg".into()))
        } else {
            m.document.as_ref().map(|(f, mime)| {
                (
                    f.clone(),
                    mime.clone().unwrap_or_else(|| "application/octet-stream".into()),
                )
            })
        };
        match arquivo {
            Some((file_id, mime)) => {
                let bytes = app.download(&file_id).await?;
                if grande_demais(bytes.len()) {
                    app.reply(
                        ev.chat_id,
                        "Arquivo muito grande! O limite para comprovantes é de 5MB. Envie um arquivo menor ou pule:",
                        None,
                        inline(kb_pular()),
                    )
                    .await?;
                    return Ok(Flow::Stay);
                }
                st.receipt_b64 = Some(base64::engine::general_purpose::STANDARD.encode(&bytes));
                st.receipt_mime = Some(mime);
            }
            None => {
                if m.text.as_deref().is_some_and(|t| t.trim().starts_with('/')) {
                    return Ok(Flow::Stay);
                }
                app.reply(
                    ev.chat_id,
                    "Por favor, envie uma FOTO/PDF válida ou clique no botão para pular:",
                    None,
                    inline(kb_pular()),
                )
                .await?;
                return Ok(Flow::Stay);
            }
        }
    } else {
        return Ok(Flow::Stay);
    }

    let Some(id) = app.uid(ev).await else {
        app.reply_plain(ev.chat_id, "Seu usuário não está vinculado!").await?;
        return Ok(Flow::Leave);
    };
    let categorias = id_nome(&app.money.api.get("/categories?type=expense", &id).await?);
    let controle = categorias
        .iter()
        .find(|c| c.1.to_lowercase().contains("controle"))
        .or(categorias.first());
    let Some((cat_id, cat_nome)) = controle.cloned() else {
        app.reply_plain(
            ev.chat_id,
            "Nenhuma categoria de despesa encontrada. Crie uma pelo painel web primeiro.",
        )
        .await?;
        return Ok(Flow::Leave);
    };
    st.category_id = Some(cat_id);

    if pulou {
        st.wait = Wait::Description;
        app.edit_cb(
            ev,
            &format!("Comprovante: Pulado.\nCategoria padrão fixada em **{cat_nome}**.\n\nAgora digite a **DESCRIÇÃO** da transação.\nExemplo: `Mercado`"),
            Some(MD),
            Some(so_cancelar()),
        )
        .await?;
    } else {
        st.wait = Wait::CategoryChangePrompt;
        let prompt = if ev.cb.is_some() {
            "Comprovante: Pulado (Erro, não deveria cair aqui)."
        } else {
            "Comprovante: Recebido ✅"
        };
        let kb = InlineKeyboardMarkup::new(vec![
            vec![cb("Mudar Categoria", "change_category")],
            vec![cb("Manter Categoria", "keep_category")],
            cancelar(),
        ]);
        app.reply(
            ev.chat_id,
            &format!("{prompt}\nCategoria padrão definida como **{cat_nome}**.\n\nDeseja mudar a categoria?"),
            Some(MD),
            inline(kb),
        )
        .await?;
    }
    st.cursor = 2;
    Ok(Flow::Stay)
}

async fn passo2(app: &App, ev: &Ev, st: &mut State) -> anyhow::Result<Flow> {
    match st.wait {
        Wait::CategoryChangePrompt => {
            match ev.cb_data() {
                Some("keep_category") => {
                    app.answer_cb(ev, None).await;
                    app.edit_cb(
                        ev,
                        "Categoria mantida.\n\nAgora digite a **DESCRIÇÃO** da transação.\nExemplo: `Mercado`",
                        Some(MD),
                        Some(so_cancelar()),
                    )
                    .await?;
                    st.wait = Wait::Description;
                }
                Some("change_category") => {
                    app.answer_cb(ev, None).await;
                    if let Some(id) = app.uid(ev).await {
                        let cats = id_nome(&app.money.api.get("/categories?type=expense", &id).await?);
                        app.edit_cb(ev, "Escolha a nova categoria:", None, Some(pares(&cats, true)))
                            .await?;
                        st.wait = Wait::CategorySelection;
                    }
                }
                _ => {}
            }
            Ok(Flow::Stay)
        }
        Wait::CategorySelection => {
            if let Some(dados) = ev.cb_data() {
                app.answer_cb(ev, None).await;
                st.category_id = Some(dados.to_string());
                app.edit_cb(
                    ev,
                    "Categoria selecionada!\n\nAgora digite a **DESCRIÇÃO** da transação.\nExemplo: `Mercado`",
                    Some(MD),
                    Some(so_cancelar()),
                )
                .await?;
                st.wait = Wait::Description;
            }
            Ok(Flow::Stay)
        }
        Wait::Description => {
            let Some(t) = ev.text() else { return Ok(Flow::Stay) };
            let t = t.trim();
            if t.is_empty() || t.starts_with('/') {
                return Ok(Flow::Stay);
            }
            st.desc = t.to_string();
            app.reply(
                ev.chat_id,
                &format!("Descrição: {t}\n\nAgora digite o **VALOR**.\nExemplo: `150.50`"),
                Some(MD),
                inline(so_cancelar()),
            )
            .await?;
            st.cursor = 3;
            Ok(Flow::Stay)
        }
        Wait::None => Ok(Flow::Stay),
    }
}

/// `Number(texto.replace(',', '.'))`; `None` se não for número finito > 0.
pub fn parse_valor(t: &str) -> Option<f64> {
    let v: f64 = t.replacen(',', ".", 1).trim().parse().ok()?;
    (v.is_finite() && v > 0.0).then_some(v)
}

async fn passo3(app: &App, ev: &Ev, st: &mut State) -> anyhow::Result<Flow> {
    let Some(t) = ev.text() else { return Ok(Flow::Stay) };
    let t = t.trim();
    if t.starts_with('/') {
        return Ok(Flow::Stay);
    }
    let Some(valor) = parse_valor(t) else {
        app.reply(
            ev.chat_id,
            "Valor inválido! Por favor, digite um número maior que zero.\nExemplo: `150.50`",
            Some(MD),
            None,
        )
        .await?;
        return Ok(Flow::Stay);
    };
    st.valor = valor;
    let Some(id) = app.uid(ev).await else {
        app.reply_plain(ev.chat_id, "Seu usuário não está vinculado!").await?;
        return Ok(Flow::Leave);
    };
    let contas: Vec<(String, String, String)> = app
        .money
        .api
        .get("/accounts", &id)
        .await?
        .as_array()
        .map(|a| {
            a.iter()
                .map(|c| {
                    let g = |k: &str| texto(c.get(k).unwrap_or(&Value::Null));
                    (g("id"), g("name"), g("type"))
                })
                .collect()
        })
        .unwrap_or_default();
    st.contas = contas;
    if st.contas.is_empty() {
        app.reply_plain(
            ev.chat_id,
            "Você ainda não tem contas cadastradas no Não Te Esquece! Crie uma conta no painel web primeiro.",
        )
        .await?;
        return Ok(Flow::Leave);
    }
    let itens: Vec<(String, String)> = st.contas.iter().map(|c| (c.0.clone(), c.1.clone())).collect();
    app.reply(
        ev.chat_id,
        "Escolha a conta para esta transação:",
        None,
        inline(pares(&itens, true)),
    )
    .await?;
    st.cursor = 4;
    Ok(Flow::Stay)
}

async fn passo4(app: &App, ev: &Ev, st: &mut State) -> anyhow::Result<Flow> {
    let Some(dados) = ev.cb_data() else {
        if ev.text().is_some() {
            app.reply_plain(ev.chat_id, "Por favor, clique em um dos botões de CONTA acima.")
                .await?;
        }
        return Ok(Flow::Stay);
    };
    st.account_id = Some(dados.to_string());
    app.answer_cb(ev, None).await;
    let kb = InlineKeyboardMarkup::new(vec![
        vec![cb("Hoje", "date_today")],
        vec![cb("Ontem", "date_yesterday")],
        cancelar(),
    ]);
    app.edit_cb(ev, "Qual a data da transação?", None, Some(kb)).await?;
    app.reply(
        ev.chat_id,
        "Você também pode digitar no formato DD/MM (ex: 15/04).",
        None,
        inline(so_cancelar()),
    )
    .await?;
    st.cursor = 5;
    Ok(Flow::Stay)
}

/// Data digitada "DD/MM" aplicada sobre `agora` com a semântica de `setMonth` + `setDate` do JS.
pub fn aplicar_dd_mm(agora: &NaiveDateTime, dia: i32, mes: i32) -> NaiveDateTime {
    jsdate::set_date(&jsdate::set_month(agora, mes - 1), dia)
}

async fn passo5(app: &App, ev: &Ev, st: &mut State) -> anyhow::Result<Flow> {
    let mut data = jsdate::now_local();
    if let Some(dados) = ev.cb_data() {
        app.answer_cb(ev, None).await;
        if dados == "date_yesterday" {
            data = jsdate::add_days(&data, -1);
        }
    } else {
        let Some(t) = ev.text() else { return Ok(Flow::Stay) };
        let t = t.trim();
        if t.starts_with('/') {
            return Ok(Flow::Stay);
        }
        let Some((dia, mes)) = par_de_numeros(t, '/') else {
            let kb = InlineKeyboardMarkup::new(vec![
                vec![cb("Hoje", "date_today")],
                vec![cb("Ontem", "date_yesterday")],
                cancelar(),
            ]);
            app.reply(
                ev.chat_id,
                "Formato inválido. Digite DD/MM (ex: 15/04) ou clique num dos botões acima:",
                None,
                inline(kb),
            )
            .await?;
            return Ok(Flow::Stay);
        };
        data = aplicar_dd_mm(&data, dia, mes);
    }
    st.data = Some(data);

    let kb = InlineKeyboardMarkup::new(vec![vec![cb("Agora", "time_now")], cancelar()]);
    if ev.cb.is_some() {
        app.edit_cb(ev, "Qual o horário da transação?", None, Some(kb)).await?;
    } else {
        app.reply(ev.chat_id, "Qual o horário da transação?", None, inline(kb))
            .await?;
    }
    app.reply(
        ev.chat_id,
        "Você também pode digitar no formato HH:MM (ex: 14:30).",
        None,
        inline(so_cancelar()),
    )
    .await?;
    st.cursor = 6;
    Ok(Flow::Stay)
}

async fn passo6(app: &App, ev: &Ev, st: &mut State) -> anyhow::Result<Flow> {
    let mut data = st.data.unwrap_or_else(jsdate::now_local);
    let tem_cb = ev.cb.is_some();
    if let Some(dados) = ev.cb_data() {
        app.answer_cb(ev, None).await;
        if dados == "time_now" {
            let agora = jsdate::now_local();
            data = jsdate::set_hours(
                &data,
                i64::from(agora.hour()),
                i64::from(agora.minute()),
                i64::from(agora.second()),
            );
        }
    } else {
        let Some(t) = ev.text() else { return Ok(Flow::Stay) };
        let t = t.trim();
        if t.starts_with('/') {
            return Ok(Flow::Stay);
        }
        let Some((hora, minuto)) = par_de_numeros(t, ':') else {
            let kb = InlineKeyboardMarkup::new(vec![vec![cb("Agora", "time_now")], cancelar()]);
            app.reply(
                ev.chat_id,
                "Formato inválido. Digite HH:MM (ex: 14:30) ou clique em \"Agora\":",
                None,
                inline(kb),
            )
            .await?;
            return Ok(Flow::Stay);
        };
        data = jsdate::set_hours(&data, i64::from(hora), i64::from(minuto), 0);
    }

    let Some(id) = app.uid(ev).await else {
        if tem_cb {
            app.edit_cb(ev, "Seu usuário não está vinculado!", None, None).await?;
        } else {
            app.reply_plain(ev.chat_id, "Seu usuário não está vinculado!").await?;
        }
        return Ok(Flow::Leave);
    };

    let conta = st.contas.iter().find(|c| Some(&c.0) == st.account_id.as_ref());
    let nome_conta = conta.map(|c| c.1.as_str()).unwrap_or("Desconhecida").to_string();
    let tipo_conta = conta.map(|c| c.2.as_str()).unwrap_or("checking");

    let resultado: anyhow::Result<String> = async {
        let mut payload = json!({
            "description": st.desc,
            "amount": -st.valor,
            "type": "expense",
            "categoryId": st.category_id,
            "accountId": st.account_id,
            "occurredAt": jsdate::iso(&jsdate::to_utc(&data)),
            "status": if tipo_conta == "credit_card" { "pending" } else { "paid" },
        });
        if let (Some(b64), Some(mime)) = (&st.receipt_b64, &st.receipt_mime) {
            payload["receipt"] = json!({ "base64": b64, "mimeType": mime });
        }
        app.money.api.post("/transactions", &id, &payload).await?;
        Ok(format!(
            "✅ Sucesso!\n\nRegistrado no Não Te Esquece:\nTipo: Despesa\nConta: {nome_conta}\nData: {}\nHorário: {}\nDesc: {}\nValor: {}",
            data.format("%d/%m/%Y"),
            data.format("%H:%M"),
            st.desc,
            brl(st.valor)
        ))
    }
    .await;
    let msg = resultado.unwrap_or_else(|e| {
        tracing::error!("{e:#}");
        "Ocorreu um erro ao registrar a transação.".to_string()
    });
    if tem_cb {
        app.edit_cb(ev, &msg, None, None).await?;
    } else {
        app.reply_plain(ev.chat_id, &msg).await?;
    }
    send_main_menu(app, ev).await?;
    Ok(Flow::Leave)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;

    #[test]
    fn valores() {
        assert_eq!(parse_valor("150.50"), Some(150.5));
        assert_eq!(parse_valor("150,50"), Some(150.5));
        assert_eq!(parse_valor("0"), None);
        assert_eq!(parse_valor("-3"), None);
        assert_eq!(parse_valor("abc"), None);
        assert_eq!(parse_valor("inf"), None);
    }

    #[test]
    fn dd_mm_como_js() {
        let agora = NaiveDate::from_ymd_opt(2026, 12, 2)
            .unwrap()
            .and_hms_opt(10, 0, 0)
            .unwrap();
        assert_eq!(
            aplicar_dd_mm(&agora, 15, 4).date(),
            NaiveDate::from_ymd_opt(2026, 4, 15).unwrap()
        );
        // hoje 31/jan, digita 10/02: setMonth(1) rola para 3/mar e setDate(10) => 10/mar
        let a31 = NaiveDate::from_ymd_opt(2026, 1, 31)
            .unwrap()
            .and_hms_opt(10, 0, 0)
            .unwrap();
        assert_eq!(
            aplicar_dd_mm(&a31, 10, 2).date(),
            NaiveDate::from_ymd_opt(2026, 3, 10).unwrap()
        );
    }

    #[test]
    fn data_e_hora_digitadas() {
        assert_eq!(par_de_numeros("5/4", '/'), Some((5, 4)));
        assert_eq!(par_de_numeros("15-04", '/'), None);
        assert_eq!(par_de_numeros("14:30", ':'), Some((14, 30)));
        assert_eq!(par_de_numeros("123:30", ':'), None);
        assert_eq!(par_de_numeros("1:+3", ':'), None);
    }
}
