use crate::app::App;
use crate::money::Ev;
use crate::money::ui;
use teloxide::types::ReplyMarkup;

/// Valida o vínculo e mostra o submenu financeiro (`/dinheiro` e saída das cenas).
pub async fn send_main_menu(app: &App, ev: &Ev) -> anyhow::Result<()> {
    if app.uid(ev).await.is_none() {
        app.reply_plain(ev.chat_id, "Seu usuário não está vinculado ao Não Te Esquece!")
            .await?;
        return Ok(());
    }
    app.reply(
        ev.chat_id,
        "💰 <b>Dinheiro</b>\n\nO que deseja fazer?",
        Some(teloxide::types::ParseMode::Html),
        Some(ReplyMarkup::Keyboard(ui::main_menu())),
    )
    .await?;
    Ok(())
}
