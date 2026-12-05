//! E-mail no bot: resumo diário das propostas de tarefa, /emails, /novos (não lidos) e os botões
//! [✅ Criar tarefa] [🚫 Ignorar].
//!
//! Remetente, assunto e título vêm de e-mail de terceiros: tudo que entra no
//! texto passa por `esc_html`. Aprovar/ignorar é do backend (`api.rs`); o bot só
//! apresenta, avisa e repassa o clique.

use anyhow::Result;
use chrono::NaiveDate;
use teloxide::types::{ChatId, InlineKeyboardMarkup, MessageId};

use crate::app::{App, inline};
use crate::db_mail::{DestinoResumoMail, EmailNovo, PropostaMail};
use crate::fmt::{data_hora_br, esc_html};
use crate::tempo::carimbo_para_parede;

/// Quantas propostas vão no resumo diário e na lista de /emails.
const LIMITE_RESUMO: i64 = 5;
const LIMITE_LISTA: i64 = 10;
/// Quantos não lidos o `/novos` mostra.
const LIMITE_NOVOS: i64 = 10;
const LIMITE_TITULO: usize = 120;
const LIMITE_RESUMO_TEXTO: usize = 300;
const LIMITE_ASSUNTO: usize = 100;

/// Prefixo do `callback_data` (limite do Telegram: 64 bytes). Formato:
/// `ml:a:<id>` aprova, `ml:d:<id>` ignora; o id é o uuid de 36 caracteres.
const PREFIXO_CALLBACK: &str = "ml:";

// ── lógica pura ─────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Acao {
    Aprovar,
    Ignorar,
}

impl Acao {
    fn rota(self) -> &'static str {
        match self {
            Acao::Aprovar => "approve",
            Acao::Ignorar => "dismiss",
        }
    }
}

pub fn callback_data(acao: Acao, id: &str) -> String {
    let letra = if acao == Acao::Aprovar { 'a' } else { 'd' };
    format!("{PREFIXO_CALLBACK}{letra}:{id}")
}

/// Só ids no formato de uuid (hex e hífens) passam: o id vai para o caminho da
/// URL do backend e o `callback_data` é entrada de quem clica.
fn id_valido(id: &str) -> bool {
    (1..=36).contains(&id.len()) && id.chars().all(|c| c.is_ascii_hexdigit() || c == '-')
}

pub fn ler_callback(data: &str) -> Option<(Acao, &str)> {
    let resto = data.strip_prefix(PREFIXO_CALLBACK)?;
    let (letra, id) = resto.split_once(':')?;
    let acao = match letra {
        "a" => Acao::Aprovar,
        "d" => Acao::Ignorar,
        _ => return None,
    };
    id_valido(id).then_some((acao, id))
}

pub fn teclado_da_proposta(id: &str) -> InlineKeyboardMarkup {
    inline(vec![vec![
        ("✅ Criar tarefa", callback_data(Acao::Aprovar, id)),
        ("🚫 Ignorar", callback_data(Acao::Ignorar, id)),
    ]])
}

fn cortar(s: &str, max: usize) -> String {
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.chars().count() <= max {
        return s;
    }
    let mut c: String = s.chars().take(max.saturating_sub(1)).collect();
    c.push('…');
    c
}

fn icone_prioridade(p: &str) -> &'static str {
    match p {
        "high" => "🔴",
        "low" => "🟢",
        _ => "🟡",
    }
}

fn remetente(p: &PropostaMail) -> String {
    match p.from_name.as_deref().map(str::trim).filter(|n| !n.is_empty()) {
        Some(n) => format!("{} &lt;{}&gt;", esc_html(&cortar(n, 60)), esc_html(&cortar(&p.from_email, 80))),
        None => esc_html(&cortar(&p.from_email, 80)),
    }
}

pub fn texto_da_proposta(p: &PropostaMail) -> String {
    let mut t = format!("{} <b>{}</b>", icone_prioridade(&p.priority), esc_html(&cortar(&p.title, LIMITE_TITULO)));
    if let Some(due) = p.due_at {
        t += &format!("\n📅 {}", data_hora_br(carimbo_para_parede(due)));
    }
    let resumo = cortar(&p.summary, LIMITE_RESUMO_TEXTO);
    if !resumo.is_empty() {
        t += &format!("\n{}", esc_html(&resumo));
    }
    t += &format!(
        "\n\n📧 <i>{}</i>\nDe: {}\n📥 {} · 🎯 {}%",
        esc_html(&cortar(&p.subject, LIMITE_ASSUNTO)),
        remetente(p),
        esc_html(&cortar(&p.account_label, 40)),
        (p.confidence.clamp(0.0, 1.0) * 100.0).round(),
    );
    t
}

pub fn cabecalho_do_resumo(n: i64, mostradas: usize) -> String {
    let plural = if n == 1 { "proposta de tarefa" } else { "propostas de tarefa" };
    let mut t = format!("📧 <b>Resumo de e-mail</b>\n{n} {plural} esperando a sua decisão.");
    if n > mostradas as i64 {
        t += &format!("\n<i>Mostrando as {mostradas} mais prováveis; veja o resto com /emails.</i>");
    }
    t
}

/// Hora do resumo (HH:MM de São Paulo) e uma vez por dia. A reivindicação no
/// banco é a segunda trava (dois processos, ou reinício dentro do minuto).
pub fn deve_enviar_resumo(d: &DestinoResumoMail, hhmm: &str, hoje: NaiveDate) -> bool {
    d.digest_enabled && d.digest_time == hhmm && d.last_digest_on != Some(hoje)
}

pub fn texto_confirmado(acao: Acao, titulo_da_tarefa: Option<&str>) -> String {
    match (acao, titulo_da_tarefa) {
        (Acao::Aprovar, Some(t)) => format!("✅ Tarefa criada: <b>{}</b>", esc_html(&cortar(t, LIMITE_TITULO))),
        (Acao::Aprovar, None) => "✅ Tarefa criada.".to_string(),
        (Acao::Ignorar, _) => "🚫 Proposta ignorada.".to_string(),
    }
}

// ── envio ───────────────────────────────────────────────────────────────────

async fn enviar_propostas(app: &App, chat: ChatId, propostas: &[PropostaMail]) -> Result<()> {
    for p in propostas {
        app.html_inline(chat, &texto_da_proposta(p), teclado_da_proposta(&p.id)).await?;
    }
    Ok(())
}

/// `/emails`: as propostas pendentes agora, com os mesmos botões do resumo.
pub async fn listar(app: &App, chat: ChatId, tg: i64) -> Result<()> {
    let Some(user_id) = app.user_id(tg).await? else { return Ok(()) };
    let (propostas, total) = match (
        app.db.propostas_de_email(&user_id, false, LIMITE_LISTA).await,
        app.db.total_de_propostas_pendentes(&user_id, false).await,
    ) {
        (Ok(p), Ok(t)) => (p, t),
        (Err(e), _) | (_, Err(e)) => {
            tracing::error!("[mail] erro ao listar propostas: {e:#}");
            app.plain(chat, "⚠️ Não consegui buscar as propostas agora. Tente de novo em instantes.").await?;
            return Ok(());
        }
    };
    if propostas.is_empty() {
        app.plain(chat, "📧 Nenhuma proposta de tarefa pendente.\n\nConecte uma caixa na visão E-mail do Não Te Esquece.").await?;
        return Ok(());
    }
    app.html(chat, &cabecalho_do_resumo(total, propostas.len())).await?;
    enviar_propostas(app, chat, &propostas).await
}

fn icone_categoria(c: &str) -> &'static str {
    match c {
        "action_needed" => "🟠",
        "fyi" => "🔵",
        "newsletter" => "🟣",
        "noise" => "⚪",
        _ => "✉️",
    }
}

fn linha_do_novo(e: &EmailNovo) -> String {
    let de = match e.from_name.as_deref().map(str::trim).filter(|n| !n.is_empty()) {
        Some(n) => cortar(n, 50),
        None => cortar(&e.from_email, 50),
    };
    let assunto = cortar(&e.subject, LIMITE_ASSUNTO);
    let assunto = if assunto.is_empty() { "(sem assunto)".to_string() } else { assunto };
    format!(
        "{} <b>{}</b>\n{}\n<i>{} · {}</i>",
        icone_categoria(&e.category),
        esc_html(&de),
        esc_html(&assunto),
        data_hora_br(carimbo_para_parede(e.received_at)),
        esc_html(&cortar(&e.account_label, 40)),
    )
}

pub fn texto_dos_novos(total: i64, emails: &[EmailNovo]) -> String {
    let plural = if total == 1 { "e-mail não lido" } else { "e-mails não lidos" };
    let mut t = format!("📬 <b>{total} {plural}</b> na caixa de entrada\n");
    for e in emails {
        t += &format!("\n{}\n", linha_do_novo(e));
    }
    if total > emails.len() as i64 {
        t += &format!("\n<i>Mostrando os {} mais recentes; o resto está na visão E-mail do Não Te Esquece.</i>", emails.len());
    }
    t
}

/// `/novos`: os não lidos das caixas de entrada de todas as contas.
pub async fn novos(app: &App, chat: ChatId, tg: i64) -> Result<()> {
    let Some(user_id) = app.user_id(tg).await? else { return Ok(()) };
    let (emails, total) = match (
        app.db.emails_novos(&user_id, LIMITE_NOVOS).await,
        app.db.total_de_emails_novos(&user_id).await,
    ) {
        (Ok(e), Ok(t)) => (e, t),
        (Err(e), _) | (_, Err(e)) => {
            tracing::error!("[mail] erro ao buscar e-mails novos: {e:#}");
            app.plain(chat, "⚠️ Não consegui buscar os e-mails agora. Tente de novo em instantes.").await?;
            return Ok(());
        }
    };
    if emails.is_empty() {
        app.plain(chat, "📭 Nenhum e-mail novo na caixa de entrada.").await?;
        return Ok(());
    }
    app.html(chat, &texto_dos_novos(total, &emails)).await?;
    Ok(())
}

/// Cron de minuto: no horário de cada usuário, um resumo por dia.
pub async fn resumos(app: &App) -> Result<()> {
    let agora = crate::tempo::agora_local();
    let hhmm = crate::fmt::hora_minuto(agora);
    let hoje = agora.date();
    for d in app.db.destinos_de_resumo_de_email().await? {
        if !deve_enviar_resumo(&d, &hhmm, hoje)
            || !crate::notify::notificacao_ligada(&app.cfg.disabled_notifications_file, &d.telegram_id)
        {
            continue;
        }
        let Ok(chat) = d.telegram_id.parse::<i64>() else { continue };
        // Reivindica antes de enviar: no máximo um resumo por dia.
        if !app.db.reivindicar_resumo_de_email(&d.user_id, hoje).await? {
            continue;
        }
        if let Err(e) = enviar_resumo(app, ChatId(chat), &d.user_id).await {
            tracing::error!("[mail] falha no resumo de {}: {e:#}", d.user_id);
        } else {
            tracing::info!("📧 Resumo de e-mail enviado para {}", d.telegram_id);
        }
    }
    Ok(())
}

async fn enviar_resumo(app: &App, chat: ChatId, user_id: &str) -> Result<()> {
    let propostas = app.db.propostas_de_email(user_id, true, LIMITE_RESUMO).await?;
    if propostas.is_empty() {
        return Ok(());
    }
    let total = app.db.total_de_propostas_pendentes(user_id, true).await?;
    app.html(chat, &cabecalho_do_resumo(total, propostas.len())).await?;
    enviar_propostas(app, chat, &propostas).await?;
    let ids: Vec<String> = propostas.into_iter().map(|p| p.id).collect();
    app.db.marcar_propostas_avisadas(&ids).await
}

// ── botões ──────────────────────────────────────────────────────────────────

/// Clique em [✅ Criar tarefa] / [🚫 Ignorar]: repassa ao backend e troca a
/// mensagem pelo resultado (sem teclado, então não dá para clicar duas vezes).
pub async fn clique(app: &App, chat: ChatId, msg: MessageId, tg: i64, acao: Acao, id: &str) -> Result<()> {
    match crate::api::decidir_proposta_de_email(&app.http, &app.cfg, &tg.to_string(), id, acao.rota()).await {
        Ok(titulo) => app.editar_html(chat, msg, &texto_confirmado(acao, titulo.as_deref())).await,
        Err(e) => {
            tracing::error!("[mail] falha ao decidir a proposta {id}: {e:#}");
            app.editar_html(chat, msg, "⚠️ Não deu para concluir (a proposta pode já ter sido decidida). Veja /emails.")
                .await
        }
    }
}

// ── testes ──────────────────────────────────────────────────────────────────

#[cfg(test)]
mod testes {
    use super::*;
    use chrono::NaiveDate;

    const UUID: &str = "123e4567-e89b-12d3-a456-426614174000";

    #[test]
    fn novos_escapa_html_e_avisa_do_resto() {
        let e = EmailNovo {
            from_name: Some("<b>Loja</b>".into()),
            from_email: "x@loja.com".into(),
            subject: String::new(),
            account_label: "Pessoal".into(),
            category: "action_needed".into(),
            received_at: NaiveDate::from_ymd_opt(2026, 12, 4).unwrap().and_hms_opt(12, 0, 0).unwrap(),
        };
        let t = texto_dos_novos(15, &[e]);
        assert!(t.contains("15 e-mails não lidos"));
        assert!(t.contains("&lt;b&gt;Loja"));
        assert!(t.contains("(sem assunto)") && t.contains("🟠") && t.contains("Mostrando os 1"));
        assert!(texto_dos_novos(1, &[]).contains("1 e-mail não lido"));
    }

    fn proposta() -> PropostaMail {
        PropostaMail {
            id: UUID.into(),
            title: "Pagar <boleto> & enviar".into(),
            summary: "  Vence\n sexta  ".into(),
            priority: "high".into(),
            confidence: 0.9,
            due_at: NaiveDate::from_ymd_opt(2026, 12, 4).and_then(|d| d.and_hms_opt(15, 0, 0)),
            from_name: Some("Fulano <x>".into()),
            from_email: "fulano@ex.com".into(),
            subject: "Re: <b>urgente</b>".into(),
            account_label: "Pessoal & CIA".into(),
        }
    }

    fn destino(enabled: bool, hora: &str, ultimo: Option<NaiveDate>) -> DestinoResumoMail {
        DestinoResumoMail {
            user_id: "1".into(),
            telegram_id: "2".into(),
            digest_enabled: enabled,
            digest_time: hora.into(),
            last_digest_on: ultimo,
        }
    }

    #[test]
    fn callback_cabe_no_limite_e_vai_e_volta() {
        let a = callback_data(Acao::Aprovar, UUID);
        let d = callback_data(Acao::Ignorar, UUID);
        assert!(a.len() < 64 && d.len() < 64, "{} {}", a.len(), d.len());
        assert_eq!(ler_callback(&a), Some((Acao::Aprovar, UUID)));
        assert_eq!(ler_callback(&d), Some((Acao::Ignorar, UUID)));
    }

    #[test]
    fn callback_invalido_e_rejeitado() {
        assert_eq!(ler_callback("cancel"), None);
        assert_eq!(ler_callback("ml:x:abc"), None);
        assert_eq!(ler_callback("ml:a:"), None);
        assert_eq!(ler_callback("ml:a:../../admin"), None);
        assert_eq!(ler_callback("ml:a:abc?telegramId=9"), None);
        assert_eq!(ler_callback(&format!("ml:a:{}", "a".repeat(37))), None);
    }

    #[test]
    fn texto_escapa_dados_externos_e_formata() {
        let t = texto_da_proposta(&proposta());
        assert!(t.starts_with("🔴 <b>Pagar &lt;boleto&gt; &amp; enviar</b>"), "{t}");
        assert!(t.contains("📅 04/12/2026, 12:00:00"), "{t}");
        assert!(t.contains("\nVence sexta"), "{t}");
        assert!(t.contains("<i>Re: &lt;b&gt;urgente&lt;/b&gt;</i>"), "{t}");
        assert!(t.contains("De: Fulano &lt;x&gt; &lt;fulano@ex.com&gt;"), "{t}");
        assert!(t.contains("📥 Pessoal &amp; CIA · 🎯 90%"), "{t}");
        assert!(!t.contains("<boleto>") && !t.contains("<b>urgente"), "{t}");
    }

    #[test]
    fn texto_sem_prazo_nem_resumo_nem_nome() {
        let mut p = proposta();
        (p.due_at, p.summary, p.from_name, p.priority) = (None, String::new(), None, "low".into());
        let t = texto_da_proposta(&p);
        assert!(t.starts_with("🟢 "), "{t}");
        assert!(!t.contains("📅"), "{t}");
        assert!(t.contains("De: fulano@ex.com"), "{t}");
    }

    #[test]
    fn titulo_longo_e_cortado_em_caracteres() {
        let mut p = proposta();
        p.title = "ã".repeat(300);
        let t = texto_da_proposta(&p);
        assert!(t.contains(&format!("{}…", "ã".repeat(LIMITE_TITULO - 1))), "{t}");
    }

    #[test]
    fn cabecalho_pluraliza_e_avisa_do_resto() {
        assert!(cabecalho_do_resumo(1, 1).contains("1 proposta de tarefa esperando"));
        assert!(cabecalho_do_resumo(8, 5).contains("8 propostas de tarefa"));
        assert!(cabecalho_do_resumo(8, 5).contains("Mostrando as 5"));
        assert!(!cabecalho_do_resumo(3, 3).contains("Mostrando"));
    }

    #[test]
    fn resumo_so_na_hora_ligado_e_uma_vez_por_dia() {
        let hoje = NaiveDate::from_ymd_opt(2026, 12, 3).unwrap_or_default();
        let ontem = hoje.pred_opt();
        assert!(deve_enviar_resumo(&destino(true, "08:30", None), "08:30", hoje));
        assert!(deve_enviar_resumo(&destino(true, "08:30", ontem), "08:30", hoje));
        assert!(!deve_enviar_resumo(&destino(true, "08:30", Some(hoje)), "08:30", hoje));
        assert!(!deve_enviar_resumo(&destino(true, "08:30", None), "08:31", hoje));
        assert!(!deve_enviar_resumo(&destino(false, "08:30", None), "08:30", hoje));
    }

    #[test]
    fn confirmacao_por_acao() {
        assert_eq!(texto_confirmado(Acao::Aprovar, Some("a<b")), "✅ Tarefa criada: <b>a&lt;b</b>");
        assert_eq!(texto_confirmado(Acao::Aprovar, None), "✅ Tarefa criada.");
        assert_eq!(texto_confirmado(Acao::Ignorar, Some("x")), "🚫 Proposta ignorada.");
    }

    #[test]
    fn rotas_do_backend() {
        assert_eq!(Acao::Aprovar.rota(), "approve");
        assert_eq!(Acao::Ignorar.rota(), "dismiss");
    }
}
