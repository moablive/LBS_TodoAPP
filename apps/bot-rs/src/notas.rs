//! Notas no bot: /notas, /workspaces, /buscar, /nota e o aviso de lembrete por Telegram.
//!
//! Porte do bot do NotesAPP (que só listava notas e workspaces) para dentro do bot
//! do TodoAPP, que agora cuida das duas coisas com o mesmo token e o mesmo vínculo.

use anyhow::Result;
use teloxide::types::ChatId;

use crate::app::App;
use crate::db_notas::{LembreteNota, NotaResumo, WorkspaceResumo};
use crate::fmt::{carimbo_br, esc_html};
use crate::handlers::argumentos;
use crate::tempo::carimbo_para_parede;

const LIMITE_NOTAS: i64 = 20;
const LIMITE_WORKSPACES: i64 = 30;
const LIMITE_TITULO: usize = 100;

// ── lógica pura ─────────────────────────────────────────────────────────────

fn sem_titulo(t: &str) -> &str {
    let t = t.trim();
    if t.is_empty() { "Sem título" } else { t }
}

fn dia(d: chrono::DateTime<chrono::Utc>) -> String {
    carimbo_para_parede(d.naive_utc()).format("%d/%m").to_string()
}

fn plural(n: i64, um: &str, varios: &str) -> String {
    format!("{n} {}", if n == 1 { um } else { varios })
}

/// `%` e `_` do termo digitado valem como texto, não como curinga.
pub fn padrao_like(termo: &str) -> String {
    let mut p = String::with_capacity(termo.len() + 2);
    p.push('%');
    for c in termo.trim().chars() {
        if matches!(c, '\\' | '%' | '_') {
            p.push('\\');
        }
        p.push(c);
    }
    p.push('%');
    p
}

/// Primeira linha vira o título (até 100 caracteres); o texto inteiro vira o
/// corpo (HTML do editor) quando há mais do que o título.
pub fn titulo_e_conteudo(texto: &str) -> (String, Option<String>) {
    let texto = texto.trim();
    let primeira = texto.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
    let cortado = primeira.chars().count() > LIMITE_TITULO;
    let titulo: String = if cortado {
        let mut t: String = primeira.chars().take(LIMITE_TITULO - 1).collect();
        t.push('…');
        t
    } else {
        primeira.to_string()
    };

    let paragrafos: Vec<String> = texto
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(|l| format!("<p>{}</p>", esc_html(l)))
        .collect();
    let tem_mais = paragrafos.len() > 1 || cortado;
    (titulo, tem_mais.then(|| paragrafos.join("")))
}

pub fn linha_da_nota(n: &NotaResumo) -> String {
    let marcas = format!("{}{}", if n.is_favorite { "⭐" } else { "" }, if n.is_evergreen { "🌱" } else { "" });
    let marcas = if marcas.is_empty() { String::new() } else { format!(" {marcas}") };
    let onde = n
        .parent_title
        .as_deref()
        .map_or_else(String::new, |p| format!(" · em <i>{}</i>", esc_html(sem_titulo(p))));
    format!(
        "{} <b>{}</b>{marcas}{onde} · {}",
        n.icon.as_deref().unwrap_or("•"),
        esc_html(sem_titulo(&n.title)),
        dia(n.updated_at)
    )
}

pub fn linha_do_workspace(w: &WorkspaceResumo) -> String {
    let dentro = if w.child_count == 0 { "vazio".to_string() } else { plural(w.child_count, "nota", "notas") };
    format!(
        "{} <b>{}</b> · {dentro} · {}",
        w.icon.as_deref().unwrap_or("🗂️"),
        esc_html(sem_titulo(&w.name)),
        dia(w.created_at)
    )
}

pub fn texto_do_lembrete(l: &LembreteNota) -> String {
    format!(
        "🔔 <b>Lembrete de nota</b>\n{} <b>{}</b>\n⏰ {}",
        l.icon.as_deref().unwrap_or("📝"),
        esc_html(sem_titulo(&l.title)),
        carimbo_br(l.remind_at.naive_utc())
    )
}

// ── comandos ────────────────────────────────────────────────────────────────

pub async fn listar(app: &App, chat: ChatId, tg: i64) -> Result<()> {
    let Some(user_id) = app.user_id(tg).await? else { return Ok(()) };
    let (itens, total) = match app.db.notas_recentes(&user_id, LIMITE_NOTAS).await {
        Ok(r) => r,
        Err(e) => {
            tracing::error!("[notas] erro ao listar: {e:#}");
            app.plain(chat, "⚠️ Não consegui buscar as suas notas agora. Tente de novo em instantes.").await?;
            return Ok(());
        }
    };
    if total == 0 {
        app.plain(chat, "📝 Você ainda não tem notas.\n\nCrie a primeira com /nota <texto> ou no app do Não Te Esquece.").await?;
        return Ok(());
    }
    let linhas: Vec<String> = itens.iter().map(linha_da_nota).collect();
    let rodape = if total > itens.len() as i64 {
        format!("\n\n<i>Mostrando as {} mais recentes de {total}.</i>", itens.len())
    } else {
        String::new()
    };
    app.longo(chat, &format!("📝 <b>Suas notas</b> ({total})\n\n{}{rodape}", linhas.join("\n")), None).await
}

pub async fn workspaces(app: &App, chat: ChatId, tg: i64) -> Result<()> {
    let Some(user_id) = app.user_id(tg).await? else { return Ok(()) };
    let (itens, total) = match app.db.workspaces_de_notas(&user_id, LIMITE_WORKSPACES).await {
        Ok(r) => r,
        Err(e) => {
            tracing::error!("[notas] erro ao listar workspaces: {e:#}");
            app.plain(chat, "⚠️ Não consegui buscar os seus workspaces agora. Tente de novo em instantes.").await?;
            return Ok(());
        }
    };
    if total == 0 {
        app.plain(chat, "🗂️ Você ainda não tem workspaces.\n\nCrie o primeiro no app do Não Te Esquece, na visão Notas.").await?;
        return Ok(());
    }
    let linhas: Vec<String> = itens.iter().map(linha_do_workspace).collect();
    let rodape = if total > itens.len() as i64 {
        format!("\n\n<i>Mostrando {} de {total}.</i>", itens.len())
    } else {
        String::new()
    };
    app.longo(chat, &format!("🗂️ <b>Seus workspaces</b> ({total})\n\n{}{rodape}", linhas.join("\n")), None).await
}

pub async fn buscar(app: &App, chat: ChatId, tg: i64, texto: &str) -> Result<()> {
    let termo = argumentos(texto, "/buscar");
    if termo.is_empty() {
        app.plain(chat, "Use: /buscar <parte do título>").await?;
        return Ok(());
    }
    let Some(user_id) = app.user_id(tg).await? else { return Ok(()) };
    let achadas = match app.db.buscar_notas(&user_id, &padrao_like(termo), LIMITE_NOTAS).await {
        Ok(r) => r,
        Err(e) => {
            tracing::error!("[notas] erro na busca: {e:#}");
            app.plain(chat, "⚠️ Não consegui buscar agora. Tente de novo em instantes.").await?;
            return Ok(());
        }
    };
    if achadas.is_empty() {
        app.html(chat, &format!("🔎 Nenhuma nota com <b>{}</b> no título.", esc_html(termo))).await?;
        return Ok(());
    }
    let linhas: Vec<String> = achadas.iter().map(linha_da_nota).collect();
    app.longo(chat, &format!("🔎 <b>{}</b> — {} encontrada(s)\n\n{}", esc_html(termo), achadas.len(), linhas.join("\n")), None)
        .await
}

pub async fn criar(app: &App, chat: ChatId, tg: i64, texto: &str) -> Result<()> {
    let args = argumentos(texto, "/nota");
    if args.is_empty() {
        app.plain(chat, "Use: /nota <texto>\nA primeira linha vira o título; o resto, o corpo da nota.").await?;
        return Ok(());
    }
    let Some(user_id) = app.user_id(tg).await? else { return Ok(()) };
    let (titulo, conteudo) = titulo_e_conteudo(args);
    app.db.criar_nota(&user_id, &titulo, conteudo.as_deref()).await?;
    app.html(chat, &format!("📝 Nota criada: <b>{}</b>", esc_html(&titulo))).await?;
    Ok(())
}

// ── lembretes por Telegram (chamado pelo cron de minuto) ────────────────────

pub async fn lembretes(app: &App) -> Result<()> {
    for l in app.db.lembretes_de_nota_vencidos().await? {
        if !crate::notify::notificacao_ligada(&app.cfg.disabled_notifications_file, &l.telegram_id) {
            continue;
        }
        let Ok(chat) = l.telegram_id.parse::<i64>() else { continue };
        // Reivindica antes de enviar: no máximo um aviso por lembrete.
        if !app.db.reivindicar_lembrete_telegram(&l.id).await? {
            continue;
        }
        if let Err(e) = app.longo(ChatId(chat), &texto_do_lembrete(&l), None).await {
            tracing::error!("[notas] falha ao avisar lembrete {}: {e:#}", l.id);
        } else {
            tracing::info!("🔔 Lembrete de nota enviado para {}", l.telegram_id);
        }
    }
    Ok(())
}

#[cfg(test)]
mod testes {
    use super::*;
    use chrono::{TimeZone, Utc};

    #[test]
    fn like_escapa_curingas() {
        assert_eq!(padrao_like(" ideia "), "%ideia%");
        assert_eq!(padrao_like("100%_a\\b"), "%100\\%\\_a\\\\b%");
    }

    #[test]
    fn titulo_simples_nao_gera_corpo() {
        assert_eq!(titulo_e_conteudo("  Comprar café  "), ("Comprar café".to_string(), None));
    }

    #[test]
    fn varias_linhas_viram_paragrafos_escapados() {
        let (t, c) = titulo_e_conteudo("Reunião\nfalar <b> & fechar\n\nfim");
        assert_eq!(t, "Reunião");
        assert_eq!(c.as_deref(), Some("<p>Reunião</p><p>falar &lt;b&gt; &amp; fechar</p><p>fim</p>"));
    }

    #[test]
    fn titulo_longo_e_cortado_e_guarda_o_texto_inteiro() {
        let longo = "a".repeat(150);
        let (t, c) = titulo_e_conteudo(&longo);
        assert_eq!(t.chars().count(), 100);
        assert!(t.ends_with('…'));
        assert_eq!(c, Some(format!("<p>{longo}</p>")));
    }

    #[test]
    fn titulo_com_acentos_corta_em_caracteres() {
        let (t, _) = titulo_e_conteudo(&"ã".repeat(120));
        assert_eq!(t.chars().count(), 100);
    }

    #[test]
    fn linha_da_nota_formata_marcas_pai_e_escapa_titulo() {
        let n = NotaResumo {
            title: "<TESTANDO />".into(),
            icon: Some("📌".into()),
            is_favorite: true,
            is_evergreen: true,
            updated_at: Utc.with_ymd_and_hms(2026, 12, 2, 15, 0, 0).single().unwrap_or_default(),
            parent_title: Some("  ".into()),
        };
        assert_eq!(linha_da_nota(&n), "📌 <b>&lt;TESTANDO /&gt;</b> ⭐🌱 · em <i>Sem título</i> · 02/12");
        let sem = NotaResumo { title: "  ".into(), icon: None, is_favorite: false, is_evergreen: false, parent_title: None, ..n };
        assert_eq!(linha_da_nota(&sem), "• <b>Sem título</b> · 02/12");
    }

    #[test]
    fn linha_do_workspace_conta_notas() {
        let w = |n| WorkspaceResumo {
            name: "Pessoal".into(),
            icon: None,
            child_count: n,
            created_at: Utc.with_ymd_and_hms(2026, 11, 5, 12, 0, 0).single().unwrap_or_default(),
        };
        assert_eq!(linha_do_workspace(&w(0)), "🗂️ <b>Pessoal</b> · vazio · 05/11");
        assert_eq!(linha_do_workspace(&w(1)), "🗂️ <b>Pessoal</b> · 1 nota · 05/11");
        assert_eq!(linha_do_workspace(&w(3)), "🗂️ <b>Pessoal</b> · 3 notas · 05/11");
    }

    #[test]
    fn lembrete_mostra_horario_de_sao_paulo() {
        let l = LembreteNota {
            id: "x".into(),
            title: "Pagar boleto".into(),
            icon: None,
            remind_at: Utc.with_ymd_and_hms(2026, 12, 2, 20, 30, 0).single().unwrap_or_default(),
            telegram_id: "1".into(),
        };
        assert_eq!(texto_do_lembrete(&l), "🔔 <b>Lembrete de nota</b>\n📝 <b>Pagar boleto</b>\n⏰ 02/12/2026, 17:30:00");
    }
}
