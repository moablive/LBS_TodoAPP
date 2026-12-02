-- NotesAPP integrado ao TodoAPP (02/12/2026). Tabelas das notas, com prefixo `note_` para não colidir
-- com as de tarefas. user_settings, telegram_link_tokens, push_subscriptions e user_integrations já
-- existem no TodoAPP e passam a servir aos dois. Idempotente (IF NOT EXISTS), como as demais.
CREATE TABLE IF NOT EXISTS note_workspaces (
    id varchar(36) PRIMARY KEY,
    user_id varchar(50) NOT NULL,
    name varchar(120) NOT NULL,
    icon text,
    "order" integer NOT NULL DEFAULT 0,
    created_at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX IF NOT EXISTS note_workspaces_user_idx ON note_workspaces (user_id);

CREATE TABLE IF NOT EXISTS note_folders (
    id varchar(36) PRIMARY KEY,
    user_id varchar(50) NOT NULL,
    name varchar(120) NOT NULL,
    parent_id varchar(36),
    workspace_id varchar(36) REFERENCES note_workspaces(id) ON DELETE CASCADE,
    icon text,
    "order" integer NOT NULL DEFAULT 0,
    created_at timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE IF NOT EXISTS notes (
    id varchar(36) PRIMARY KEY,
    user_id varchar(50) NOT NULL,
    title varchar(255) NOT NULL,
    content text,
    folder_id varchar(36) REFERENCES note_folders(id) ON DELETE SET NULL,
    workspace_id varchar(36) REFERENCES note_workspaces(id) ON DELETE CASCADE,
    is_evergreen boolean NOT NULL DEFAULT false,
    is_favorite boolean NOT NULL DEFAULT false,
    cover_image text,
    cover_position_y integer NOT NULL DEFAULT 50,
    icon text,
    remind_at timestamptz,
    reminder_sent_at timestamptz,
    parent_id varchar(36) REFERENCES notes(id) ON DELETE CASCADE,
    "order" integer NOT NULL DEFAULT 0,
    deleted_at timestamptz,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX IF NOT EXISTS notes_user_idx ON notes (user_id);
CREATE INDEX IF NOT EXISTS notes_deleted_idx ON notes (user_id, deleted_at);
CREATE INDEX IF NOT EXISTS notes_folder_idx ON notes (folder_id);
CREATE INDEX IF NOT EXISTS notes_parent_idx ON notes (parent_id);
CREATE INDEX IF NOT EXISTS notes_workspace_idx ON notes (user_id, workspace_id);

CREATE TABLE IF NOT EXISTS note_labels (
    id varchar(36) PRIMARY KEY,
    name varchar(50) NOT NULL,
    color varchar(20),
    user_id varchar(50) NOT NULL
);

CREATE TABLE IF NOT EXISTS note_label_map (
    note_id varchar(36) NOT NULL REFERENCES notes(id) ON DELETE CASCADE,
    tag_id varchar(36) NOT NULL REFERENCES note_labels(id) ON DELETE CASCADE,
    PRIMARY KEY (note_id, tag_id)
);

CREATE TABLE IF NOT EXISTS note_links (
    source_note_id varchar(36) NOT NULL REFERENCES notes(id) ON DELETE CASCADE,
    target_note_id varchar(36) NOT NULL REFERENCES notes(id) ON DELETE CASCADE,
    PRIMARY KEY (source_note_id, target_note_id)
);

-- Resumo diário das notas (era `reminder_settings` do NotesAPP; o nome já é do TodoAPP).
CREATE TABLE IF NOT EXISTS note_reminder_settings (
    user_id varchar(50) PRIMARY KEY,
    notify_push boolean NOT NULL DEFAULT true,
    notify_telegram boolean NOT NULL DEFAULT true,
    display_name varchar(60),
    daily_digest_enabled boolean NOT NULL DEFAULT true,
    daily_digest_time varchar(5) NOT NULL DEFAULT '08:00',
    updated_at timestamptz NOT NULL DEFAULT now()
);
