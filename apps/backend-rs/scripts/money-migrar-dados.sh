#!/usr/bin/env bash
# Copia os dados do MoneyAPP (banco `moneyapp`) para as tabelas money_* do TodoAPP (banco `todoapp`).
#
#   money-migrar-dados.sh              ensaio: faz tudo numa transação e DESFAZ (mostra o que aconteceria)
#   money-migrar-dados.sh --aplicar    grava de verdade
#
# Só LÊ o banco do MoneyAPP e o login_hub. Escreve apenas no banco de destino (DST_DB), e só com --aplicar.
# Pré-requisito: o backend novo já subiu uma vez no banco de destino (migração 0010 aplicada).
# O usuário é mapeado por e-mail no LoginHUB: usuarios(app_id=3).email = usuarios(app_id=4).email. Mapeamento à mão
# para quem não casa: USER_MAP_EXTRA="12:95,32:95" (id do MoneyAPP:id do TodoAPP).
#
# Variáveis (padrões entre parênteses): PG_CONTAINER (server_db_postgres), PG_USER (admin_root), SRC_DB (moneyapp),
# DST_DB (todoapp), LOGIN_DB (login_hub). Para ensaiar num banco descartável: DST_DB=todoapp_teste.
set -euo pipefail

PG_CONTAINER="${PG_CONTAINER:-server_db_postgres}"
PG_USER="${PG_USER:-admin_root}"
SRC_DB="${SRC_DB:-moneyapp}"
DST_DB="${DST_DB:-todoapp}"
LOGIN_DB="${LOGIN_DB:-login_hub}"
USER_MAP_EXTRA="${USER_MAP_EXTRA:-}"
MODO="ensaio"
[ "${1:-}" = "--aplicar" ] && MODO="aplicar"

AQUI="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
psqlc() { docker exec -i "$PG_CONTAINER" psql -U "$PG_USER" -v ON_ERROR_STOP=1 -q "$@"; }

[ "$SRC_DB" != "$DST_DB" ] || { echo "SRC_DB e DST_DB iguais: recusado." >&2; exit 1; }
psqlc -d "$DST_DB" -At -c "select to_regclass('public.money_transactions')" | grep -q money_transactions \
  || { echo "O banco $DST_DB ainda não tem as tabelas money_* (suba o backend novo antes)." >&2; exit 1; }

# Tabelas e colunas copiadas (as mesmas nos dois lados; a tabela de destino é money_<nome>).
declare -A COLS=(
  [empresas]="id, loginhub_id, nome, cnpj, cor, logo, parent_id, created_at"
  [categories]="id, loginhub_id, name, type, color, created_at"
  [accounts]="id, loginhub_id, name, type, bank_code, custom_icon_url, current_balance, freeze_balance, credit_limit, closing_day, due_day, empresa_id, created_at"
  [subscriptions]="id, loginhub_id, description, amount, type, category_id, account_id, status, billing_day, created_at, updated_at"
  [investments]="id, loginhub_id, account_id, name, type, quantity, buy_price, current_price, buy_date, goal_amount, yield_rate, yield_index, notes, created_at, updated_at"
  [loans]="id, loginhub_id, account_id, category_id, description, amount, expected_amount, date, type, status, receipt_base64, receipt_mime_type, payment_receipt_base64, payment_receipt_mime_type, created_at, updated_at"
  [transactions]="id, loginhub_id, description, amount, type, status, occurred_at, category_id, account_id, subscription_id, investment_id, loan_id, invoice_card_id, empresa_id, receipt_base64, receipt_mime_type, created_at, updated_at"
  [shared_links]="id, loginhub_id, category_id, token, password_hash, expires_at, created_at"
  [voice_entries]="id, loginhub_id, transcription, description, amount, type, occurred_at, suggested_category_id, suggested_account_id, category_id, account_id, empresa_id, status, transaction_id, source, external_key, created_at, confirmed_at"
  [clientes]="id, nome, email, telefone, documento, tipo_documento, afiliado, pedido, created_at, updated_at"
)
ORDEM=(empresas categories accounts subscriptions investments loans transactions shared_links voice_entries clientes)

TMP="$(mktemp -d)"
cleanup() { rm -rf "$TMP"; psqlc -d "$DST_DB" -c "drop schema if exists moneyapp_stage cascade" >/dev/null 2>&1 || true; }
trap cleanup EXIT

echo "== 1/4 mapa de usuários (e-mail no LoginHUB: app 3 -> app 4)"
psqlc -d "$LOGIN_DB" -At -F ',' -c "
  select m.id, t.id from usuarios m join usuarios t on lower(t.email) = lower(m.email) and t.app_id = 4
  where m.app_id = 3 order by m.id" > "$TMP/user_map.csv"
if [ -n "$USER_MAP_EXTRA" ]; then
  for par in ${USER_MAP_EXTRA//,/ }; do echo "${par%%:*},${par##*:}" >> "$TMP/user_map.csv"; done
fi
sed -i '/^$/d' "$TMP/user_map.csv"
echo "   $(wc -l < "$TMP/user_map.csv") usuário(s) com correspondente"

echo "== 2/4 carga do esquema temporário moneyapp_stage em $DST_DB (cópia crua do $SRC_DB)"
psqlc -d "$DST_DB" -c "drop schema if exists moneyapp_stage cascade; create schema moneyapp_stage;
  create table moneyapp_stage.user_map (old_id integer primary key, new_id integer not null);
  create table moneyapp_stage.user_settings (loginhub_id integer, telegram_id varchar(50), settings jsonb);"
docker exec -i "$PG_CONTAINER" psql -U "$PG_USER" -d "$DST_DB" -v ON_ERROR_STOP=1 -q \
  -c "copy moneyapp_stage.user_map (old_id, new_id) from stdin with (format csv)" < "$TMP/user_map.csv"
for t in "${ORDEM[@]}"; do
  psqlc -d "$DST_DB" -c "create table moneyapp_stage.$t (like public.money_$t including defaults)"
  psqlc -d "$SRC_DB" -c "copy (select ${COLS[$t]} from $t) to stdout" \
    | docker exec -i "$PG_CONTAINER" psql -U "$PG_USER" -d "$DST_DB" -v ON_ERROR_STOP=1 -q -c "copy moneyapp_stage.$t (${COLS[$t]}) from stdin"
done
psqlc -d "$SRC_DB" -c "copy (select loginhub_id, telegram_id, settings from user_settings) to stdout" \
  | docker exec -i "$PG_CONTAINER" psql -U "$PG_USER" -d "$DST_DB" -v ON_ERROR_STOP=1 -q -c "copy moneyapp_stage.user_settings (loginhub_id, telegram_id, settings) from stdin"

echo "== 3/4 migração ($MODO)"
{
  echo "begin;"
  cat "$AQUI/money-migrar-dados.sql"
  if [ "$MODO" = "aplicar" ]; then echo "commit;"; else echo "rollback;"; fi
} | docker exec -i "$PG_CONTAINER" psql -U "$PG_USER" -d "$DST_DB" -v ON_ERROR_STOP=1 -P pager=off

echo "== 4/4 fim ($MODO)"
[ "$MODO" = "aplicar" ] && echo "Dados gravados em $DST_DB." || echo "Ensaio: nada foi gravado. Rode com --aplicar para valer."
