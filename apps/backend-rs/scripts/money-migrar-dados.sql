-- Migração de dados MoneyAPP -> TodoAPP (financeiro fundido). NÃO roda sozinho: o `money-migrar-dados.sh` carrega o
-- esquema `moneyapp_stage` (cópia crua do banco do MoneyAPP + `user_map`) e executa este arquivo numa transação.
--
-- O que faz: copia, para as tabelas `money_*` do banco do TodoAPP, os dados dos usuários que têm correspondente
-- (mesmo e-mail no LoginHUB: app 3 -> app 4), trocando o dono (`loginhub_id`) do id do app 3 para o id do app 4.
-- Os ids (uuid) das linhas são preservados, então rodar de novo não duplica nada (ON CONFLICT DO NOTHING).
-- Categoria e empresa que o usuário já tenha no TodoAPP com o mesmo nome (ex.: as categorias padrão criadas no
-- primeiro acesso) são reaproveitadas: as linhas do MoneyAPP passam a apontar para elas (tabelas cat_map / emp_map).
-- Fora da migração (de propósito): push_subscriptions (assinatura do navegador é da origem antiga) e
-- telegram_link_tokens (passes de uso único). Usuário sem correspondente é listado e NÃO migrado.
\set ON_ERROR_STOP on

CREATE TABLE moneyapp_stage.emp_map (old_id uuid PRIMARY KEY, new_id uuid NOT NULL);
CREATE TABLE moneyapp_stage.cat_map (old_id uuid PRIMARY KEY, new_id uuid NOT NULL);

-- 0. Quem entra e quem fica de fora.
SELECT 'usuário MIGRADO' AS situacao, old_id AS id_moneyapp, new_id AS id_todoapp FROM moneyapp_stage.user_map ORDER BY old_id;
SELECT 'usuário SEM correspondente (não migrado)' AS situacao, x.loginhub_id AS id_moneyapp, x.linhas
FROM (
  SELECT loginhub_id, count(*) AS linhas FROM (
    SELECT loginhub_id FROM moneyapp_stage.accounts UNION ALL SELECT loginhub_id FROM moneyapp_stage.transactions
    UNION ALL SELECT loginhub_id FROM moneyapp_stage.categories UNION ALL SELECT loginhub_id FROM moneyapp_stage.loans
    UNION ALL SELECT loginhub_id FROM moneyapp_stage.investments UNION ALL SELECT loginhub_id FROM moneyapp_stage.subscriptions
  ) t GROUP BY loginhub_id
) x WHERE x.loginhub_id NOT IN (SELECT old_id FROM moneyapp_stage.user_map) ORDER BY x.loginhub_id;

-- 1. Usuário do TodoAPP (user_settings é criada pela guarda de sessão, mas a migração pode vir antes do primeiro acesso).
INSERT INTO user_settings (loginhub_id)
SELECT u.new_id FROM moneyapp_stage.user_map u ON CONFLICT (loginhub_id) DO NOTHING;

-- Telegram: só preenche quando o usuário do TodoAPP ainda não tem e o id não está em uso por outra conta.
UPDATE user_settings d SET telegram_id = s.telegram_id
FROM (SELECT DISTINCT ON (u.new_id) u.new_id, s.telegram_id FROM moneyapp_stage.user_settings s
      JOIN moneyapp_stage.user_map u ON u.old_id = s.loginhub_id WHERE s.telegram_id IS NOT NULL ORDER BY u.new_id, u.old_id) s
WHERE d.loginhub_id = s.new_id AND d.telegram_id IS NULL
  AND NOT EXISTS (SELECT 1 FROM user_settings o WHERE o.telegram_id = s.telegram_id);

-- Preferências do financeiro: as do MoneyAPP valem enquanto a linha do TodoAPP ainda é a padrão.
INSERT INTO money_user_settings (loginhub_id, settings)
SELECT DISTINCT ON (u.new_id) u.new_id, s.settings FROM moneyapp_stage.user_settings s
JOIN moneyapp_stage.user_map u ON u.old_id = s.loginhub_id ORDER BY u.new_id, u.old_id
ON CONFLICT (loginhub_id) DO UPDATE SET settings = EXCLUDED.settings
  WHERE money_user_settings.settings = '{"requireReceipts": true}'::jsonb;

-- 2. Empresas (pai em segundo passo por causa da auto-referência).
INSERT INTO moneyapp_stage.emp_map (old_id, new_id)
SELECT e.id, COALESCE(d.id, e.id) FROM moneyapp_stage.empresas e
JOIN moneyapp_stage.user_map u ON u.old_id = e.loginhub_id
LEFT JOIN money_empresas d ON d.loginhub_id = u.new_id AND d.nome = e.nome;

INSERT INTO money_empresas (id, loginhub_id, nome, cnpj, cor, logo, parent_id, created_at)
SELECT e.id, u.new_id, e.nome, e.cnpj, e.cor, e.logo, NULL, e.created_at
FROM moneyapp_stage.empresas e JOIN moneyapp_stage.user_map u ON u.old_id = e.loginhub_id
JOIN moneyapp_stage.emp_map m ON m.old_id = e.id AND m.new_id = e.id
ON CONFLICT (id) DO NOTHING;

UPDATE money_empresas d SET parent_id = pm.new_id
FROM moneyapp_stage.empresas e
JOIN moneyapp_stage.emp_map em ON em.old_id = e.id AND em.new_id = e.id
JOIN moneyapp_stage.emp_map pm ON pm.old_id = e.parent_id
WHERE d.id = e.id AND d.parent_id IS NULL;

-- 3. Categorias.
INSERT INTO moneyapp_stage.cat_map (old_id, new_id)
SELECT c.id, COALESCE(d.id, c.id) FROM moneyapp_stage.categories c
JOIN moneyapp_stage.user_map u ON u.old_id = c.loginhub_id
LEFT JOIN money_categories d ON d.loginhub_id = u.new_id AND d.name = c.name AND d.type = c.type;

INSERT INTO money_categories (id, loginhub_id, name, type, color, created_at)
SELECT c.id, u.new_id, c.name, c.type, c.color, c.created_at
FROM moneyapp_stage.categories c JOIN moneyapp_stage.user_map u ON u.old_id = c.loginhub_id
JOIN moneyapp_stage.cat_map m ON m.old_id = c.id AND m.new_id = c.id
ON CONFLICT (id) DO NOTHING;

-- 4. Contas.
INSERT INTO money_accounts (id, loginhub_id, name, type, bank_code, custom_icon_url, current_balance, freeze_balance,
                            credit_limit, closing_day, due_day, empresa_id, created_at)
SELECT a.id, u.new_id, a.name, a.type, a.bank_code, a.custom_icon_url, a.current_balance, a.freeze_balance,
       a.credit_limit, a.closing_day, a.due_day, em.new_id, a.created_at
FROM moneyapp_stage.accounts a JOIN moneyapp_stage.user_map u ON u.old_id = a.loginhub_id
LEFT JOIN moneyapp_stage.emp_map em ON em.old_id = a.empresa_id
ON CONFLICT (id) DO NOTHING;

-- 5. Assinaturas, investimentos, empréstimos.
INSERT INTO money_subscriptions (id, loginhub_id, description, amount, type, category_id, account_id, status, billing_day,
                                 created_at, updated_at)
SELECT s.id, u.new_id, s.description, s.amount, s.type, cm.new_id, s.account_id, s.status, s.billing_day, s.created_at, s.updated_at
FROM moneyapp_stage.subscriptions s JOIN moneyapp_stage.user_map u ON u.old_id = s.loginhub_id
JOIN moneyapp_stage.cat_map cm ON cm.old_id = s.category_id
ON CONFLICT (id) DO NOTHING;

INSERT INTO money_investments (id, loginhub_id, account_id, name, type, quantity, buy_price, current_price, buy_date,
                               goal_amount, yield_rate, yield_index, notes, created_at, updated_at)
SELECT i.id, u.new_id, i.account_id, i.name, i.type, i.quantity, i.buy_price, i.current_price, i.buy_date,
       i.goal_amount, i.yield_rate, i.yield_index, i.notes, i.created_at, i.updated_at
FROM moneyapp_stage.investments i JOIN moneyapp_stage.user_map u ON u.old_id = i.loginhub_id
ON CONFLICT (id) DO NOTHING;

INSERT INTO money_loans (id, loginhub_id, account_id, category_id, description, amount, expected_amount, date, type, status,
                         receipt_base64, receipt_mime_type, payment_receipt_base64, payment_receipt_mime_type,
                         created_at, updated_at)
SELECT l.id, u.new_id, l.account_id, cm.new_id, l.description, l.amount, l.expected_amount, l.date, l.type, l.status,
       l.receipt_base64, l.receipt_mime_type, l.payment_receipt_base64, l.payment_receipt_mime_type, l.created_at, l.updated_at
FROM moneyapp_stage.loans l JOIN moneyapp_stage.user_map u ON u.old_id = l.loginhub_id
LEFT JOIN moneyapp_stage.cat_map cm ON cm.old_id = l.category_id
ON CONFLICT (id) DO NOTHING;

-- 6. Lançamentos.
INSERT INTO money_transactions (id, loginhub_id, description, amount, type, status, occurred_at, category_id, account_id,
                                subscription_id, investment_id, loan_id, invoice_card_id, empresa_id,
                                receipt_base64, receipt_mime_type, created_at, updated_at)
SELECT t.id, u.new_id, t.description, t.amount, t.type, t.status, t.occurred_at, cm.new_id, t.account_id,
       t.subscription_id, t.investment_id, t.loan_id, t.invoice_card_id, em.new_id,
       t.receipt_base64, t.receipt_mime_type, t.created_at, t.updated_at
FROM moneyapp_stage.transactions t JOIN moneyapp_stage.user_map u ON u.old_id = t.loginhub_id
JOIN moneyapp_stage.cat_map cm ON cm.old_id = t.category_id
LEFT JOIN moneyapp_stage.emp_map em ON em.old_id = t.empresa_id
ON CONFLICT (id) DO NOTHING;

-- 7. Links compartilhados, registros por voz e clientes.
INSERT INTO money_shared_links (id, loginhub_id, category_id, token, password_hash, expires_at, created_at)
SELECT s.id, u.new_id, cm.new_id, s.token, s.password_hash, s.expires_at, s.created_at
FROM moneyapp_stage.shared_links s JOIN moneyapp_stage.user_map u ON u.old_id = s.loginhub_id
LEFT JOIN moneyapp_stage.cat_map cm ON cm.old_id = s.category_id
ON CONFLICT DO NOTHING;

INSERT INTO money_voice_entries (id, loginhub_id, transcription, description, amount, type, occurred_at,
                                 suggested_category_id, suggested_account_id, category_id, account_id, empresa_id,
                                 status, transaction_id, source, external_key, created_at, confirmed_at)
SELECT v.id, u.new_id, v.transcription, v.description, v.amount, v.type, v.occurred_at,
       sc.new_id, v.suggested_account_id, cm.new_id, v.account_id, em.new_id,
       v.status, v.transaction_id, v.source, v.external_key, v.created_at, v.confirmed_at
FROM moneyapp_stage.voice_entries v JOIN moneyapp_stage.user_map u ON u.old_id = v.loginhub_id
LEFT JOIN moneyapp_stage.cat_map sc ON sc.old_id = v.suggested_category_id
LEFT JOIN moneyapp_stage.cat_map cm ON cm.old_id = v.category_id
LEFT JOIN moneyapp_stage.emp_map em ON em.old_id = v.empresa_id
ON CONFLICT DO NOTHING;

INSERT INTO money_clientes (id, nome, email, telefone, documento, tipo_documento, afiliado, pedido, created_at, updated_at)
SELECT id, nome, email, telefone, documento, tipo_documento, afiliado, pedido, created_at, updated_at
FROM moneyapp_stage.clientes ON CONFLICT DO NOTHING;

-- 8. Conferência: origem (só dos usuários migrados) x destino (as linhas desses usuários).
SELECT t.tabela, t.origem, t.destino, CASE WHEN t.origem = t.destino THEN 'ok' ELSE 'DIFERENTE' END AS conferencia FROM (
  SELECT 'accounts' AS tabela,
    (SELECT count(*) FROM moneyapp_stage.accounts a JOIN moneyapp_stage.user_map u ON u.old_id = a.loginhub_id) AS origem,
    (SELECT count(*) FROM money_accounts WHERE loginhub_id IN (SELECT new_id FROM moneyapp_stage.user_map)) AS destino
  UNION ALL SELECT 'categories',
    (SELECT count(*) FROM moneyapp_stage.cat_map),
    (SELECT count(DISTINCT m.new_id) FROM moneyapp_stage.cat_map m)
  UNION ALL SELECT 'empresas',
    (SELECT count(*) FROM moneyapp_stage.emp_map),
    (SELECT count(DISTINCT m.new_id) FROM moneyapp_stage.emp_map m)
  UNION ALL SELECT 'transactions',
    (SELECT count(*) FROM moneyapp_stage.transactions a JOIN moneyapp_stage.user_map u ON u.old_id = a.loginhub_id),
    (SELECT count(*) FROM money_transactions WHERE loginhub_id IN (SELECT new_id FROM moneyapp_stage.user_map))
  UNION ALL SELECT 'subscriptions',
    (SELECT count(*) FROM moneyapp_stage.subscriptions a JOIN moneyapp_stage.user_map u ON u.old_id = a.loginhub_id),
    (SELECT count(*) FROM money_subscriptions WHERE loginhub_id IN (SELECT new_id FROM moneyapp_stage.user_map))
  UNION ALL SELECT 'investments',
    (SELECT count(*) FROM moneyapp_stage.investments a JOIN moneyapp_stage.user_map u ON u.old_id = a.loginhub_id),
    (SELECT count(*) FROM money_investments WHERE loginhub_id IN (SELECT new_id FROM moneyapp_stage.user_map))
  UNION ALL SELECT 'loans',
    (SELECT count(*) FROM moneyapp_stage.loans a JOIN moneyapp_stage.user_map u ON u.old_id = a.loginhub_id),
    (SELECT count(*) FROM money_loans WHERE loginhub_id IN (SELECT new_id FROM moneyapp_stage.user_map))
) t ORDER BY t.tabela;
-- Saldos conferem? (soma dos saldos das contas, origem x destino)
SELECT 'soma dos saldos' AS conferencia,
  (SELECT COALESCE(sum(a.current_balance), 0) FROM moneyapp_stage.accounts a JOIN moneyapp_stage.user_map u ON u.old_id = a.loginhub_id) AS origem,
  (SELECT COALESCE(sum(current_balance), 0) FROM money_accounts WHERE loginhub_id IN (SELECT new_id FROM moneyapp_stage.user_map)) AS destino;
