-- MoneyAPP integrado ao TodoAPP (04/12/2026). Tabelas e tipos do financeiro com prefixo `money_` para não colidir
-- com as de tarefas, notas e e-mail. Dono de cada linha = `loginhub_id` (id do usuário no LoginHUB app 4, o mesmo de
-- `user_settings.loginhub_id` do TodoAPP). Sem chave estrangeira para `user_settings` de propósito: o vínculo do
-- Telegram (`/bot/consume-link-token`) apaga linhas de `user_settings`, e isso não pode levar dados financeiros junto.
-- Idempotente (IF NOT EXISTS / duplicate_object), como as demais. Dados do MoneyAPP antigo: docs/money-migracao-dados.sh.

DO $$ BEGIN
  CREATE TYPE money_account_type AS ENUM ('checking', 'savings', 'credit_card', 'wallet', 'investment', 'other', 'cash');
EXCEPTION WHEN duplicate_object THEN NULL; END $$;
DO $$ BEGIN
  CREATE TYPE money_category_type AS ENUM ('expense', 'income');
EXCEPTION WHEN duplicate_object THEN NULL; END $$;
DO $$ BEGIN
  CREATE TYPE money_investment_type AS ENUM ('stock', 'crypto', 'fixed_income', 'fund', 'other');
EXCEPTION WHEN duplicate_object THEN NULL; END $$;
DO $$ BEGIN
  CREATE TYPE money_loan_status AS ENUM ('active', 'paid');
EXCEPTION WHEN duplicate_object THEN NULL; END $$;
DO $$ BEGIN
  CREATE TYPE money_loan_type AS ENUM ('given', 'received', 'fgts');
EXCEPTION WHEN duplicate_object THEN NULL; END $$;
DO $$ BEGIN
  CREATE TYPE money_subscription_status AS ENUM ('active', 'inactive');
EXCEPTION WHEN duplicate_object THEN NULL; END $$;
DO $$ BEGIN
  CREATE TYPE money_transaction_status AS ENUM ('paid', 'pending');
EXCEPTION WHEN duplicate_object THEN NULL; END $$;
DO $$ BEGIN
  CREATE TYPE money_transaction_type AS ENUM ('expense', 'income');
EXCEPTION WHEN duplicate_object THEN NULL; END $$;

-- Preferências do financeiro (comprovante obrigatório, nome de exibição, foto, leitores externos).
-- O telegram_id continua em user_settings, compartilhado com o resto do TodoAPP.
CREATE TABLE IF NOT EXISTS money_user_settings (
    loginhub_id integer PRIMARY KEY,
    settings jsonb NOT NULL DEFAULT '{"requireReceipts": true}'::jsonb
);

CREATE TABLE IF NOT EXISTS money_empresas (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    loginhub_id integer NOT NULL,
    nome varchar(120) NOT NULL,
    cnpj varchar(18),
    cor varchar(9),
    logo text,
    parent_id uuid REFERENCES money_empresas(id) ON DELETE SET NULL,
    created_at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX IF NOT EXISTS money_empresas_loginhub_idx ON money_empresas (loginhub_id);
CREATE UNIQUE INDEX IF NOT EXISTS money_empresas_loginhub_nome_uq ON money_empresas (loginhub_id, nome);

CREATE TABLE IF NOT EXISTS money_accounts (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    loginhub_id integer NOT NULL,
    name varchar(120) NOT NULL,
    type money_account_type NOT NULL,
    bank_code varchar(32),
    custom_icon_url text,
    current_balance numeric(14, 2) NOT NULL DEFAULT 0,
    freeze_balance boolean NOT NULL DEFAULT false,
    credit_limit numeric(14, 2),
    closing_day numeric,
    due_day numeric,
    empresa_id uuid REFERENCES money_empresas(id) ON DELETE SET NULL,
    created_at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX IF NOT EXISTS money_accounts_loginhub_idx ON money_accounts (loginhub_id);
CREATE INDEX IF NOT EXISTS money_accounts_empresa_idx ON money_accounts (empresa_id);

CREATE TABLE IF NOT EXISTS money_categories (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    loginhub_id integer NOT NULL,
    name varchar(120) NOT NULL,
    type money_category_type NOT NULL,
    color varchar(9),
    created_at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX IF NOT EXISTS money_categories_loginhub_idx ON money_categories (loginhub_id);
CREATE UNIQUE INDEX IF NOT EXISTS money_categories_loginhub_name_type_uq ON money_categories (loginhub_id, name, type);

CREATE TABLE IF NOT EXISTS money_investments (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    loginhub_id integer NOT NULL,
    account_id uuid REFERENCES money_accounts(id) ON DELETE SET NULL,
    name varchar(120) NOT NULL,
    type money_investment_type NOT NULL,
    quantity numeric(14, 6) NOT NULL,
    buy_price numeric(14, 2) NOT NULL,
    current_price numeric(14, 2) NOT NULL DEFAULT 0,
    buy_date timestamptz NOT NULL,
    goal_amount numeric(14, 2),
    yield_rate numeric(14, 2),
    yield_index varchar(32),
    notes text,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX IF NOT EXISTS money_investments_loginhub_idx ON money_investments (loginhub_id);
CREATE INDEX IF NOT EXISTS money_investments_account_idx ON money_investments (account_id);

CREATE TABLE IF NOT EXISTS money_loans (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    loginhub_id integer NOT NULL,
    account_id uuid REFERENCES money_accounts(id) ON DELETE SET NULL,
    category_id uuid REFERENCES money_categories(id) ON DELETE SET NULL,
    description varchar(255) NOT NULL,
    amount numeric(14, 2) NOT NULL,
    expected_amount numeric(14, 2),
    date timestamptz NOT NULL,
    type money_loan_type NOT NULL,
    status money_loan_status NOT NULL DEFAULT 'active',
    receipt_base64 text,
    receipt_mime_type varchar(255),
    payment_receipt_base64 text,
    payment_receipt_mime_type varchar(255),
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX IF NOT EXISTS money_loans_loginhub_idx ON money_loans (loginhub_id);

CREATE TABLE IF NOT EXISTS money_subscriptions (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    loginhub_id integer NOT NULL,
    description varchar(255) NOT NULL,
    amount numeric(14, 2) NOT NULL,
    type money_transaction_type NOT NULL,
    category_id uuid NOT NULL REFERENCES money_categories(id) ON DELETE RESTRICT,
    account_id uuid REFERENCES money_accounts(id) ON DELETE SET NULL,
    status money_subscription_status NOT NULL DEFAULT 'active',
    billing_day numeric,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX IF NOT EXISTS money_subscriptions_loginhub_idx ON money_subscriptions (loginhub_id);

CREATE TABLE IF NOT EXISTS money_transactions (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    loginhub_id integer NOT NULL,
    description varchar(255) NOT NULL,
    amount numeric(14, 2) NOT NULL,
    type money_transaction_type NOT NULL,
    status money_transaction_status NOT NULL DEFAULT 'paid',
    occurred_at timestamptz NOT NULL,
    category_id uuid NOT NULL REFERENCES money_categories(id) ON DELETE RESTRICT,
    account_id uuid REFERENCES money_accounts(id) ON DELETE SET NULL,
    subscription_id uuid REFERENCES money_subscriptions(id) ON DELETE SET NULL,
    investment_id uuid REFERENCES money_investments(id) ON DELETE SET NULL,
    loan_id uuid REFERENCES money_loans(id) ON DELETE SET NULL,
    invoice_card_id uuid REFERENCES money_accounts(id) ON DELETE SET NULL,
    empresa_id uuid REFERENCES money_empresas(id) ON DELETE SET NULL,
    receipt_base64 text,
    receipt_mime_type varchar(80),
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX IF NOT EXISTS money_transactions_loginhub_occurred_idx ON money_transactions (loginhub_id, occurred_at);
CREATE INDEX IF NOT EXISTS money_transactions_user_type_occurred_idx ON money_transactions (loginhub_id, type, occurred_at);
CREATE INDEX IF NOT EXISTS money_transactions_category_idx ON money_transactions (category_id);
CREATE INDEX IF NOT EXISTS money_transactions_account_idx ON money_transactions (account_id);
CREATE INDEX IF NOT EXISTS money_transactions_subscription_idx ON money_transactions (subscription_id);
CREATE INDEX IF NOT EXISTS money_transactions_empresa_idx ON money_transactions (empresa_id);

-- Links de compartilhamento de extrato (token + senha argon2, validade de 24 h).
CREATE TABLE IF NOT EXISTS money_shared_links (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    loginhub_id integer NOT NULL,
    category_id uuid REFERENCES money_categories(id) ON DELETE SET NULL,
    token varchar(128) NOT NULL UNIQUE,
    password_hash text NOT NULL,
    expires_at timestamptz NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX IF NOT EXISTS money_shared_links_loginhub_idx ON money_shared_links (loginhub_id);

-- Registro por voz: contas ditas ao bot do Telegram esperam confirmação no app antes de virar lançamento.
CREATE TABLE IF NOT EXISTS money_voice_entries (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    loginhub_id integer NOT NULL,
    transcription text NOT NULL,
    description varchar(255) NOT NULL,
    amount numeric(14, 2) NOT NULL,
    type money_transaction_type NOT NULL,
    occurred_at timestamptz NOT NULL,
    suggested_category_id uuid REFERENCES money_categories(id) ON DELETE SET NULL,
    suggested_account_id uuid REFERENCES money_accounts(id) ON DELETE SET NULL,
    category_id uuid REFERENCES money_categories(id) ON DELETE SET NULL,
    account_id uuid REFERENCES money_accounts(id) ON DELETE SET NULL,
    empresa_id uuid REFERENCES money_empresas(id) ON DELETE SET NULL,
    status varchar(12) NOT NULL DEFAULT 'pending',
    transaction_id uuid REFERENCES money_transactions(id) ON DELETE SET NULL,
    source varchar(20) NOT NULL DEFAULT 'telegram',
    external_key varchar(80),
    created_at timestamptz NOT NULL DEFAULT now(),
    confirmed_at timestamptz
);
CREATE UNIQUE INDEX IF NOT EXISTS money_voice_entries_external_uq ON money_voice_entries (loginhub_id, external_key);
CREATE INDEX IF NOT EXISTS money_voice_entries_user_status_idx ON money_voice_entries (loginhub_id, status, occurred_at);

-- Cadastro de quem preencheu o formulário de assinatura do MoneyAPP (/assine). Sem dono: é cadastro de cliente.
CREATE TABLE IF NOT EXISTS money_clientes (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    nome varchar(255) NOT NULL,
    email varchar(255) NOT NULL,
    telefone varchar(20),
    documento varchar(14) NOT NULL,
    tipo_documento varchar(4) NOT NULL,
    afiliado varchar(40),
    pedido varchar(64),
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now()
);
CREATE UNIQUE INDEX IF NOT EXISTS money_clientes_email_uq ON money_clientes (email);
CREATE INDEX IF NOT EXISTS money_clientes_documento_idx ON money_clientes (documento);
