//! Envio ao Telegram para o financeiro: `reply`/`editMessageText`/`answerCbQuery` do Telegraf, em cima do `App`.

use std::sync::atomic::Ordering;

use teloxide::payloads::{AnswerCallbackQuerySetters, EditMessageTextSetters, SendMessageSetters, SendPhotoSetters};
use teloxide::prelude::*;
use teloxide::types::{CallbackQueryId, FileId, InlineKeyboardMarkup, InputFile, MessageId, ParseMode, ReplyMarkup};

use crate::app::App;
use crate::money::Ev;

impl App {
    /// `ctx.reply`.
    pub async fn reply(
        &self,
        chat: i64,
        texto: &str,
        parse: Option<ParseMode>,
        markup: Option<ReplyMarkup>,
    ) -> anyhow::Result<i32> {
        let mut r = self.bot.send_message(ChatId(chat), texto);
        if let Some(p) = parse {
            r = r.parse_mode(p);
        }
        if let Some(m) = markup {
            r = r.reply_markup(m);
        }
        Ok(r.await?.id.0)
    }

    pub async fn reply_plain(&self, chat: i64, texto: &str) -> anyhow::Result<i32> {
        self.reply(chat, texto, None, None).await
    }

    pub async fn reply_html(&self, chat: i64, texto: &str) -> anyhow::Result<i32> {
        self.reply(chat, texto, Some(ParseMode::Html), None).await
    }

    /// `ctx.editMessageText` (sem teclado, a menos que `kb` venha).
    pub async fn edit(
        &self,
        chat: i64,
        mid: i32,
        texto: &str,
        parse: Option<ParseMode>,
        kb: Option<InlineKeyboardMarkup>,
    ) -> anyhow::Result<()> {
        let mut r = self.bot.edit_message_text(ChatId(chat), MessageId(mid), texto);
        if let Some(p) = parse {
            r = r.parse_mode(p);
        }
        if let Some(k) = kb {
            r = r.reply_markup(k);
        }
        r.await?;
        Ok(())
    }

    /// Edita a mensagem do botão clicado.
    pub async fn edit_cb(
        &self,
        ev: &Ev,
        texto: &str,
        parse: Option<ParseMode>,
        kb: Option<InlineKeyboardMarkup>,
    ) -> anyhow::Result<()> {
        let mid = ev
            .cb
            .as_ref()
            .and_then(|c| c.message_id)
            .ok_or_else(|| anyhow::anyhow!("sem mensagem para editar"))?;
        self.edit(ev.chat_id, mid, texto, parse, kb).await
    }

    /// `ctx.answerCbQuery(texto?)`. Só a primeira resposta vale (o Telegram recusa a segunda).
    pub async fn answer_cb(&self, ev: &Ev, texto: Option<&str>) {
        let Some(c) = &ev.cb else { return };
        if c.answered.swap(true, Ordering::SeqCst) {
            return;
        }
        let mut r = self.bot.answer_callback_query(CallbackQueryId(c.id.clone()));
        if let Some(t) = texto {
            r = r.text(t);
        }
        if let Err(e) = r.await {
            tracing::warn!("answerCbQuery falhou: {e}");
        }
    }

    pub async fn delete_message(&self, chat: i64, mid: i32) -> anyhow::Result<()> {
        self.bot.delete_message(ChatId(chat), MessageId(mid)).await?;
        Ok(())
    }

    pub async fn send_photo(&self, chat: i64, png: Vec<u8>, legenda: &str) -> anyhow::Result<()> {
        self.bot
            .send_photo(ChatId(chat), InputFile::memory(png).file_name("grafico.png"))
            .caption(legenda)
            .await?;
        Ok(())
    }

    /// Baixa um arquivo do Telegram (`getFile` + download).
    pub async fn download(&self, file_id: &str) -> anyhow::Result<Vec<u8>> {
        let f = self.bot.get_file(FileId(file_id.to_string())).await?;
        crate::transcrever::baixar_arquivo(&self.http, &self.cfg.telegram_token, &f.path).await
    }

    /// `loginhub_id` do usuário deste evento (pelo back-end, com cache curto).
    pub async fn uid(&self, ev: &Ev) -> Option<String> {
        self.money.user_id(ev.from_id).await
    }
}
