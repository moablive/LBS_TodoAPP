//! Fluxos de conversa (as "wizard scenes" do Telegraf), com estado por chat em memória.
//!
//! Cada cena tem um cursor de passo. Com uma cena ativa, TODO update do chat vai para
//! ela (como o `Stage` do Telegraf): primeiro os comandos/ações da própria cena, depois o passo.

pub mod attach;
pub mod change;
pub mod register;
pub mod scan;
pub mod view;

use crate::app::App;
use crate::money::Ev;
use crate::money::handlers::start::send_main_menu;
use crate::money::ui;
use teloxide::types::{ParseMode, ReplyMarkup};

/// `parse_mode: 'Markdown'` do Telegraf (modo legado do Telegram, mantido por paridade).
#[allow(deprecated)]
pub const MD: ParseMode = ParseMode::Markdown;

pub enum Scene {
    Register(register::State),
    Scan(scan::State),
    Attach(attach::State),
    Change(change::State),
    View(view::State),
}

/// Resultado de um passo: continua na cena ou sai dela.
#[derive(Debug, PartialEq, Eq)]
pub enum Flow {
    Stay,
    Leave,
}

#[derive(Debug, Clone, Copy)]
pub enum Kind {
    Register,
    Scan,
    Attach,
    Change,
    View,
}

/// O texto é o comando `/cmd` (com ou sem argumentos e `@bot`)?
pub fn is_command(texto: &str, cmd: &str) -> bool {
    let Some(resto) = texto.strip_prefix('/') else {
        return false;
    };
    let Some(resto) = resto.strip_prefix(cmd) else {
        return false;
    };
    resto.is_empty() || resto.starts_with('@') || resto.starts_with(char::is_whitespace)
}

/// `ctx.scene.enter(X)`: cria a cena e já roda o passo 0 com o update atual.
pub async fn enter(app: &App, ev: &Ev, kind: Kind) -> anyhow::Result<()> {
    let mut cena = match kind {
        Kind::Register => Scene::Register(Default::default()),
        Kind::Scan => Scene::Scan(Default::default()),
        Kind::Attach => Scene::Attach(Default::default()),
        Kind::Change => Scene::Change(Default::default()),
        Kind::View => Scene::View(Default::default()),
    };
    if run_step(app, ev, &mut cena).await? == Flow::Stay {
        app.money.put_scene(ev.chat_id, cena);
    }
    Ok(())
}

async fn run_step(app: &App, ev: &Ev, cena: &mut Scene) -> anyhow::Result<Flow> {
    match cena {
        Scene::Register(s) => register::step(app, ev, s).await,
        Scene::Scan(s) => scan::step(app, ev, s).await,
        Scene::Attach(s) => attach::step(app, ev, s).await,
        Scene::Change(s) => change::step(app, ev, s).await,
        Scene::View(s) => view::step(app, ev, s).await,
    }
}

/// Cenas que registram `action('cancel_wizard')` no nível da cena.
fn cancela_por_acao(cena: &Scene) -> bool {
    matches!(cena, Scene::Register(_) | Scene::Attach(_) | Scene::View(_))
}

/// Trata um update com a cena ativa.
pub async fn handle(app: &App, ev: &Ev, cena: &mut Scene) -> anyhow::Result<Flow> {
    if let Some(t) = ev.text() {
        if is_command(t, "cancelar") {
            let texto = if matches!(cena, Scene::View(_)) {
                "Visualização cancelada."
            } else {
                "Operação cancelada."
            };
            app.reply(ev.chat_id, texto, None, Some(ReplyMarkup::Keyboard(ui::main_menu())))
                .await?;
            return Ok(Flow::Leave);
        }
        if is_command(t, "start") {
            send_main_menu(app, ev).await?;
            return Ok(Flow::Leave);
        }
    }
    if ev.cb_data() == Some("cancel_wizard") && cancela_por_acao(cena) {
        app.answer_cb(ev, None).await;
        app.edit_cb(ev, "Operação cancelada.", None, None).await?;
        send_main_menu(app, ev).await?;
        return Ok(Flow::Leave);
    }
    run_step(app, ev, cena).await
}

/// `base64.length > 5 MB * 1.34` (limite de comprovante do Node).
pub fn grande_demais(bytes: usize) -> bool {
    let b64 = bytes.div_ceil(3) * 4;
    b64 as f64 > 5.0 * 1024.0 * 1024.0 * 1.34
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comandos() {
        assert!(is_command("/start", "start"));
        assert!(is_command("/start@meu_bot", "start"));
        assert!(is_command("/start x", "start"));
        assert!(!is_command("/startx", "start"));
        assert!(!is_command("start", "start"));
    }

    #[test]
    fn limite_de_5mb() {
        assert!(!grande_demais(5 * 1024 * 1024));
        assert!(grande_demais(6 * 1024 * 1024));
    }
}
