//! Fluxos passo a passo (as "wizard scenes" do Telegraf): adicionar tarefa,
//! concluir, remover, nova lista e reunião por áudio.
//!
//! O estado de cada chat mora em `App` (memória). Enquanto há wizard ativo, ele
//! consome os updates do chat — como a Stage do Telegraf.

use anyhow::Result;
use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime, NaiveTime};
use teloxide::types::{ChatId, FileId};

use crate::app::{App, inline, so_cancelar};
use crate::db::Task;
use crate::fmt::{carimbo_br, esc_html};
use crate::tempo::{self, hora_minuto, para_hora_de_parede, parede_para_instante};
use crate::{ai, handlers};

#[derive(Clone, Copy)]
pub enum Cena {
    AddTask,
    RemoveTask,
    CompleteTask,
    AddGroup,
    Meeting,
}

/// Reunião entendida pela IA, à espera do "Agendar".
#[derive(Clone)]
pub struct Reuniao {
    titulo: String,
    /// Hora de parede, "2026-09-17 15:00:00".
    inicio: String,
    duracao_minutos: i64,
    group_id: Option<String>,
}

#[derive(Clone)]
pub enum Wizard {
    AddGroup,
    AddTaskGroup,
    AddTaskDesc { group: Option<String> },
    AddTaskDate { group: Option<String>, desc: String },
    AddTaskTime { group: Option<String>, desc: String, date: NaiveDate },
    RemoveTask,
    CompleteGroup,
    CompleteIndex { tasks: Vec<Task> },
    MeetingVoice,
    MeetingConfirm { reuniao: Reuniao },
}

pub enum Entrada {
    Texto(String),
    Voz(FileId),
    Callback(String),
    Outro,
}

const CANCELADO: &str = "❌ Operação cancelada.";

fn eh_cancel(e: &Entrada) -> bool {
    matches!(e, Entrada::Callback(d) if d == "cancel")
}

/// Teclado das listas, usado por "adicionar" e "concluir".
async fn pedir_lista(app: &App, chat: ChatId, user_id: &str, pergunta: &str) -> Result<()> {
    let groups = app.db.list_groups(user_id).await?;
    let mut linhas: Vec<Vec<(&str, String)>> = Vec::new();
    // Os rótulos dos botões são texto do usuário: ficam fora do `&str` estático.
    let rotulos: Vec<(String, String)> = groups
        .iter()
        .map(|g| (format!("📁 {}", g.name), format!("group_{}", g.id)))
        .collect();
    for (rotulo, data) in &rotulos {
        linhas.push(vec![(rotulo.as_str(), data.clone())]);
    }
    linhas.push(vec![("📌 Geral (Nenhuma lista)", "group_none".into())]);
    linhas.push(vec![("❌ Cancelar", "cancel".into())]);
    app.html_inline(chat, pergunta, inline(linhas)).await?;
    Ok(())
}

/// Abre a cena (primeiro passo) e deixa o estado pronto para o próximo update.
pub async fn entrar(app: &App, chat: ChatId, tg: i64, cena: Cena) -> Result<()> {
    match cena {
        Cena::AddGroup => {
            app.html_inline(chat, "📁 <b>Nova Lista</b>\n\nPor favor, digite o nome da lista:", so_cancelar())
                .await?;
            app.set_wizard(chat.0, Wizard::AddGroup);
        }
        Cena::RemoveTask => {
            app.html_inline(
                chat,
                "🗑 <b>Remover Tarefa</b>\n\nPor favor, envie o <b>ID</b> da tarefa que deseja remover:\n<i>(Dica: Use \"📋 Listar Tarefas\" para ver os IDs)</i>",
                so_cancelar(),
            )
            .await?;
            app.set_wizard(chat.0, Wizard::RemoveTask);
        }
        Cena::AddTask | Cena::CompleteTask => {
            let user_id = match app.user_id(tg).await {
                Ok(Some(u)) => u,
                Ok(None) => {
                    app.plain(chat, "Usuário não encontrado.").await?;
                    return Ok(());
                }
                Err(e) => {
                    tracing::error!("{e:#}");
                    app.plain(chat, "Erro ao carregar listas.").await?;
                    return Ok(());
                }
            };
            let (pergunta, estado) = match cena {
                Cena::AddTask => (
                    "📝 <b>Nova Tarefa</b>\n\nEm qual lista deseja adicionar esta tarefa?",
                    Wizard::AddTaskGroup,
                ),
                _ => (
                    "✅ <b>Concluir Tarefa</b>\n\nDe qual lista você deseja concluir uma tarefa?",
                    Wizard::CompleteGroup,
                ),
            };
            if let Err(e) = pedir_lista(app, chat, &user_id, pergunta).await {
                tracing::error!("{e:#}");
                app.plain(chat, "Erro ao carregar listas.").await?;
                return Ok(());
            }
            app.set_wizard(chat.0, estado);
        }
        Cena::Meeting => {
            app.html_inline(
                chat,
                "🎤 <b>Agendar reunião por áudio</b>\n\n\
                 Mande um áudio dizendo <b>o quê</b>, <b>quando</b> e <b>por quanto tempo</b>.\n\n\
                 <i>Ex.: \"reunião com o contador amanhã às 15 horas, uma hora e meia\"</i>\n\n\
                 Sem a duração, eu considero 1 hora.",
                so_cancelar(),
            )
            .await?;
            app.set_wizard(chat.0, Wizard::MeetingVoice);
        }
    }
    Ok(())
}

/// Processa um update do chat com wizard ativo.
pub async fn passo(app: &App, chat: ChatId, tg: i64, w: Wizard, e: Entrada) -> Result<()> {
    match w {
        Wizard::AddGroup => nova_lista(app, chat, tg, e).await,
        Wizard::RemoveTask => remover(app, chat, tg, e).await,
        Wizard::AddTaskGroup => add_escolhe_lista(app, chat, e).await,
        Wizard::AddTaskDesc { group } => add_descricao(app, chat, group, e).await,
        Wizard::AddTaskDate { group, desc } => add_data(app, chat, tg, group, desc, e).await,
        Wizard::AddTaskTime { group, desc, date } => add_hora(app, chat, tg, group, desc, date, e).await,
        Wizard::CompleteGroup => concluir_lista(app, chat, tg, e).await,
        Wizard::CompleteIndex { tasks } => concluir_numero(app, chat, tg, tasks, e).await,
        Wizard::MeetingVoice => reuniao_audio(app, chat, tg, e).await,
        Wizard::MeetingConfirm { reuniao } => reuniao_confirma(app, chat, tg, reuniao, e).await,
    }
}

async fn cancelar(app: &App, chat: ChatId, com_menu: bool) -> Result<()> {
    app.leave_wizard(chat.0);
    if com_menu {
        app.plain_menu(chat, CANCELADO).await?;
    } else {
        app.plain(chat, CANCELADO).await?;
    }
    Ok(())
}

// ── Nova lista ──────────────────────────────────────────────────────────────

async fn nova_lista(app: &App, chat: ChatId, tg: i64, e: Entrada) -> Result<()> {
    if eh_cancel(&e) {
        return cancelar(app, chat, true).await;
    }
    let Entrada::Texto(nome) = e else { return Ok(()) };
    let nome = nome.trim();

    app.leave_wizard(chat.0);
    let resultado: Result<()> = async {
        let Some(user_id) = app.user_id(tg).await? else {
            app.plain(chat, "Usuário não encontrado.").await?;
            return Ok(());
        };
        let g = app.db.create_group(&user_id, nome).await?;
        app.html_menu(chat, &format!("✅ Lista <b>{}</b> criada com sucesso!", esc_html(&g.name))).await?;
        Ok(())
    }
    .await;
    if let Err(err) = resultado {
        tracing::error!("Erro ao criar lista via wizard: {err:#}");
        app.plain_menu(chat, "Ocorreu um erro ao criar a lista.").await?;
    }
    Ok(())
}

// ── Remover tarefa ──────────────────────────────────────────────────────────

async fn remover(app: &App, chat: ChatId, tg: i64, e: Entrada) -> Result<()> {
    if eh_cancel(&e) {
        return cancelar(app, chat, true).await;
    }
    let Entrada::Texto(id) = e else { return Ok(()) };
    let id = id.trim().to_string();

    app.leave_wizard(chat.0);
    let resultado: Result<()> = async {
        let Some(user_id) = app.user_id(tg).await? else {
            app.plain(chat, "Usuário não encontrado.").await?;
            return Ok(());
        };
        app.db.remove_task(&user_id, &id).await?;
        app.html_menu(chat, &format!("✅ Tarefa <code>{}</code> removida com sucesso.", esc_html(&id))).await?;
        Ok(())
    }
    .await;
    if let Err(err) = resultado {
        tracing::error!("Erro ao remover tarefa via wizard: {err:#}");
        app.plain_menu(chat, "Ocorreu um erro ao remover a tarefa. Verifique se o ID está correto.").await?;
    }
    Ok(())
}

// ── Adicionar tarefa ────────────────────────────────────────────────────────

/// "group_<id>" / "group_none" → Some(None) = Geral; Some(Some(id)) = lista.
fn escolha_de_lista(data: &str) -> Option<Option<String>> {
    let id = data.strip_prefix("group_")?;
    Some((id != "none").then(|| id.to_string()))
}

async fn add_escolhe_lista(app: &App, chat: ChatId, e: Entrada) -> Result<()> {
    if eh_cancel(&e) {
        return cancelar(app, chat, false).await;
    }
    if let Entrada::Callback(data) = &e
        && let Some(group) = escolha_de_lista(data) {
            app.html_inline(chat, "Por favor, digite a descrição da tarefa:", so_cancelar()).await?;
            app.set_wizard(chat.0, Wizard::AddTaskDesc { group });
        }
    Ok(())
}

fn teclado_pular(pular: &str) -> teloxide::types::InlineKeyboardMarkup {
    inline(vec![
        vec![("⏭ Pular", pular.to_string())],
        vec![("❌ Cancelar", "cancel".into())],
    ])
}

async fn add_descricao(app: &App, chat: ChatId, group: Option<String>, e: Entrada) -> Result<()> {
    if eh_cancel(&e) {
        return cancelar(app, chat, true).await;
    }
    let Entrada::Texto(desc) = e else { return Ok(()) };
    app.html_inline(
        chat,
        "📅 <b>Data (Opcional)</b>\n\nEnvie a data para a tarefa (ex: 25/12/2026, hoje, amanhã).",
        teclado_pular("skip_date"),
    )
    .await?;
    app.set_wizard(chat.0, Wizard::AddTaskDate { group, desc });
    Ok(())
}

/// "hoje", "amanhã", "dd/mm[/aaaa]" ou "aaaa-mm-dd".
pub fn parse_data(texto: &str, hoje: NaiveDate) -> Option<NaiveDate> {
    let t = texto.trim().to_lowercase();
    match t.as_str() {
        "hoje" => return Some(hoje),
        "amanhã" | "amanha" => return Some(hoje + Duration::days(1)),
        _ => {}
    }
    if t.contains('/') {
        let partes: Vec<&str> = t.split('/').collect();
        if partes.len() != 2 && partes.len() != 3 {
            return None;
        }
        let dia: u32 = partes[0].trim().parse().ok()?;
        let mes: u32 = partes[1].trim().parse().ok()?;
        let ano: i32 = match partes.get(2) {
            Some(a) => {
                let a: i32 = a.trim().parse().ok()?;
                if a < 100 { a + 2000 } else { a }
            }
            None => hoje.year(),
        };
        return NaiveDate::from_ymd_opt(ano, mes, dia);
    }
    NaiveDate::parse_from_str(&t, "%Y-%m-%d").ok()
}

async fn add_data(app: &App, chat: ChatId, tg: i64, group: Option<String>, desc: String, e: Entrada) -> Result<()> {
    match e {
        Entrada::Callback(d) if d == "cancel" => cancelar(app, chat, true).await,
        Entrada::Callback(d) if d == "skip_date" => finalizar_tarefa(app, chat, tg, group, desc, None).await,
        Entrada::Texto(t) => match parse_data(&t, tempo::agora_local().date()) {
            Some(date) => {
                app.html_inline(
                    chat,
                    "⏰ <b>Hora (Opcional)</b>\n\nEnvie a hora para a tarefa (ex: 14:30).",
                    teclado_pular("skip_time"),
                )
                .await?;
                app.set_wizard(chat.0, Wizard::AddTaskTime { group, desc, date });
                Ok(())
            }
            None => {
                app.bot_texto_inline(
                    chat,
                    "⚠️ Formato de data inválido. Tente novamente (ex: 25/12/2026, hoje, amanhã), ou clique em \"⏭ Pular\".",
                    teclado_pular("skip_date"),
                )
                .await
            }
        },
        _ => Ok(()),
    }
}

async fn add_hora(
    app: &App,
    chat: ChatId,
    tg: i64,
    group: Option<String>,
    desc: String,
    date: NaiveDate,
    e: Entrada,
) -> Result<()> {
    let parede: NaiveDateTime = match e {
        Entrada::Callback(d) if d == "cancel" => return cancelar(app, chat, true).await,
        // Sem hora, meia-noite de São Paulo.
        Entrada::Callback(d) if d == "skip_time" => date.and_time(NaiveTime::MIN),
        Entrada::Texto(t) => match hora_minuto(&t) {
            Some((h, m)) => match date.and_hms_opt(h, m, 0) {
                Some(p) => p,
                None => return Ok(()),
            },
            None => {
                return app
                    .bot_texto_inline(
                        chat,
                        "⚠️ Formato de hora inválido. Tente novamente (ex: 14:30), ou clique em \"⏭ Pular\".",
                        teclado_pular("skip_time"),
                    )
                    .await;
            }
        },
        _ => return Ok(()),
    };
    let quando = parede_para_instante(parede).naive_utc();
    finalizar_tarefa(app, chat, tg, group, desc, Some(quando)).await
}

async fn finalizar_tarefa(
    app: &App,
    chat: ChatId,
    tg: i64,
    group: Option<String>,
    desc: String,
    quando: Option<NaiveDateTime>,
) -> Result<()> {
    app.leave_wizard(chat.0);
    let resultado: Result<()> = async {
        let Some(user_id) = app.user_id(tg).await? else {
            app.plain_menu(chat, "Usuário não encontrado.").await?;
            return Ok(());
        };
        let task = app.db.add_task(&user_id, &desc, quando, group.as_deref(), None).await?;

        let mut msg = format!(
            "✅ <b>Tarefa adicionada com sucesso!</b>\n\n🔹 <b>ID:</b> <code>{}</code>\n📝 <b>Descrição:</b> {}",
            task.id,
            esc_html(&task.description)
        );
        if let Some(q) = task.scheduled_at {
            msg += &format!("\n⏰ <b>Agendada para:</b> {}", carimbo_br(q));
        }
        app.html_menu(chat, &msg).await?;
        handlers::listar(app, chat, tg).await
    }
    .await;
    if let Err(err) = resultado {
        tracing::error!("Erro ao adicionar tarefa via wizard: {err:#}");
        app.plain_menu(chat, "Ocorreu um erro ao adicionar a tarefa.").await?;
    }
    Ok(())
}

// ── Concluir tarefa ─────────────────────────────────────────────────────────

async fn concluir_lista(app: &App, chat: ChatId, tg: i64, e: Entrada) -> Result<()> {
    if eh_cancel(&e) {
        return cancelar(app, chat, true).await;
    }
    let Entrada::Callback(data) = e else { return Ok(()) };
    let Some(group) = escolha_de_lista(&data) else { return Ok(()) };

    let resultado: Result<()> = async {
        let Some(user_id) = app.user_id(tg).await? else {
            app.leave_wizard(chat.0);
            return Ok(());
        };
        let doa_lista: Vec<Task> = app
            .db
            .list_tasks(&user_id)
            .await?
            .into_iter()
            .filter(|t| t.group_id == group)
            .collect();

        if doa_lista.is_empty() {
            app.plain(chat, "Nenhuma tarefa ativa encontrada nesta lista.").await?;
            app.leave_wizard(chat.0);
            return Ok(());
        }

        let mut msg = String::from("Selecione o número da tarefa que deseja marcar como concluída:\n\n");
        for (i, t) in doa_lista.iter().enumerate() {
            msg += &format!("<b>{}</b> - {}\n", i + 1, esc_html(&t.description));
        }
        app.longo(chat, &msg, Some(so_cancelar().into())).await?;
        app.set_wizard(chat.0, Wizard::CompleteIndex { tasks: doa_lista });
        Ok(())
    }
    .await;
    if let Err(err) = resultado {
        tracing::error!("Erro ao listar tarefas do grupo: {err:#}");
        app.plain(chat, "Erro ao carregar as tarefas da lista.").await?;
        app.leave_wizard(chat.0);
    }
    Ok(())
}

async fn concluir_numero(app: &App, chat: ChatId, tg: i64, tasks: Vec<Task>, e: Entrada) -> Result<()> {
    if eh_cancel(&e) {
        return cancelar(app, chat, true).await;
    }
    let Entrada::Texto(texto) = e else { return Ok(()) };

    let indice = texto
        .trim()
        .parse::<usize>()
        .ok()
        .and_then(|n| n.checked_sub(1))
        .filter(|i| *i < tasks.len());
    let Some(i) = indice else {
        app.bot_texto_inline(
            chat,
            "⚠️ Número inválido. Digite um dos números da lista acima, ou cancele a operação.",
            so_cancelar(),
        )
        .await?;
        return Ok(());
    };
    let Some(tarefa) = tasks.get(i) else { return Ok(()) };

    app.leave_wizard(chat.0);
    let resultado: Result<()> = async {
        let Some(user_id) = app.user_id(tg).await? else { return Ok(()) };
        app.db.complete_task(&user_id, &tarefa.id).await?;
        app.html_menu(
            chat,
            &format!("🎉 Fantástico! A tarefa <b>\"{}\"</b> foi marcada como concluída!", esc_html(&tarefa.description)),
        )
        .await?;
        Ok(())
    }
    .await;
    if let Err(err) = resultado {
        tracing::error!("Erro ao concluir tarefa via wizard: {err:#}");
        app.plain_menu(chat, "Ocorreu um erro ao concluir a tarefa.").await?;
    }
    Ok(())
}

// ── Reunião por áudio ───────────────────────────────────────────────────────

const DIAS_CURTOS: [&str; 7] = ["domingo", "segunda", "terça", "quarta", "quinta", "sexta", "sábado"];

/// "segunda, 02/12/2026 · 15:00 às 16:00"
pub fn formatar_quando(carimbo: &str, duracao: i64) -> String {
    let Some(d) = para_hora_de_parede(carimbo) else {
        return carimbo.to_string();
    };
    let fim = ai::fim_do_compromisso(d, duracao);
    format!(
        "{}, {} · {} às {}",
        DIAS_CURTOS[tempo::dia_da_semana(d.date())],
        d.format("%d/%m/%Y"),
        d.format("%H:%M"),
        fim.format("%H:%M")
    )
}

fn botoes_confirmar() -> teloxide::types::InlineKeyboardMarkup {
    inline(vec![
        vec![("✅ Agendar", "confirmar".into())],
        vec![("🎤 Gravar de novo", "regravar".into())],
        vec![("❌ Cancelar", "cancel".into())],
    ])
}

async fn reuniao_audio(app: &App, chat: ChatId, tg: i64, e: Entrada) -> Result<()> {
    if eh_cancel(&e) {
        return cancelar(app, chat, true).await;
    }
    let Entrada::Voz(file_id) = e else {
        if matches!(e, Entrada::Texto(_) | Entrada::Outro) {
            app.html(chat, "Preciso de uma <b>mensagem de voz</b> para entender a reunião. Grave e mande aqui.").await?;
        }
        return Ok(());
    };

    let Some(user_id) = app.user_id(tg).await? else {
        app.plain_menu(chat, "Não foi possível identificar o usuário.").await?;
        app.leave_wizard(chat.0);
        return Ok(());
    };
    let espera = app.plain(chat, "🎙️ Ouvindo o áudio...").await?;

    let resultado: Result<()> = async {
        let transcricao = handlers::transcrever_voz(app, file_id).await?;
        if transcricao.trim().is_empty() {
            app.editar_plain(chat, espera.id, "Não consegui escutar nada. Tente gravar de novo, mais perto do microfone.")
                .await?;
            return Ok(()); // segue na mesma etapa, esperando outro áudio
        }
        let falado = esc_html(&transcricao);

        app.editar_html(chat, espera.id, &format!("🗣️ <i>\"{falado}\"</i>\n\n🧠 Entendendo a reunião...")).await?;

        let grupos = app.db.list_groups(&user_id).await?;
        let r = ai::extrair_reuniao(&app.http, &app.cfg, &transcricao, &grupos).await?;

        let Some(inicio) = r.inicio.clone() else {
            app.editar_html(
                chat,
                espera.id,
                &format!(
                    "🗣️ <i>\"{falado}\"</i>\n\n❓ Entendi o assunto, mas <b>não achei a data e a hora</b>.\n\
                     Grave de novo dizendo quando é — por exemplo, \"quinta às 15 horas\"."
                ),
            )
            .await?;
            return Ok(()); // continua esperando áudio
        };

        let grupo = r.group_name.as_ref().and_then(|n| {
            grupos.iter().find(|g| g.name.to_lowercase() == n.to_lowercase())
        });

        app.editar_html_inline(
            chat,
            espera.id,
            &format!(
                "🗣️ <i>\"{falado}\"</i>\n\n📅 <b>Confere para eu agendar?</b>\n\n📝 <b>{}</b>\n🕒 {}\n⏱️ {} min\n📁 {}",
                esc_html(&r.titulo),
                formatar_quando(&inicio, r.duracao_minutos),
                r.duracao_minutos,
                esc_html(grupo.map_or("Sem lista", |g| g.name.as_str()))
            ),
            botoes_confirmar(),
        )
        .await?;

        // Quem grava é a etapa seguinte, depois do OK.
        app.set_wizard(
            chat.0,
            Wizard::MeetingConfirm {
                reuniao: Reuniao {
                    titulo: r.titulo,
                    inicio,
                    duracao_minutos: r.duracao_minutos,
                    group_id: grupo.map(|g| g.id.clone()),
                },
            },
        );
        Ok(())
    }
    .await;

    if let Err(err) = resultado {
        tracing::error!("Erro na reunião por áudio: {err:#}");
        let _ = app.editar_plain(chat, espera.id, &format!("❌ Não deu certo: {err}")).await;
        app.plain_menu(chat, "Tente de novo em instantes.").await?;
        app.leave_wizard(chat.0);
    }
    Ok(())
}

async fn reuniao_confirma(app: &App, chat: ChatId, tg: i64, r: Reuniao, e: Entrada) -> Result<()> {
    let Entrada::Callback(acao) = e else { return Ok(()) };

    match acao.as_str() {
        "cancel" => {
            app.leave_wizard(chat.0);
            app.plain_menu(chat, "❌ Reunião descartada.").await?;
            return Ok(());
        }
        "regravar" => {
            app.plain(chat, "🎤 Pode mandar o áudio de novo.").await?;
            app.set_wizard(chat.0, Wizard::MeetingVoice);
            return Ok(());
        }
        "confirmar" => {}
        _ => return Ok(()),
    }

    app.leave_wizard(chat.0);
    let resultado: Result<()> = async {
        let Some(user_id) = app.user_id(tg).await? else {
            app.plain_menu(chat, "Não foi possível identificar o usuário.").await?;
            return Ok(());
        };
        // `inicio` é hora de PAREDE: o que a pessoa falou e conferiu na tela. A
        // coluna guarda UTC, então a virada é aqui, no último passo.
        let Some(parede) = para_hora_de_parede(&r.inicio) else {
            app.plain_menu(chat, "❌ Não entendi a data direito. Vamos de novo.").await?;
            return Ok(());
        };
        let duracao = i32::try_from(r.duracao_minutos).ok();
        app.db
            .add_task(
                &user_id,
                &r.titulo,
                Some(parede_para_instante(parede).naive_utc()),
                r.group_id.as_deref(),
                duracao,
            )
            .await?;

        app.html_menu(
            chat,
            &format!(
                "✅ <b>Reunião agendada!</b>\n\n📝 {}\n🕒 {}\n\nEla já está no calendário do app, e eu te aviso antes.",
                esc_html(&r.titulo),
                formatar_quando(&r.inicio, r.duracao_minutos)
            ),
        )
        .await?;
        Ok(())
    }
    .await;
    if let Err(err) = resultado {
        tracing::error!("Erro ao gravar reunião: {err:#}");
        app.plain_menu(chat, "❌ Não consegui salvar a reunião.").await?;
    }
    Ok(())
}

#[cfg(test)]
mod testes {
    use super::*;

    fn d(y: i32, m: u32, dia: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, dia).unwrap_or_default()
    }

    #[test]
    fn datas_do_wizard() {
        let hoje = d(2026, 12, 2);
        assert_eq!(parse_data("hoje", hoje), Some(hoje));
        assert_eq!(parse_data("Amanhã", hoje), Some(d(2026, 12, 3)));
        assert_eq!(parse_data("amanha", hoje), Some(d(2026, 12, 3)));
        assert_eq!(parse_data("25/12/2026", hoje), Some(d(2026, 12, 25)));
        assert_eq!(parse_data("25/12", hoje), Some(d(2026, 12, 25)));
        assert_eq!(parse_data("2027-01-05", hoje), Some(d(2027, 1, 5)));
        assert_eq!(parse_data("31/02/2026", hoje), None);
        assert_eq!(parse_data("depois", hoje), None);
        assert_eq!(parse_data("1/2/3/4", hoje), None);
    }

    #[test]
    fn escolha_de_lista_do_botao() {
        assert_eq!(escolha_de_lista("group_none"), Some(None));
        assert_eq!(escolha_de_lista("group_ab12"), Some(Some("ab12".to_string())));
        assert_eq!(escolha_de_lista("cancel"), None);
    }

    #[test]
    fn quando_por_extenso() {
        // 2026-12-02 é uma quarta-feira.
        assert_eq!(formatar_quando("2026-12-02 15:00:00", 90), "quarta, 02/12/2026 · 15:00 às 16:30");
        assert_eq!(formatar_quando("lixo", 60), "lixo");
    }
}
