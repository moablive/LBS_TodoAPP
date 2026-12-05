//! Registro por voz: o áudio vira linhas na caixa "Registro por voz" do app
//! (`POST /voice-entries`), sem mexer no saldo. Whisper (Groq) transcreve e um LLM
//! de texto (OmniRoute) extrai as contas ditas.

use crate::app::App;
use crate::money::Ev;
use crate::money::api::{num, texto};
use crate::money::format::{brl, esc_html, trunca16};
use crate::money::ui::cb;
use chrono::{Duration, Utc};
use serde_json::{Value, json};
use teloxide::types::{InlineKeyboardMarkup, ParseMode};

const TZ_NOME: chrono_tz::Tz = chrono_tz::America::Sao_Paulo;

#[derive(Debug, Clone, PartialEq)]
pub struct Parsed {
    pub description: String,
    pub amount: f64,
    pub kind: String,
    pub category_name: Option<String>,
    pub account_name: Option<String>,
    pub occurred_at: String,
}

async fn transcrever(app: &App, audio: Vec<u8>) -> anyhow::Result<String> {
    crate::transcrever::transcrever_audio(&app.http, app.cfg.groq_api_key.as_deref(), audio).await
}

/// Prompt do extrator (idêntico ao do Node; datas de referência já calculadas).
pub fn montar_prompt(
    transcricao: &str,
    categorias: &[String],
    contas: &[String],
    agora: chrono::DateTime<Utc>,
) -> String {
    let local = |d: chrono::DateTime<Utc>| d.with_timezone(&TZ_NOME);
    let data_local = |n: i64| {
        local(agora - Duration::milliseconds(n * 86_400_000))
            .format("%Y-%m-%d")
            .to_string()
    };
    let agora_local = local(agora).format("%Y-%m-%dT%H:%M:%S").to_string();
    let (nomes_cat, nomes_conta) = (categorias.join(", "), contas.join(", "));
    format!(
        "\nVocê é um assistente financeiro que extrai dados de transações a partir de áudios e gera respostas EXCLUSIVAMENTE em JSON, sem texto adicional.\nDada a transcrição de áudio do usuário, identifique CADA conta dita (pode haver mais de uma, ex.: \"30 no pão e 80 na farmácia\" são duas). Para cada uma, extraia:\n1. \"description\": A descrição curta da despesa ou receita.\n2. \"amount\": O valor numérico da transação (positivo, use ponto como separador decimal).\n3. \"type\": O tipo da transação. Deve ser obrigatoriamente \"expense\" (para despesas, gastos, pagamentos) ou \"income\" (para receitas, ganhos, recebimentos).\n4. \"categoryName\": O nome da categoria que melhor se encaixa, baseando-se nestas opções disponíveis: [{nomes_cat}]. Se não se encaixar perfeitamente, retorne null.\n5. \"accountName\": O nome da conta/cartão que foi utilizado, baseando-se nestas opções disponíveis: [{nomes_conta}]. Se não se encaixar perfeitamente, retorne null.\n6. \"occurredAt\": A data e hora da transação, no formato ISO 8601 (YYYY-MM-DDTHH:mm:ss).\nAgora é {agora_local} (fuso America/Sao_Paulo).\nDatas de referência JÁ CALCULADAS — use exatamente uma destas, não faça aritmética de data:\n  hoje = {}\n  ontem = {}\n  anteontem = {}\n  semana passada = {}\n  mês passado = {}\nSe a data não for mencionada, use hoje.\n\nResponda um objeto com a lista \"itens\". Exemplo de saída esperada:\n{{\n  \"itens\": [\n    {{\n      \"description\": \"Mercado\",\n      \"amount\": 150.50,\n      \"type\": \"expense\",\n      \"categoryName\": \"Alimentação\",\n      \"accountName\": \"Cartão Nubank\",\n      \"occurredAt\": \"2023-12-01T10:00:00\"\n    }}\n  ]\n}}\n\nTranscrição do usuário: \"{transcricao}\"\n",
        data_local(0),
        data_local(1),
        data_local(2),
        data_local(7),
        data_local(30)
    )
}

/// Tira a cerca ```json ... ``` que o OmniRoute às vezes põe.
pub fn tirar_cerca(s: &str) -> String {
    let t = s.trim();
    let t = match t.get(..3) {
        Some("```") => {
            let resto = &t[3..];
            let resto = if resto.get(..4).is_some_and(|x| x.eq_ignore_ascii_case("json")) {
                &resto[4..]
            } else {
                resto
            };
            resto.trim_start()
        }
        _ => t,
    };
    let t = t.strip_suffix("```").map(str::trim_end).unwrap_or(t);
    t.to_string()
}

fn verdadeiro(v: &Value) -> Option<String> {
    match v {
        Value::Null | Value::Bool(false) => None,
        Value::String(s) if s.is_empty() => None,
        Value::Number(n) if n.as_f64() == Some(0.0) => None,
        other => Some(texto(other)),
    }
}

/// Converte a resposta do LLM em itens (até 10).
pub fn interpretar(conteudo: &str) -> anyhow::Result<Vec<Parsed>> {
    let resultado: Value = serde_json::from_str(&tirar_cerca(conteudo))?;
    let itens: Vec<Value> = match resultado.get("itens") {
        Some(Value::Array(a)) => a.clone(),
        _ => vec![resultado.clone()],
    };
    let agora = crate::money::jsdate::iso(&Utc::now());
    Ok(itens
        .iter()
        .take(10)
        .map(|item| {
            let valor = num(item.get("amount").unwrap_or(&Value::Null));
            Parsed {
                description: trunca16(
                    &verdadeiro(item.get("description").unwrap_or(&Value::Null))
                        .unwrap_or_else(|| "Registro por voz".into()),
                    255,
                ),
                amount: if valor.is_finite() && valor != 0.0 { valor } else { 0.0 },
                kind: if item.get("type").and_then(Value::as_str) == Some("income") {
                    "income".into()
                } else {
                    "expense".into()
                },
                category_name: verdadeiro(item.get("categoryName").unwrap_or(&Value::Null)),
                account_name: verdadeiro(item.get("accountName").unwrap_or(&Value::Null)),
                occurred_at: verdadeiro(item.get("occurredAt").unwrap_or(&Value::Null))
                    .unwrap_or_else(|| agora.clone()),
            }
        })
        .collect())
}

async fn extrair(
    app: &App,
    transcricao: &str,
    categorias: &[String],
    contas: &[String],
) -> anyhow::Result<Vec<Parsed>> {
    let prompt = montar_prompt(transcricao, categorias, contas, Utc::now());
    let url = format!("{}/chat/completions", app.cfg.omniroute_url.trim_end_matches('/'));
    let res: anyhow::Result<Vec<Parsed>> = async {
        let r = app
            .http
            .post(url)
            .bearer_auth(&app.cfg.omniroute_key)
            .json(&json!({
                "model": app.cfg.omniroute_model,
                "messages": [{ "role": "user", "content": prompt }],
                "stream": false,
                "response_format": { "type": "json_object" },
            }))
            .send()
            .await?;
        if !r.status().is_success() {
            anyhow::bail!(
                "OmniRoute API error: {} {}",
                r.status().as_u16(),
                r.status().canonical_reason().unwrap_or("")
            );
        }
        let dados: Value = r.json().await?;
        let conteudo = dados
            .pointer("/choices/0/message/content")
            .and_then(Value::as_str)
            .unwrap_or("");
        interpretar(conteudo)
    }
    .await;
    res.map_err(|e| {
        tracing::error!("Erro ao interpretar o áudio: {e:#}");
        anyhow::anyhow!("Falha na IA")
    })
}

fn nomes(lista: &Value) -> Vec<(String, String)> {
    crate::money::ui::id_nome(lista)
}

pub async fn handle_voice(app: &App, ev: &Ev) -> anyhow::Result<()> {
    if let Err(e) = fluxo(app, ev).await {
        tracing::error!("Erro no processamento de voz: {e:#}");
        app.reply_plain(ev.chat_id, &format!("Ocorreu um erro ao processar o áudio: {e}"))
            .await?;
    }
    Ok(())
}

async fn fluxo(app: &App, ev: &Ev) -> anyhow::Result<()> {
    let Some(msg) = &ev.msg else { return Ok(()) };
    let Some(voice) = &msg.voice else { return Ok(()) };
    let Some(user) = app.uid(ev).await else {
        app.reply_plain(
            ev.chat_id,
            "Seu email não foi encontrado no banco de dados do Não Te Esquece!",
        )
        .await?;
        return Ok(());
    };
    let espera = app.reply_plain(ev.chat_id, "🎙️ Processando seu áudio...").await?;

    let audio = app.download(voice).await?;
    let transcricao = transcrever(app, audio).await?;
    if transcricao.trim().is_empty() {
        app.edit(
            ev.chat_id,
            espera,
            "Não consegui escutar nada no áudio. Pode repetir?",
            None,
            None,
        )
        .await?;
        return Ok(());
    }
    let falado = format!("🗣️ <i>\"{}\"</i>", esc_html(&transcricao));
    app.edit(
        ev.chat_id,
        espera,
        &format!("{falado}\n\n🧠 Entendendo..."),
        Some(ParseMode::Html),
        None,
    )
    .await?;

    let (contas, despesas, receitas) = tokio::try_join!(
        app.money.api.get("/accounts", &user),
        app.money.api.get("/categories?type=expense", &user),
        app.money.api.get("/categories?type=income", &user),
    )?;
    let contas = nomes(&contas);
    let mut categorias = nomes(&despesas);
    categorias.extend(nomes(&receitas));

    let nomes_cat: Vec<String> = categorias.iter().map(|c| c.1.clone()).collect();
    let nomes_conta: Vec<String> = contas.iter().map(|c| c.1.clone()).collect();
    let itens: Vec<Parsed> = extrair(app, &transcricao, &nomes_cat, &nomes_conta)
        .await?
        .into_iter()
        .filter(|i| i.amount > 0.0)
        .collect();

    if itens.is_empty() {
        app.edit(
            ev.chat_id,
            espera,
            &format!("{falado}\n\n❌ Não achei um valor no áudio. Nada foi salvo — pode repetir dizendo o valor?"),
            Some(ParseMode::Html),
            None,
        )
        .await?;
        return Ok(());
    }

    // A chave deixa um reenvio do mesmo áudio sem gravar de novo.
    let chave = format!("{}:{}", ev.chat_id, msg.id);
    let mut linhas: Vec<String> = Vec::new();
    for (n, item) in itens.iter().enumerate() {
        let busca = |lista: &[(String, String)], nome: &Option<String>| {
            nome.as_ref().and_then(|nome| {
                lista
                    .iter()
                    .find(|(_, x)| x.to_lowercase() == nome.to_lowercase())
                    .map(|(id, _)| id.clone())
            })
        };
        let categoria = busca(&categorias, &item.category_name);
        let conta = busca(&contas, &item.account_name);
        let ocorreu = crate::money::jsdate::parse(&item.occurred_at).unwrap_or_else(Utc::now);
        app.money
            .api
            .post(
                "/voice-entries",
                &user,
                &json!({
                    "transcription": transcricao,
                    "description": item.description,
                    "amount": item.amount,
                    "type": item.kind,
                    "occurredAt": crate::money::jsdate::iso(&ocorreu),
                    "suggestedCategoryId": categoria,
                    "suggestedAccountId": conta,
                    "externalKey": format!("{chave}:{n}"),
                }),
            )
            .await?;
        linhas.push(format!(
            "{} <b>{}</b> · {}",
            if item.kind == "income" { "🟢" } else { "🔴" },
            brl(item.amount),
            esc_html(&item.description)
        ));
    }

    let titulo = if itens.len() > 1 {
        format!("{} registros salvos", itens.len())
    } else {
        "Registro salvo".to_string()
    };
    let resposta = format!(
        "{falado}\n\n✅ <b>{titulo}</b> em Registro por voz:\n{}\n\n<i>Categorize e confirme pelo app: ainda não entrou no saldo.</i>",
        linhas.join("\n")
    );
    let kb = InlineKeyboardMarkup::new(vec![vec![cb("↩️ Desfazer", format!("voz:undo:{chave}"))]]);
    app.edit(ev.chat_id, espera, &resposta, Some(ParseMode::Html), Some(kb))
        .await?;
    Ok(())
}

/// Botão "Desfazer": apaga o que ainda está pendente daquela mensagem de voz.
pub async fn handle_voice_undo(app: &App, ev: &Ev, chave: &str) -> anyhow::Result<()> {
    let r: anyhow::Result<()> = async {
        let Some(user) = app.uid(ev).await else {
            app.answer_cb(ev, Some("Usuário não encontrado.")).await;
            return Ok(());
        };
        let r = app
            .money
            .api
            .delete(&format!("/voice-entries/source/{chave}"), &user)
            .await?;
        let apagados = r.get("deleted").map(num).unwrap_or(0.0);
        app.answer_cb(
            ev,
            Some(if apagados > 0.0 {
                "Desfeito."
            } else {
                "Já foi confirmado ou apagado."
            }),
        )
        .await;
        let original = ev.cb.as_ref().and_then(|c| c.message_text.clone()).unwrap_or_default();
        let falado = original.split('\n').next().unwrap_or("");
        let fim = if apagados > 0.0 {
            "Registro desfeito, nada foi salvo."
        } else {
            "Esse registro já não está pendente."
        };
        let _ = app.edit_cb(ev, &format!("{falado}\n\n↩️ {fim}"), None, None).await;
        Ok(())
    }
    .await;
    if let Err(e) = r {
        tracing::error!("Erro ao desfazer registro de voz: {e:#}");
        app.answer_cb(ev, Some("Não consegui desfazer.")).await;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn cerca_removida() {
        assert_eq!(tirar_cerca("```json\n{\"a\":1}\n```"), "{\"a\":1}");
        assert_eq!(tirar_cerca("  {\"a\":1} "), "{\"a\":1}");
        assert_eq!(tirar_cerca("```\n[1]\n```"), "[1]");
    }

    #[test]
    fn interpreta_lista_de_itens() {
        let r = interpretar(
            r#"{"itens":[{"description":"Pão","amount":30,"type":"expense","categoryName":"Alimentação","accountName":null,"occurredAt":"2026-12-01T10:00:00"},
            {"description":"","amount":"80,5","type":"income"}]}"#,
        )
        .unwrap();
        assert_eq!(r.len(), 2);
        assert_eq!(r[0].description, "Pão");
        assert_eq!(r[0].amount, 30.0);
        assert_eq!(r[0].category_name.as_deref(), Some("Alimentação"));
        assert!(r[0].account_name.is_none());
        assert_eq!(r[1].description, "Registro por voz");
        assert_eq!(r[1].amount, 0.0); // "80,5" não é número no JS
        assert_eq!(r[1].kind, "income");
    }

    #[test]
    fn objeto_solto_vira_um_item() {
        let r = interpretar(r#"{"description":"Uber","amount":22.5,"type":"expense"}"#).unwrap();
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].amount, 22.5);
    }

    #[test]
    fn limita_a_dez() {
        let itens: Vec<String> = (0..15).map(|i| format!("{{\"amount\":{}}}", i + 1)).collect();
        let r = interpretar(&format!("{{\"itens\":[{}]}}", itens.join(","))).unwrap();
        assert_eq!(r.len(), 10);
    }

    #[test]
    fn prompt_tem_datas_locais() {
        // 02/12/2026 01:30 UTC = 01/12/2026 22:30 em São Paulo
        let agora = Utc.with_ymd_and_hms(2026, 12, 2, 1, 30, 0).unwrap();
        let p = montar_prompt("gastei 10", &["A".into(), "B".into()], &["Conta".into()], agora);
        assert!(p.contains("Agora é 2026-12-01T22:30:00 (fuso America/Sao_Paulo)."));
        assert!(p.contains("  hoje = 2026-12-01\n  ontem = 2026-11-30\n  anteontem = 2026-11-29\n  semana passada = 2026-11-24\n  mês passado = 2026-11-01"));
        assert!(p.contains("[A, B]"));
        assert!(p.ends_with("Transcrição do usuário: \"gastei 10\"\n"));
    }
}
