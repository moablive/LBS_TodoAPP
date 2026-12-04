-- HTML limpo da mensagem, para exibir como no original. NULL = mensagem anterior a esta coluna (buscada no servidor ao abrir);
-- texto vazio = a mensagem não tem corpo exibível.
ALTER TABLE mail_messages ADD COLUMN IF NOT EXISTS body_html text;
