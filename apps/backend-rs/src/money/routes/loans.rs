//! Porta de `routes/loans.ts`: empréstimos (dados/recebidos/FGTS) e as transações que eles geram.
use axum::{
    extract::{FromRequestParts, Path, State},
    http::{header, request::Parts, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, put},
    Json, Router,
};
use base64::Engine;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Deserializer};
use serde_json::{json, Map, Value};
use sqlx::{FromRow, PgConnection};
use uuid::Uuid;

use crate::{
    money::auth::{auth_or_consumer, AuthUser},
    money::error::{AppError, AppResult},
    money::services::{
        datas::{js_num_str, parse_js_date, somar_meses_js},
        ledger::{apply_balance_delta, negate},
    },
    money::validate::ValidJson,
    state::AppState,
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/summary", get(resumo))
        .route("/", axum::routing::post(criar))
        .route("/{id}", put(atualizar).delete(remover))
        .route("/{id}/receipt", get(recibo))
        .route("/{id}/payment-receipt", get(recibo_pagamento))
}

// ---------------------------------------------------------------- tipos

const COLS: &str = "id, loginhub_id, account_id, category_id, description, amount::text as amount, \
    expected_amount::text as expected_amount, date, type::text as type, status::text as status, \
    receipt_base64, receipt_mime_type, payment_receipt_base64, payment_receipt_mime_type, created_at, updated_at";

#[derive(FromRow, Clone)]
struct Loan {
    id: Uuid,
    loginhub_id: i32,
    account_id: Option<Uuid>,
    category_id: Option<Uuid>,
    description: String,
    amount: String,
    expected_amount: Option<String>,
    date: DateTime<Utc>,
    #[sqlx(rename = "type")]
    tipo: String,
    status: String,
    receipt_base64: Option<String>,
    receipt_mime_type: Option<String>,
    payment_receipt_base64: Option<String>,
    payment_receipt_mime_type: Option<String>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

/// `Number(texto)` do JS como número JSON (inteiro quando não há fração).
fn numero(s: &str) -> Value {
    let n = s.parse::<f64>().unwrap_or(f64::NAN);
    if n.fract() == 0.0 && n.abs() < 1e15 {
        json!(n as i64)
    } else {
        serde_json::Number::from_f64(n)
            .map(Value::Number)
            .unwrap_or(Value::Null)
    }
}

fn data_iso(d: &DateTime<Utc>) -> String {
    d.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()
}

/// Corpo devolvido por POST (parcela única) e PUT: a linha inteira com números e datas convertidos.
fn loan_json(l: &Loan) -> Value {
    let mut m = Map::new();
    m.insert("id".into(), json!(l.id));
    m.insert("loginhubId".into(), json!(l.loginhub_id));
    m.insert("accountId".into(), json!(l.account_id));
    m.insert("categoryId".into(), json!(l.category_id));
    m.insert("description".into(), json!(l.description));
    m.insert("amount".into(), numero(&l.amount));
    if let Some(e) = &l.expected_amount {
        m.insert("expectedAmount".into(), numero(e));
    }
    m.insert("date".into(), json!(data_iso(&l.date)));
    m.insert("type".into(), json!(l.tipo));
    m.insert("status".into(), json!(l.status));
    m.insert("receiptBase64".into(), json!(l.receipt_base64));
    m.insert("receiptMimeType".into(), json!(l.receipt_mime_type));
    m.insert(
        "paymentReceiptBase64".into(),
        json!(l.payment_receipt_base64),
    );
    m.insert(
        "paymentReceiptMimeType".into(),
        json!(l.payment_receipt_mime_type),
    );
    m.insert("createdAt".into(), json!(data_iso(&l.created_at)));
    m.insert("updatedAt".into(), json!(data_iso(&l.updated_at)));
    Value::Object(m)
}

fn nao_encontrado() -> AppError {
    AppError::Json(
        StatusCode::NOT_FOUND,
        json!({ "message": "Loan not found" }),
    )
}

/// Id de rota que o Postgres recusaria (uuid inválido) vira 500, como no Express.
fn id_da_rota(s: &str) -> AppResult<Uuid> {
    Uuid::parse_str(s).map_err(|e| AppError::Internal(e.into()))
}

// ---------------------------------------------------------------- corpo (zod createLoanSchema)

/// zod `.optional()` sem `.nullable()`: ausente pode, `null` não.
fn nao_nulo<'de, D, T>(d: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(d).map(Some)
}

/// zod `.nullable().optional()` com `.partial()`: distingue ausente × null.
fn dupla<'de, D, T>(d: D) -> Result<Option<Option<T>>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(d).map(Some)
}

#[derive(Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
struct Anexo {
    mime_type: String,
    base64: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CriarBody {
    #[serde(default)]
    account_id: Option<Uuid>,
    #[serde(default)]
    category_id: Option<Uuid>,
    description: String,
    amount: f64,
    #[serde(default, deserialize_with = "nao_nulo")]
    expected_amount: Option<f64>,
    date: String,
    #[serde(rename = "type")]
    tipo: String,
    #[serde(default, deserialize_with = "nao_nulo")]
    status: Option<String>,
    #[serde(default, deserialize_with = "nao_nulo")]
    installments: Option<f64>,
    #[serde(default, deserialize_with = "nao_nulo")]
    receipt: Option<Anexo>,
    #[serde(default, deserialize_with = "nao_nulo")]
    payment_receipt: Option<Anexo>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AtualizarBody {
    #[serde(default, deserialize_with = "dupla")]
    account_id: Option<Option<Uuid>>,
    #[serde(default, deserialize_with = "dupla")]
    category_id: Option<Option<Uuid>>,
    #[serde(default, deserialize_with = "nao_nulo")]
    description: Option<String>,
    #[serde(default, deserialize_with = "nao_nulo")]
    amount: Option<f64>,
    #[serde(default, deserialize_with = "nao_nulo")]
    expected_amount: Option<f64>,
    #[serde(default, deserialize_with = "nao_nulo")]
    date: Option<String>,
    #[serde(default, rename = "type", deserialize_with = "nao_nulo")]
    tipo: Option<String>,
    #[serde(default, deserialize_with = "nao_nulo")]
    status: Option<String>,
    #[serde(default, deserialize_with = "nao_nulo")]
    installments: Option<f64>,
    #[serde(default, deserialize_with = "nao_nulo")]
    receipt: Option<Anexo>,
    #[serde(default, deserialize_with = "nao_nulo")]
    payment_receipt: Option<Anexo>,
}

fn invalido(msg: &str) -> AppError {
    AppError::validation(msg)
}

fn valida_campos(
    descricao: Option<&str>,
    amount: Option<f64>,
    expected: Option<f64>,
    tipo: Option<&str>,
    status: Option<&str>,
    parcelas: Option<f64>,
) -> AppResult<()> {
    if descricao.map(str::is_empty).unwrap_or(false) {
        return Err(invalido("A descrição é obrigatória"));
    }
    if amount.map(|a| a <= 0.0).unwrap_or(false) {
        return Err(invalido("O valor deve ser positivo"));
    }
    if expected.map(|a| a <= 0.0).unwrap_or(false) {
        return Err(invalido("expectedAmount deve ser positivo"));
    }
    if tipo
        .map(|t| !matches!(t, "given" | "received" | "fgts"))
        .unwrap_or(false)
    {
        return Err(invalido("type inválido"));
    }
    if status
        .map(|s| !matches!(s, "active" | "paid"))
        .unwrap_or(false)
    {
        return Err(invalido("status inválido"));
    }
    if parcelas
        .map(|p| p.fract() != 0.0 || p < 1.0)
        .unwrap_or(false)
    {
        return Err(invalido("installments inválido"));
    }
    Ok(())
}

/// `new Date(texto)` — data inválida estoura no driver (500), como no Node.
fn data_ou_500(s: &str) -> AppResult<DateTime<Utc>> {
    parse_js_date(s).ok_or_else(|| AppError::Internal(anyhow::anyhow!("Invalid Date: {s}")))
}

// ---------------------------------------------------------------- helpers de banco

/// Categoria "Empréstimos" do usuário no tipo dado (cria azul se não existir).
async fn ensure_category(c: &mut PgConnection, loginhub_id: i32, tipo: &str) -> AppResult<Uuid> {
    let existente: Option<(Uuid,)> = sqlx::query_as(
        "select id from money_categories where loginhub_id = $1 and type = $2::money_category_type and name = 'Empréstimos' limit 1",
    )
    .bind(loginhub_id)
    .bind(tipo)
    .fetch_optional(&mut *c)
    .await?;
    if let Some((id,)) = existente {
        return Ok(id);
    }
    let (id,): (Uuid,) = sqlx::query_as(
        "insert into money_categories (loginhub_id, name, type, color) values ($1, 'Empréstimos', $2::money_category_type, '#3b82f6') returning id",
    )
    .bind(loginhub_id)
    .bind(tipo)
    .fetch_one(&mut *c)
    .await?;
    Ok(id)
}

struct NovaTx<'a> {
    loginhub_id: i32,
    loan_id: Uuid,
    descricao: String,
    amount: &'a str,
    tipo: &'a str,
    occurred_at: DateTime<Utc>,
    category_id: Uuid,
    account_id: Option<Uuid>,
    receipt: Option<&'a str>,
    mime: Option<&'a str>,
}

async fn inserir_tx(c: &mut PgConnection, t: NovaTx<'_>) -> AppResult<()> {
    sqlx::query(
        "insert into money_transactions (loginhub_id, loan_id, description, amount, type, status, occurred_at, category_id, account_id, receipt_base64, receipt_mime_type)
         values ($1, $2, $3, $4::numeric, $5::money_transaction_type, 'paid', $6, $7, $8, $9, $10)",
    )
    .bind(t.loginhub_id)
    .bind(t.loan_id)
    .bind(t.descricao)
    .bind(t.amount)
    .bind(t.tipo)
    .bind(t.occurred_at)
    .bind(t.category_id)
    .bind(t.account_id)
    .bind(t.receipt)
    .bind(t.mime)
    .execute(c)
    .await?;
    Ok(())
}

/// Valor assinado: despesa negativa, receita positiva.
fn assinado(tipo: &str, valor: &str) -> String {
    if tipo == "expense" {
        format!("-{valor}")
    } else {
        valor.to_string()
    }
}

fn tipo_inicial(loan_tipo: &str) -> &'static str {
    if loan_tipo == "received" {
        "income"
    } else {
        "expense"
    }
}

fn tipo_quitacao(loan_tipo: &str) -> &'static str {
    if loan_tipo == "received" {
        "expense"
    } else {
        "income"
    }
}

/// Valor da quitação: `expectedAmount ?? amount`.
fn valor_quitacao(l: &Loan) -> &str {
    l.expected_amount.as_deref().unwrap_or(&l.amount)
}

/// Transação inicial ("Saída") + transação de quitação (se `paid`) de um empréstimo recém-criado.
async fn gerar_transacoes_da_criacao(
    c: &mut PgConnection,
    loginhub_id: i32,
    l: &Loan,
) -> AppResult<()> {
    if let Some(conta) = l.account_id {
        let tipo = tipo_inicial(&l.tipo);
        let valor = assinado(tipo, &l.amount);
        let cat = ensure_category(c, loginhub_id, tipo).await?;
        inserir_tx(
            c,
            NovaTx {
                loginhub_id,
                loan_id: l.id,
                descricao: format!("Empréstimo (Saída): {}", l.description),
                amount: &valor,
                tipo,
                occurred_at: l.date,
                category_id: cat,
                account_id: Some(conta),
                receipt: l.receipt_base64.as_deref(),
                mime: l.receipt_mime_type.as_deref(),
            },
        )
        .await?;
        apply_balance_delta(&mut *c, loginhub_id, conta, &valor).await?;
    }
    if l.status == "paid" {
        let tipo = tipo_quitacao(&l.tipo);
        let valor = assinado(tipo, valor_quitacao(l));
        let cat = match l.category_id {
            Some(c0) => c0,
            None => ensure_category(c, loginhub_id, tipo).await?,
        };
        inserir_tx(
            c,
            NovaTx {
                loginhub_id,
                loan_id: l.id,
                descricao: format!("Empréstimo (Quitação): {}", l.description),
                amount: &valor,
                tipo,
                occurred_at: l.date,
                category_id: cat,
                account_id: l.account_id,
                receipt: l.payment_receipt_base64.as_deref(),
                mime: l.payment_receipt_mime_type.as_deref(),
            },
        )
        .await?;
        if let Some(conta) = l.account_id {
            apply_balance_delta(&mut *c, loginhub_id, conta, &valor).await?;
        }
    }
    Ok(())
}

// ---------------------------------------------------------------- GET /summary

#[derive(FromRow)]
struct ItemResumo {
    id: Uuid,
    loginhub_id: i32,
    description: String,
    amount: String,
    expected_amount: Option<String>,
    date: DateTime<Utc>,
    #[sqlx(rename = "type")]
    tipo: String,
    status: String,
    account_id: Option<Uuid>,
    category_id: Option<Uuid>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
    has_receipt: bool,
    has_payment_receipt: bool,
}

struct ItemCalc {
    valor: f64,
    tipo: String,
    ativo: bool,
}

fn soma(itens: &[ItemCalc], tipo: &str, so_ativos: bool) -> f64 {
    itens
        .iter()
        .filter(|i| i.tipo == tipo && (!so_ativos || i.ativo))
        .fold(0.0, |a, i| a + i.valor)
}

async fn resumo(State(st): State<AppState>, user: AuthUser) -> AppResult<Json<Value>> {
    let rows = sqlx::query_as::<_, ItemResumo>(
        "select id, loginhub_id, description, amount::text as amount, expected_amount::text as expected_amount, date,
                type::text as type, status::text as status, account_id, category_id, created_at, updated_at,
                (receipt_base64 is not null) as has_receipt, (payment_receipt_base64 is not null) as has_payment_receipt
         from money_loans where loginhub_id = $1 order by date desc",
    )
    .bind(user.loginhub_id)
    .fetch_all(&st.db)
    .await?;

    let f = |s: &str| s.parse::<f64>().unwrap_or(0.0);
    let calc: Vec<ItemCalc> = rows
        .iter()
        .map(|r| ItemCalc {
            valor: r
                .expected_amount
                .as_deref()
                .map(f)
                .unwrap_or_else(|| f(&r.amount)),
            tipo: r.tipo.clone(),
            ativo: r.status == "active",
        })
        .collect();
    let items: Vec<Value> = rows
        .iter()
        .map(|r| {
            let mut m = Map::new();
            m.insert("id".into(), json!(r.id));
            m.insert("loginhubId".into(), json!(r.loginhub_id));
            m.insert("description".into(), json!(r.description));
            m.insert("amount".into(), numero(&r.amount));
            if let Some(e) = &r.expected_amount {
                m.insert("expectedAmount".into(), numero(e));
            }
            m.insert("date".into(), json!(data_iso(&r.date)));
            m.insert("type".into(), json!(r.tipo));
            m.insert("status".into(), json!(r.status));
            m.insert("accountId".into(), json!(r.account_id));
            m.insert("categoryId".into(), json!(r.category_id));
            m.insert("createdAt".into(), json!(data_iso(&r.created_at)));
            m.insert("updatedAt".into(), json!(data_iso(&r.updated_at)));
            m.insert("hasReceipt".into(), json!(r.has_receipt));
            m.insert("hasPaymentReceipt".into(), json!(r.has_payment_receipt));
            Value::Object(m)
        })
        .collect();
    let ativos = calc.iter().filter(|i| i.ativo).count();
    let fl = |n: f64| numero(&n.to_string());
    Ok(Json(json!({
        "activeCount": ativos,
        "paidCount": rows.iter().filter(|r| r.status == "paid").count(),
        "totalAmountGiven": fl(soma(&calc, "given", false)),
        "totalAmountReceived": fl(soma(&calc, "received", false)),
        "totalAmountFGTS": fl(soma(&calc, "fgts", false)),
        "totalActiveAmountGiven": fl(soma(&calc, "given", true)),
        "totalActiveAmountReceived": fl(soma(&calc, "received", true)),
        "totalActiveAmountFGTS": fl(soma(&calc, "fgts", true)),
        "items": items,
    })))
}

// ---------------------------------------------------------------- POST /

fn insert_sql() -> String {
    format!(
        "insert into money_loans (loginhub_id, description, amount, expected_amount, date, type, status, account_id, category_id,
            receipt_base64, receipt_mime_type, payment_receipt_base64, payment_receipt_mime_type)
         values ($1, $2, $3::numeric, $4::numeric, $5, $6::money_loan_type, $7::money_loan_status, $8, $9, $10, $11, $12, $13) returning {COLS}"
    )
}

async fn inserir_loan(
    c: &mut PgConnection,
    loginhub_id: i32,
    b: &CriarBody,
    descricao: &str,
    amount: &str,
    expected: &str,
    data: DateTime<Utc>,
) -> AppResult<Loan> {
    let l = sqlx::query_as::<_, Loan>(&(insert_sql()))
        .bind(loginhub_id)
        .bind(descricao)
        .bind(amount)
        .bind(expected)
        .bind(data)
        .bind(&b.tipo)
        .bind(b.status.as_deref().unwrap_or("active"))
        .bind(b.account_id)
        .bind(b.category_id)
        .bind(b.receipt.as_ref().map(|a| a.base64.as_str()))
        .bind(b.receipt.as_ref().map(|a| a.mime_type.as_str()))
        .bind(b.payment_receipt.as_ref().map(|a| a.base64.as_str()))
        .bind(b.payment_receipt.as_ref().map(|a| a.mime_type.as_str()))
        .fetch_one(&mut *c)
        .await?;
    Ok(l)
}

async fn criar(
    State(st): State<AppState>,
    user: AuthUser,
    ValidJson(b): ValidJson<CriarBody>,
) -> AppResult<(StatusCode, Json<Value>)> {
    valida_campos(
        Some(&b.description),
        Some(b.amount),
        b.expected_amount,
        Some(&b.tipo),
        b.status.as_deref(),
        b.installments,
    )?;
    let data = data_ou_500(&b.date)?;
    let parcelas = b.installments.unwrap_or(1.0) as u32;
    let mut tx = st.db.begin().await?;

    if parcelas > 1 {
        let por_parcela = b.amount / f64::from(parcelas);
        let esperado = b
            .expected_amount
            .map(|e| e / f64::from(parcelas))
            .unwrap_or(por_parcela);
        let (amount, expected) = (js_num_str(por_parcela), js_num_str(esperado));
        let mut criados = Vec::new();
        for i in 1..=parcelas {
            let desc = format!("{} ({}/{})", b.description, i, parcelas);
            criados.push(
                inserir_loan(
                    &mut tx,
                    user.loginhub_id,
                    &b,
                    &desc,
                    &amount,
                    &expected,
                    somar_meses_js(data, i - 1),
                )
                .await?,
            );
        }
        for l in &criados {
            gerar_transacoes_da_criacao(&mut tx, user.loginhub_id, l).await?;
        }
        tx.commit().await?;
        return Ok((
            StatusCode::CREATED,
            Json(
                json!({ "message": format!("{parcelas} parcelas criadas com sucesso"), "createdCount": criados.len() }),
            ),
        ));
    }

    let amount = js_num_str(b.amount);
    let expected = b
        .expected_amount
        .map(js_num_str)
        .unwrap_or_else(|| amount.clone());
    let l = inserir_loan(
        &mut tx,
        user.loginhub_id,
        &b,
        &b.description,
        &amount,
        &expected,
        data,
    )
    .await?;
    gerar_transacoes_da_criacao(&mut tx, user.loginhub_id, &l).await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(loan_json(&l))))
}

// ---------------------------------------------------------------- PUT /:id

#[derive(FromRow)]
struct TxLoan {
    id: Uuid,
    account_id: Option<Uuid>,
    amount: String,
    #[sqlx(rename = "type")]
    tipo: String,
}

/// Reverte o efeito da transação no saldo e a apaga.
async fn desfazer_tx(c: &mut PgConnection, loginhub_id: i32, t: &TxLoan) -> AppResult<()> {
    if let Some(conta) = t.account_id {
        apply_balance_delta(&mut *c, loginhub_id, conta, &negate(&t.amount)).await?;
    }
    sqlx::query("delete from money_transactions where id = $1")
        .bind(t.id)
        .execute(c)
        .await?;
    Ok(())
}

/// Atualiza campos da transação existente (e o saldo: reverte o antigo, aplica o novo).
#[allow(clippy::too_many_arguments)]
async fn reescrever_tx(
    c: &mut PgConnection,
    loginhub_id: i32,
    t: &TxLoan,
    nova: &str,
    conta: Option<Uuid>,
    l: &Loan,
    cat: Option<Uuid>,
    pagamento: bool,
) -> AppResult<()> {
    if let Some(antiga) = t.account_id {
        apply_balance_delta(&mut *c, loginhub_id, antiga, &negate(&t.amount)).await?;
    }
    let (b64, mime) = if pagamento {
        (
            l.payment_receipt_base64.as_deref(),
            l.payment_receipt_mime_type.as_deref(),
        )
    } else {
        (l.receipt_base64.as_deref(), l.receipt_mime_type.as_deref())
    };
    sqlx::query(
        "update money_transactions set amount = $2::numeric, account_id = $3, occurred_at = $4,
            category_id = coalesce($5, category_id), receipt_base64 = $6, receipt_mime_type = $7 where id = $1",
    )
    .bind(t.id)
    .bind(nova)
    .bind(conta)
    .bind(l.date)
    .bind(cat)
    .bind(b64)
    .bind(mime)
    .execute(&mut *c)
    .await?;
    if let Some(conta) = conta {
        apply_balance_delta(&mut *c, loginhub_id, conta, nova).await?;
    }
    Ok(())
}

/// Sincroniza a transação inicial com o empréstimo atualizado.
async fn sincronizar_inicial(
    c: &mut PgConnection,
    loginhub_id: i32,
    l: &Loan,
    existente: Option<&TxLoan>,
) -> AppResult<()> {
    let tipo = tipo_inicial(&l.tipo);
    match (l.account_id, existente) {
        (Some(conta), Some(t)) => {
            let valor = assinado(tipo, &l.amount);
            reescrever_tx(c, loginhub_id, t, &valor, Some(conta), l, None, false).await
        }
        (Some(conta), None) => {
            let valor = assinado(tipo, &l.amount);
            let cat = ensure_category(c, loginhub_id, tipo).await?;
            inserir_tx(
                c,
                NovaTx {
                    loginhub_id,
                    loan_id: l.id,
                    descricao: format!("Empréstimo (Saída): {}", l.description),
                    amount: &valor,
                    tipo,
                    occurred_at: l.date,
                    category_id: cat,
                    account_id: Some(conta),
                    receipt: l.receipt_base64.as_deref(),
                    mime: l.receipt_mime_type.as_deref(),
                },
            )
            .await?;
            apply_balance_delta(&mut *c, loginhub_id, conta, &valor).await
        }
        (None, Some(t)) => desfazer_tx(c, loginhub_id, t).await,
        (None, None) => Ok(()),
    }
}

/// Sincroniza a transação de quitação (cria, atualiza ou remove conforme o status).
async fn sincronizar_quitacao(
    c: &mut PgConnection,
    loginhub_id: i32,
    l: &Loan,
    existente: Option<&TxLoan>,
) -> AppResult<()> {
    let tipo = tipo_quitacao(&l.tipo);
    if l.status != "paid" {
        return match existente {
            Some(t) => desfazer_tx(c, loginhub_id, t).await,
            None => Ok(()),
        };
    }
    let valor = assinado(tipo, valor_quitacao(l));
    let cat = match l.category_id {
        Some(c0) => c0,
        None => ensure_category(c, loginhub_id, tipo).await?,
    };
    if let Some(t) = existente {
        return reescrever_tx(c, loginhub_id, t, &valor, l.account_id, l, Some(cat), true).await;
    }
    inserir_tx(
        c,
        NovaTx {
            loginhub_id,
            loan_id: l.id,
            descricao: format!("Empréstimo (Quitação): {}", l.description),
            amount: &valor,
            tipo,
            occurred_at: l.date,
            category_id: cat,
            account_id: l.account_id,
            receipt: l.payment_receipt_base64.as_deref(),
            mime: l.payment_receipt_mime_type.as_deref(),
        },
    )
    .await?;
    if let Some(conta) = l.account_id {
        apply_balance_delta(&mut *c, loginhub_id, conta, &valor).await?;
    }
    Ok(())
}

/// Colunas do UPDATE a partir do corpo (só as presentes), na ordem em que são ligadas.
struct Campos {
    sets: Vec<String>,
}

impl Campos {
    fn add(&mut self, coluna: &str, cast: &str) {
        let n = self.sets.len() + 3;
        self.sets.push(format!("{coluna} = ${n}{cast}"));
    }
}

async fn atualizar(
    State(st): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
    ValidJson(b): ValidJson<AtualizarBody>,
) -> AppResult<Json<Value>> {
    valida_campos(
        b.description.as_deref(),
        b.amount,
        b.expected_amount,
        b.tipo.as_deref(),
        b.status.as_deref(),
        b.installments,
    )?;
    let data = b.date.as_deref().map(data_ou_500).transpose()?;
    let id = id_da_rota(&id)?;

    // expectedAmount: o informado; senão, se veio amount, ele zera o esperado para o próprio amount.
    let expected: Option<String> = b.expected_amount.or(b.amount).map(js_num_str);
    let amount = b.amount.map(js_num_str);

    let mut c = Campos { sets: vec![] };
    let mut ordem: Vec<&str> = vec![];
    for (nome, coluna, cast, presente) in [
        ("description", "description", "", b.description.is_some()),
        ("type", "type", "::money_loan_type", b.tipo.is_some()),
        (
            "status",
            "status",
            "::money_loan_status",
            b.status.is_some(),
        ),
        ("account_id", "account_id", "", b.account_id.is_some()),
        ("category_id", "category_id", "", b.category_id.is_some()),
        ("amount", "amount", "::numeric", amount.is_some()),
        (
            "expected_amount",
            "expected_amount",
            "::numeric",
            expected.is_some(),
        ),
        ("date", "date", "", data.is_some()),
        ("receipt", "receipt_base64", "", b.receipt.is_some()),
        ("receipt_mime", "receipt_mime_type", "", b.receipt.is_some()),
        (
            "payment",
            "payment_receipt_base64",
            "",
            b.payment_receipt.is_some(),
        ),
        (
            "payment_mime",
            "payment_receipt_mime_type",
            "",
            b.payment_receipt.is_some(),
        ),
    ] {
        if presente {
            c.add(coluna, cast);
            ordem.push(nome);
        }
    }
    c.sets.push("updated_at = now()".into());
    let sql = format!(
        "update money_loans set {} where id = $1 and loginhub_id = $2 returning {COLS}",
        c.sets.join(", ")
    );
    let mut q = sqlx::query_as::<_, Loan>(&(sql))
        .bind(id)
        .bind(user.loginhub_id);
    for nome in ordem {
        q = match nome {
            "description" => q.bind(b.description.clone()),
            "type" => q.bind(b.tipo.clone()),
            "status" => q.bind(b.status.clone()),
            "account_id" => q.bind(b.account_id.flatten()),
            "category_id" => q.bind(b.category_id.flatten()),
            "amount" => q.bind(amount.clone()),
            "expected_amount" => q.bind(expected.clone()),
            "date" => q.bind(data),
            "receipt" => q.bind(b.receipt.as_ref().map(|a| a.base64.clone())),
            "receipt_mime" => q.bind(b.receipt.as_ref().map(|a| a.mime_type.clone())),
            "payment" => q.bind(b.payment_receipt.as_ref().map(|a| a.base64.clone())),
            _ => q.bind(b.payment_receipt.as_ref().map(|a| a.mime_type.clone())),
        };
    }

    let mut tx = st.db.begin().await?;
    let Some(l) = q.fetch_optional(&mut *tx).await? else {
        return Err(nao_encontrado());
    };

    let todas = sqlx::query_as::<_, TxLoan>("select id, account_id, amount::text as amount, type::text as type from money_transactions where loan_id = $1")
        .bind(l.id)
        .fetch_all(&mut *tx)
        .await?;
    let inicial = todas.iter().find(|t| t.tipo == tipo_inicial(&l.tipo));
    let quitacao = todas.iter().find(|t| t.tipo == tipo_quitacao(&l.tipo));
    sincronizar_inicial(&mut tx, user.loginhub_id, &l, inicial).await?;
    sincronizar_quitacao(&mut tx, user.loginhub_id, &l, quitacao).await?;
    tx.commit().await?;
    Ok(Json(loan_json(&l)))
}

// ---------------------------------------------------------------- DELETE /:id

async fn remover(
    State(st): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
) -> AppResult<StatusCode> {
    let id = id_da_rota(&id)?;
    let r = sqlx::query("delete from money_loans where id = $1 and loginhub_id = $2")
        .bind(id)
        .bind(user.loginhub_id)
        .execute(&st.db)
        .await?;
    if r.rows_affected() == 0 {
        return Err(nao_encontrado());
    }
    Ok(StatusCode::NO_CONTENT)
}

// ---------------------------------------------------------------- recibos

/// `authOrConsumer('receipt.read')`.
struct LeitorRecibo(AuthUser);

impl FromRequestParts<AppState> for LeitorRecibo {
    type Rejection = AppError;
    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        auth_or_consumer(parts, state, &["receipt.read"])
            .await
            .map(Self)
    }
}

pub(crate) async fn enviar_recibo(
    st: &AppState,
    loginhub_id: i32,
    id: &str,
    pagamento: bool,
) -> AppResult<Response> {
    let id = id_da_rota(id)?;
    let sql = if pagamento {
        "select payment_receipt_base64, payment_receipt_mime_type from money_loans where id = $1 and loginhub_id = $2"
    } else {
        "select receipt_base64, receipt_mime_type from money_loans where id = $1 and loginhub_id = $2"
    };
    let row: Option<(Option<String>, Option<String>)> = sqlx::query_as(sql)
        .bind(id)
        .bind(loginhub_id)
        .fetch_optional(&st.db)
        .await?;
    let (Some(b64), Some(mime)) = row
        .map(|(b, m)| (b.filter(|s| !s.is_empty()), m.filter(|s| !s.is_empty())))
        .unwrap_or((None, None))
    else {
        return Err(AppError::code(StatusCode::NOT_FOUND, "no_receipt"));
    };
    // Buffer.from(base64) do Node é tolerante: ignora lixo e padding ausente.
    let limpo: String = b64
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '/'))
        .collect();
    let bytes = base64::engine::general_purpose::STANDARD_NO_PAD
        .decode(limpo.as_bytes())
        .unwrap_or_default();
    let mut resp = (StatusCode::OK, bytes).into_response();
    let h = resp.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_str(&mime).map_err(|e| AppError::Internal(e.into()))?,
    );
    h.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, max-age=300"),
    );
    Ok(resp)
}

async fn recibo(
    State(st): State<AppState>,
    LeitorRecibo(user): LeitorRecibo,
    Path(id): Path<String>,
) -> AppResult<Response> {
    enviar_recibo(&st, user.loginhub_id, &id, false).await
}

async fn recibo_pagamento(
    State(st): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
) -> AppResult<Response> {
    enviar_recibo(&st, user.loginhub_id, &id, true).await
}
