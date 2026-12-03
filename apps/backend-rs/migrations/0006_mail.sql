-- Módulo de e-mail do TodoAPP: caixas IMAP, mensagens, propostas de tarefa e regras.
-- Idempotente (IF NOT EXISTS), como as demais. Datas "naive" são UTC.

CREATE TABLE IF NOT EXISTS mail_accounts (
	id varchar(36) PRIMARY KEY,
	user_id text NOT NULL,
	label text NOT NULL,
	email text NOT NULL,
	provider text NOT NULL DEFAULT 'imap',
	imap_host text NOT NULL,
	imap_port integer NOT NULL DEFAULT 993,
	imap_user text NOT NULL,
	secret_enc text NOT NULL,
	sync_days integer NOT NULL DEFAULT 30,
	enabled boolean NOT NULL DEFAULT true,
	status text NOT NULL DEFAULT 'pending',
	last_error text,
	last_sync_at timestamp,
	created_at timestamp NOT NULL DEFAULT now(),
	CONSTRAINT mail_accounts_user_email UNIQUE (user_id, email)
);
CREATE INDEX IF NOT EXISTS mail_accounts_user_idx ON mail_accounts (user_id);

CREATE TABLE IF NOT EXISTS mail_cursors (
	account_id varchar(36) NOT NULL REFERENCES mail_accounts(id) ON DELETE CASCADE,
	folder text NOT NULL,
	uidvalidity bigint NOT NULL,
	last_uid bigint NOT NULL DEFAULT 0,
	PRIMARY KEY (account_id, folder)
);

CREATE TABLE IF NOT EXISTS mail_messages (
	id varchar(36) PRIMARY KEY,
	account_id varchar(36) NOT NULL REFERENCES mail_accounts(id) ON DELETE CASCADE,
	user_id text NOT NULL,
	folder text NOT NULL DEFAULT 'INBOX',
	uidvalidity bigint NOT NULL,
	uid bigint NOT NULL,
	message_id text,
	from_name text,
	from_email text NOT NULL DEFAULT '',
	to_text text,
	subject text NOT NULL DEFAULT '',
	snippet text NOT NULL DEFAULT '',
	body_text text NOT NULL DEFAULT '',
	received_at timestamp NOT NULL,
	is_read boolean NOT NULL DEFAULT false,
	is_bulk boolean NOT NULL DEFAULT false,
	category text NOT NULL DEFAULT 'pending',
	triage_state text NOT NULL DEFAULT 'pending',
	triage_tries integer NOT NULL DEFAULT 0,
	created_at timestamp NOT NULL DEFAULT now(),
	CONSTRAINT mail_messages_uid UNIQUE (account_id, folder, uidvalidity, uid)
);
CREATE INDEX IF NOT EXISTS mail_messages_user_received_idx ON mail_messages (user_id, received_at DESC);
CREATE INDEX IF NOT EXISTS mail_messages_triage_idx ON mail_messages (triage_state) WHERE triage_state = 'pending';

CREATE TABLE IF NOT EXISTS mail_suggestions (
	id varchar(36) PRIMARY KEY,
	user_id text NOT NULL,
	message_id varchar(36) NOT NULL REFERENCES mail_messages(id) ON DELETE CASCADE,
	title text NOT NULL,
	due_at timestamp,
	priority text NOT NULL DEFAULT 'medium',
	summary text NOT NULL DEFAULT '',
	confidence real NOT NULL DEFAULT 0,
	status text NOT NULL DEFAULT 'pending',
	task_id text,
	notified_at timestamp,
	created_at timestamp NOT NULL DEFAULT now(),
	decided_at timestamp,
	CONSTRAINT mail_suggestions_message UNIQUE (message_id)
);
CREATE INDEX IF NOT EXISTS mail_suggestions_user_status_idx ON mail_suggestions (user_id, status);

CREATE TABLE IF NOT EXISTS mail_rules (
	id varchar(36) PRIMARY KEY,
	user_id text NOT NULL,
	kind text NOT NULL,
	match_type text NOT NULL,
	pattern text NOT NULL,
	created_at timestamp NOT NULL DEFAULT now(),
	CONSTRAINT mail_rules_unique UNIQUE (user_id, kind, match_type, pattern)
);

CREATE TABLE IF NOT EXISTS mail_settings (
	user_id text PRIMARY KEY,
	llm_enabled boolean NOT NULL DEFAULT true,
	digest_enabled boolean NOT NULL DEFAULT true,
	digest_time text NOT NULL DEFAULT '08:30',
	last_digest_on date
);
