-- Aviso de lembrete de nota por Telegram (feito pelo bot) tem o seu próprio carimbo de "já avisei",
-- separado de `reminder_sent_at` (que é do push, no backend): um canal não pode silenciar o outro.
ALTER TABLE notes ADD COLUMN IF NOT EXISTS telegram_reminder_sent_at timestamptz;
