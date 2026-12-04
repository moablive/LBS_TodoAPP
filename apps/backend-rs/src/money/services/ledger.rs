//! Helpers de saldo compartilhados entre transações, empréstimos, voz e contas
//! (porta de `applyBalanceDelta` e `isFaturaPaymentTx` de routes/transactions.ts).
use sqlx::PgExecutor;
use uuid::Uuid;

use crate::money::error::AppResult;

/// Soma `delta` (texto numérico, ex.: "-50.00") ao saldo da conta. Conta congelada (`freeze_balance`) não muda.
pub async fn apply_balance_delta<'e, E: PgExecutor<'e>>(
    ex: E,
    loginhub_id: i32,
    account_id: Uuid,
    delta: &str,
) -> AppResult<()> {
    sqlx::query(
        "update money_accounts set current_balance = current_balance + $3::numeric
         where id = $1 and loginhub_id = $2 and freeze_balance = false",
    )
    .bind(account_id)
    .bind(loginhub_id)
    .bind(delta)
    .execute(ex)
    .await?;
    Ok(())
}

/// Inverte o sinal de um valor numérico em texto, sem passar por float ("123.45" <-> "-123.45").
pub fn negate(value: &str) -> String {
    match value.strip_prefix('-') {
        Some(r) => r.to_string(),
        None => format!("-{value}"),
    }
}

/// O lançamento é pagamento de fatura (conta de cartão de crédito + categoria com "FATURA" no nome)?
pub async fn is_fatura_payment_tx<'e, E: PgExecutor<'e> + Copy>(
    ex: E,
    account_id: Option<Uuid>,
    category_id: Option<Uuid>,
) -> AppResult<bool> {
    let (Some(a), Some(c)) = (account_id, category_id) else {
        return Ok(false);
    };
    let r: Option<(bool,)> = sqlx::query_as(
        "select (a.type = 'credit_card' and upper(c.name) like '%FATURA%')
         from money_accounts a, money_categories c where a.id = $1 and c.id = $2",
    )
    .bind(a)
    .bind(c)
    .fetch_optional(ex)
    .await?;
    Ok(r.map(|(b,)| b).unwrap_or(false))
}
