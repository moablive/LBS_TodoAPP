//! IA Comprovante: foto → Ollama (visão) extrai os dados → conta → confirmação → salva com o recibo.

use super::{Flow, MD};
use crate::app::App;
use crate::money::Ev;
use crate::money::api::{num, texto};
use crate::money::format::brl;
use crate::money::handlers::start::send_main_menu;
use crate::money::jsdate;
use crate::money::ui::{cb, id_nome, pares, so_cancelar};
use base64::Engine;
use chrono::{Datelike, Utc};
use serde_json::{Value, json};
use teloxide::types::{InlineKeyboardMarkup, ReplyMarkup};

#[derive(Debug, Default, Clone)]
pub struct Extraido {
    pub valor: f64,
    pub tipo: String,
    pub descricao: String,
    /// YYYY-MM-DD
    pub data: String,
    pub categoria_nome: String,
}

#[derive(Debug, Default)]
pub struct State {
    cursor: u8,
    receipt_b64: Option<String>,
    tipo: String,
    valor: f64,
    desc: String,
    category_id: Option<String>,
    contas: Vec<(String, String)>,
    categorias: Vec<(String, String)>,
    extraido: Extraido,
    account_id: Option<String>,
}

fn inline(k: InlineKeyboardMarkup) -> Option<ReplyMarkup> {
    Some(ReplyMarkup::InlineKeyboard(k))
}

pub async fn step(app: &App, ev: &Ev, st: &mut State) -> anyhow::Result<Flow> {
    match st.cursor {
        0 => {
            app.reply(
                ev.chat_id,
                "📸 **Leitura Inteligente (IA)**\n\nEnvie a **FOTO** do comprovante (PIX, nota fiscal, recibo). A nossa IA vai analisar e extrair os dados automaticamente.",
                Some(MD),
                inline(so_cancelar()),
            )
            .await?;
            st.cursor = 1;
            Ok(Flow::Stay)
        }
        1 => passo1(app, ev, st).await,
        2 => passo2(app, ev, st).await,
        _ => passo3(app, ev, st).await,
    }
}

/// Prompt de visão (idêntico ao do Node).
pub fn montar_prompt(despesas: &str, receitas: &str, hoje: &str, ano: i32) -> String {
    format!(
        "Analise a imagem deste comprovante/recibo.\nExtraia as informações rigorosamente neste formato JSON:\n{{\n  \"valor\": <numero, ex: 15.50>,\n  \"tipo\": <\"expense\" para pagamentos feitos ou \"income\" para recebimentos>,\n  \"descricao\": <\"breve descrição ou nome do estabelecimento\">,\n  \"data\": <\"YYYY-MM-DD\" da transação>,\n  \"categoriaNome\": <\"Escolha o nome mais apropriado desta lista se for expense: [{despesas}] ou desta lista se for income: [{receitas}]\">\n}}\nHoje é {hoje} (fuso America/Sao_Paulo).\nIMPORTANTE sobre a data: use o ano/mês/dia exatos mostrados no comprovante. Se o comprovante mostrar a data SEM o ano (ex: apenas \"17/08\"), assuma o ANO ATUAL ({ano}) — NUNCA invente ou assuma um ano passado como 2023. Se a imagem não tiver nenhuma data visível, use hoje ({hoje}).\nRetorne APENAS o JSON válido, sem NENHUM texto adicional ou markdown de código."
    )
}

/// `String(v || fallback)` do JS.
fn ou(v: &Value, fallback: &str) -> String {
    match v {
        Value::Null | Value::Bool(false) => fallback.to_string(),
        Value::String(s) if s.is_empty() => fallback.to_string(),
        Value::Number(n) if n.as_f64() == Some(0.0) => fallback.to_string(),
        other => texto(other),
    }
}

/// Tira ```json ... ``` da resposta do modelo e interpreta o JSON.
pub fn interpretar(resposta: &str) -> anyhow::Result<Extraido> {
    let mut s = resposta.trim().to_string();
    if s.is_empty() {
        anyhow::bail!("Resposta vazia da IA.");
    }
    if let Some(r) = s.strip_prefix("```") {
        let r = if r.get(..4).is_some_and(|x| x.eq_ignore_ascii_case("json")) {
            &r[4..]
        } else {
            r
        };
        s = r.to_string();
    }
    if let Some(r) = s.strip_suffix("```") {
        s = r.to_string();
    }
    let v: Value = serde_json::from_str(s.trim())?;
    let g = |k: &str| v.get(k).cloned().unwrap_or(Value::Null);
    Ok(Extraido {
        valor: num(&g("valor")),
        tipo: if g("tipo").as_str() == Some("income") {
            "income".into()
        } else {
            "expense".into()
        },
        descricao: ou(&g("descricao"), "Desconhecido"),
        data: ou(&g("data"), &Utc::now().format("%Y-%m-%d").to_string()),
        categoria_nome: ou(&g("categoriaNome"), ""),
    })
}

async fn ler_com_ia(app: &App, base64: &str, despesas: &str, receitas: &str) -> anyhow::Result<Extraido> {
    let agora = jsdate::now_local();
    let hoje = agora.format("%Y-%m-%d").to_string();
    let prompt = montar_prompt(despesas, receitas, &hoje, agora.year());
    let res = app
        .http
        .post(format!("{}/api/generate", app.cfg.ollama_url))
        .json(&json!({
            "model": app.cfg.ollama_model,
            "prompt": prompt,
            "images": [base64],
            "stream": false,
            "format": "json",
        }))
        .send()
        .await?;
    if !res.status().is_success() {
        anyhow::bail!(
            "Ollama API error: {} {}",
            res.status().as_u16(),
            res.status().canonical_reason().unwrap_or("")
        );
    }
    let dados: Value = res.json().await?;
    interpretar(dados.get("response").and_then(Value::as_str).unwrap_or(""))
}

async fn passo1(app: &App, ev: &Ev, st: &mut State) -> anyhow::Result<Flow> {
    if ev.cb_data() == Some("cancel_wizard") {
        app.answer_cb(ev, None).await;
        app.edit_cb(ev, "Operação cancelada.", None, None).await?;
        send_main_menu(app, ev).await?;
        return Ok(Flow::Leave);
    }
    let Some(foto) = ev.msg.as_ref().and_then(|m| m.photo.clone()) else {
        app.reply(
            ev.chat_id,
            "Por favor, envie uma **FOTO** do comprovante.",
            Some(MD),
            inline(so_cancelar()),
        )
        .await?;
        return Ok(Flow::Stay);
    };
    let processando = app
        .reply_plain(
            ev.chat_id,
            "⏳ Analisando imagem com a IA... Isso pode levar alguns segundos.",
        )
        .await?;

    let resultado: anyhow::Result<Flow> = async {
        let bytes = app.download(&foto).await?;
        let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
        st.receipt_b64 = Some(b64.clone());

        let Some(id) = app.uid(ev).await else {
            app.reply_plain(ev.chat_id, "Seu usuário não está vinculado!").await?;
            return Ok(Flow::Leave);
        };
        let despesas = id_nome(&app.money.api.get("/categories?type=expense", &id).await?);
        let receitas = id_nome(&app.money.api.get("/categories?type=income", &id).await?);
        let nomes = |l: &[(String, String)]| l.iter().map(|c| c.1.clone()).collect::<Vec<_>>().join(", ");

        let ex = ler_com_ia(app, &b64, &nomes(&despesas), &nomes(&receitas)).await?;
        st.tipo = ex.tipo.clone();
        st.valor = ex.valor;
        st.desc = ex.descricao.clone();
        let todas = if st.tipo == "expense" { despesas } else { receitas };
        let achada = todas
            .iter()
            .find(|c| c.1.to_lowercase() == ex.categoria_nome.to_lowercase())
            .or(todas.first());
        st.category_id = achada.map(|c| c.0.clone());
        st.categorias = todas;
        st.extraido = ex;

        let contas = id_nome(&app.money.api.get("/accounts", &id).await?);
        st.contas = contas;
        let _ = app.delete_message(ev.chat_id, processando).await;

        match st.contas.len() {
            1 => {
                st.account_id = Some(st.contas[0].0.clone());
                mostrar_confirmacao(app, ev, st).await?;
                Ok(Flow::Stay)
            }
            0 => {
                app.reply_plain(ev.chat_id, "Você ainda não tem contas cadastradas no Não Te Esquece!")
                    .await?;
                Ok(Flow::Leave)
            }
            _ => {
                app.reply(
                    ev.chat_id,
                    "🏦 A IA extraiu os dados! Escolha em qual **Conta** registrar:",
                    None,
                    inline(pares(&st.contas, true)),
                )
                .await?;
                st.cursor = 2;
                Ok(Flow::Stay)
            }
        }
    }
    .await;

    match resultado {
        Ok(f) => Ok(f),
        Err(e) => {
            tracing::error!("Erro na IA: {e:#}");
            let _ = app.delete_message(ev.chat_id, processando).await;
            app.reply(
                ev.chat_id,
                "Falha ao processar a imagem com a IA. Tente novamente ou use o registro manual.",
                None,
                inline(so_cancelar()),
            )
            .await?;
            Ok(Flow::Stay)
        }
    }
}

async fn passo2(app: &App, ev: &Ev, st: &mut State) -> anyhow::Result<Flow> {
    if ev.cb_data() == Some("cancel_wizard") {
        app.answer_cb(ev, None).await;
        app.edit_cb(ev, "Operação cancelada.", None, None).await?;
        send_main_menu(app, ev).await?;
        return Ok(Flow::Leave);
    }
    let Some(dados) = ev.cb_data() else {
        return Ok(Flow::Stay);
    };
    st.account_id = Some(dados.to_string());
    app.answer_cb(ev, None).await;
    if let Some(m) = ev.cb.as_ref().and_then(|c| c.message_id) {
        let _ = app.delete_message(ev.chat_id, m).await;
    }
    mostrar_confirmacao(app, ev, st).await?;
    Ok(Flow::Stay)
}

/// "YYYY-MM-DD" → "DD/MM/YYYY" (se não casar, devolve como veio).
pub fn data_br(d: &str) -> String {
    let p: Vec<&str> = d.split('-').collect();
    match p.as_slice() {
        [y, m, dia, ..] if !y.is_empty() && !m.is_empty() && !dia.is_empty() => format!("{dia}/{m}/{y}"),
        _ => d.to_string(),
    }
}

pub fn texto_resumo(st: &State) -> String {
    let conta = st
        .contas
        .iter()
        .find(|c| Some(&c.0) == st.account_id.as_ref())
        .map(|c| c.1.as_str())
        .unwrap_or("Desconhecida");
    let cat = st
        .categorias
        .iter()
        .find(|c| Some(&c.0) == st.category_id.as_ref())
        .map(|c| c.1.as_str())
        .unwrap_or("Desconhecida");
    let label = if st.tipo == "income" {
        "🟢 Receita"
    } else {
        "🔴 Despesa"
    };
    format!(
        "\n✨ **Resumo Extraído pela IA** ✨\n\n**Tipo:** {label}\n**Descrição:** {}\n**Data:** {}\n**Categoria:** {cat}\n**Conta:** {conta}\n**Valor:** {}\n\nTudo correto?",
        st.desc,
        data_br(&st.extraido.data),
        brl(st.valor)
    )
}

async fn mostrar_confirmacao(app: &App, ev: &Ev, st: &mut State) -> anyhow::Result<()> {
    let kb = InlineKeyboardMarkup::new(vec![
        vec![cb("✅ Confirmar e Salvar", "confirm_save")],
        vec![cb("❌ Descartar", "cancel_wizard")],
    ]);
    app.reply(ev.chat_id, &texto_resumo(st), Some(MD), inline(kb)).await?;
    st.cursor = 3;
    Ok(())
}

async fn passo3(app: &App, ev: &Ev, st: &mut State) -> anyhow::Result<Flow> {
    let Some(dados) = ev.cb_data() else {
        return Ok(Flow::Stay);
    };
    if dados == "cancel_wizard" {
        app.answer_cb(ev, None).await;
        app.edit_cb(ev, "Registro descartado.", None, None).await?;
        send_main_menu(app, ev).await?;
        return Ok(Flow::Leave);
    }
    if dados != "confirm_save" {
        return Ok(Flow::Stay);
    }
    app.answer_cb(ev, None).await;
    let Some(id) = app.uid(ev).await else {
        app.edit_cb(ev, "Seu usuário não está vinculado!", None, None).await?;
        return Ok(Flow::Leave);
    };
    let r: anyhow::Result<()> = async {
        let ocorreu = jsdate::parse(&st.extraido.data).unwrap_or_else(Utc::now);
        let mut payload = json!({
            "description": st.desc,
            "amount": if st.tipo == "expense" { -st.valor } else { st.valor },
            "type": st.tipo,
            "categoryId": st.category_id,
            "accountId": st.account_id,
            "occurredAt": jsdate::iso(&ocorreu),
            "status": "paid",
        });
        if let Some(b64) = &st.receipt_b64 {
            payload["receipt"] = json!({ "base64": b64, "mimeType": "image/jpeg" });
        }
        app.money.api.post("/transactions", &id, &payload).await?;
        Ok(())
    }
    .await;
    match r {
        Ok(()) => {
            app.edit_cb(
                ev,
                "✅ **Transação Salva com Sucesso!**\nO recibo também foi anexado.",
                Some(MD),
                None,
            )
            .await?
        }
        Err(e) => {
            tracing::error!("{e:#}");
            app.edit_cb(ev, "❌ Ocorreu um erro ao salvar a transação.", None, None)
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
    fn interpreta_json_e_cerca() {
        let e = interpretar("```json\n{\"valor\": 15.5, \"tipo\":\"income\",\"descricao\":\"Pix\",\"data\":\"2026-12-01\",\"categoriaNome\":\"Salário\"}\n```").unwrap();
        assert_eq!(e.valor, 15.5);
        assert_eq!(e.tipo, "income");
        assert_eq!(e.descricao, "Pix");
        assert_eq!(e.data, "2026-12-01");
        assert_eq!(e.categoria_nome, "Salário");
    }

    #[test]
    fn campos_ausentes_tem_padrao() {
        let e = interpretar("{\"valor\":\"abc\"}").unwrap();
        assert!(e.valor.is_nan());
        assert_eq!(e.tipo, "expense");
        assert_eq!(e.descricao, "Desconhecido");
        assert_eq!(e.categoria_nome, "");
        assert_eq!(e.data.len(), 10);
        assert!(interpretar("  ").is_err());
        assert!(interpretar("não é json").is_err());
    }

    #[test]
    fn data_formatada() {
        assert_eq!(data_br("2026-12-01"), "01/12/2026");
        assert_eq!(data_br("lixo"), "lixo");
    }

    #[test]
    fn resumo() {
        let st = State {
            tipo: "expense".into(),
            valor: 15.5,
            desc: "Padaria".into(),
            category_id: Some("c1".into()),
            account_id: Some("a1".into()),
            contas: vec![("a1".into(), "Nubank".into())],
            categorias: vec![("c1".into(), "Alimentação".into())],
            extraido: Extraido {
                data: "2026-12-01".into(),
                ..Default::default()
            },
            ..Default::default()
        };
        let t = texto_resumo(&st);
        assert!(t.starts_with("\n✨ **Resumo Extraído pela IA** ✨\n\n**Tipo:** 🔴 Despesa\n**Descrição:** Padaria\n**Data:** 01/12/2026\n**Categoria:** Alimentação\n**Conta:** Nubank\n**Valor:** R$ 15.50"));
    }

    #[test]
    fn prompt() {
        let p = montar_prompt("A, B", "C", "2026-12-02", 2026);
        assert!(p.contains("desta lista se for expense: [A, B] ou desta lista se for income: [C]"));
        assert!(p.contains("assuma o ANO ATUAL (2026)"));
    }
}
