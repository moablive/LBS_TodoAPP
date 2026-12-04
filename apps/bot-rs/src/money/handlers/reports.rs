use crate::app::App;
use crate::money::Ev;
use crate::money::api::{num, texto};
use crate::money::chart::{Slice, render_chart_png};
use crate::money::format::{brl, esc_html};
use crate::money::ui::cb;
use serde_json::Value;
use teloxide::types::{InlineKeyboardMarkup, ParseMode, ReplyMarkup};

/// Menu de relatórios visuais (receitas/despesas).
pub async fn show_reports(app: &App, ev: &Ev) -> anyhow::Result<()> {
    let kb = InlineKeyboardMarkup::new(vec![
        vec![cb("Gráfico de Receitas", "REL_income")],
        vec![cb("Gráfico de Despesas", "REL_expense")],
    ]);
    app.reply(
        ev.chat_id,
        "Qual relatório você quer ver?",
        None,
        Some(ReplyMarkup::InlineKeyboard(kb)),
    )
    .await?;
    Ok(())
}

fn campo<'a>(v: &'a Value, k: &str) -> &'a Value {
    v.get(k).unwrap_or(&Value::Null)
}

/// Gera e envia o gráfico (receitas ou despesas).
pub async fn generate_report_chart(app: &App, ev: &Ev, tipo: &str) -> anyhow::Result<()> {
    app.answer_cb(ev, None).await;
    let Some(id) = app.uid(ev).await else {
        app.edit_cb(ev, "Seu usuário não está vinculado!", None, None).await?;
        return Ok(());
    };
    let label = if tipo == "income" { "Receita" } else { "Despesa" };
    let dados = app.money.api.summary_by_category(&id, tipo).await?;
    if dados.is_empty() {
        app.edit_cb(
            ev,
            &format!("Não há {}s registradas ainda.", label.to_lowercase()),
            None,
            None,
        )
        .await?;
        return Ok(());
    }
    let fatias: Vec<Slice> = dados
        .iter()
        .map(|d| Slice {
            name: texto(campo(d, "name")),
            value: num(campo(d, "total")),
            color: campo(d, "color").as_str().map(String::from),
        })
        .collect();
    let png =
        tokio::task::spawn_blocking(move || render_chart_png(&fatias, &format!("Relatório de {label}"))).await??;
    let Some(png) = png else {
        app.edit_cb(ev, "Erro ao gerar o gráfico.", None, None).await?;
        return Ok(());
    };
    app.send_photo(ev.chat_id, png, &format!("Aqui está seu gráfico de {label}"))
        .await
}

/// Totais de receitas e despesas a partir do resumo geral.
pub fn somar(resumo: &[Value]) -> (f64, f64) {
    let (mut rec, mut desp) = (0.0, 0.0);
    for r in resumo {
        if campo(r, "type").as_str() == Some("income") {
            rec += num(campo(r, "total"));
        } else {
            desp += num(campo(r, "total"));
        }
    }
    (rec, desp)
}

/// Texto do relatório geral do mês.
pub fn texto_relatorio(resumo: &[Value]) -> String {
    let cab = "👤 <b>Relatório Geral (Mês Atual)</b>\n\n";
    if resumo.is_empty() {
        return format!("{cab}Você não possui movimentações neste mês.");
    }
    let (mut receitas, mut despesas): (Vec<String>, Vec<String>) = (vec![], vec![]);
    for r in resumo {
        let nome = esc_html(&texto(campo(r, "name")));
        let total = num(campo(r, "total"));
        if campo(r, "type").as_str() == Some("income") {
            receitas.push(format!("🟢 {nome}: {}", brl(total)));
        } else {
            despesas.push(format!("🔴 {nome}: {}", brl(total)));
        }
    }
    let (tr, td) = somar(resumo);
    let mut msg = cab.to_string();
    if !receitas.is_empty() {
        msg += &format!(
            "📈 <b>RECEITAS</b>\n{}\n<i>Total Receitas: {}</i>\n\n",
            receitas.join("\n"),
            brl(tr)
        );
    }
    if !despesas.is_empty() {
        msg += &format!(
            "📉 <b>DESPESAS</b>\n{}\n<i>Total Despesas: {}</i>\n\n",
            despesas.join("\n"),
            brl(td)
        );
    }
    msg += &format!("💰 <b>SALDO DO MÊS:</b> {}", brl(tr - td));
    msg
}

/// Relatório textual do mês corrente.
pub async fn generate_text_report(app: &App, ev: &Ev) -> anyhow::Result<()> {
    let Some(id) = app.uid(ev).await else {
        app.reply_plain(ev.chat_id, "Seu usuário não está vinculado!").await?;
        return Ok(());
    };
    let resumo = app.money.api.all_summaries(&id).await?;
    app.reply(ev.chat_id, &texto_relatorio(&resumo), Some(ParseMode::Html), None)
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn relatorio_vazio() {
        assert_eq!(
            texto_relatorio(&[]),
            "👤 <b>Relatório Geral (Mês Atual)</b>\n\nVocê não possui movimentações neste mês."
        );
    }

    #[test]
    fn relatorio_completo() {
        let r = vec![
            json!({"name":"Salário","type":"income","total":1000}),
            json!({"name":"A&B","type":"expense","total":250.5}),
        ];
        let t = texto_relatorio(&r);
        assert!(t.contains("📈 <b>RECEITAS</b>\n🟢 Salário: R$ 1000.00\n<i>Total Receitas: R$ 1000.00</i>\n\n"));
        assert!(t.contains("🔴 A&amp;B: R$ 250.50"));
        assert!(t.ends_with("💰 <b>SALDO DO MÊS:</b> R$ 749.50"));
    }
}
