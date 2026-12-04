-- Pastas de cada caixa: a lista vem do servidor IMAP (LIST) e o usuário liga/desliga a sincronização por pasta.
CREATE TABLE IF NOT EXISTS mail_folders (
	account_id varchar(36) NOT NULL REFERENCES mail_accounts(id) ON DELETE CASCADE,
	folder text NOT NULL,
	role text NOT NULL DEFAULT 'other',
	enabled boolean NOT NULL DEFAULT false,
	PRIMARY KEY (account_id, folder)
);
ALTER TABLE mail_accounts ADD COLUMN IF NOT EXISTS folders_listed_at timestamp;
-- As mensagens já guardadas são todas da Caixa de entrada.
INSERT INTO mail_folders (account_id, folder, role, enabled)
SELECT DISTINCT account_id, folder, 'inbox', true FROM mail_messages
ON CONFLICT DO NOTHING;
