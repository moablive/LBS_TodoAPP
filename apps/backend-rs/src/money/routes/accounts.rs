//! Porta de `routes/accounts.ts`: CRUD de contas, pagar fatura e vincular pagamento de fatura.
use axum::{
    extract::{Path, State},
    http::StatusCode,
    routing::{delete, get, patch, post},
    Json, Router,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{json, Value};
use sqlx::{FromRow, Postgres, Transaction};
use uuid::Uuid;

use crate::{
    money::auth::AuthUser,
    money::error::{AppError, AppResult},
    money::routes::empresas::garantir_empresa_do_dono,
    money::services::ledger::apply_balance_delta,
    money::validate::ValidJson,
    state::AppState,
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/", get(listar).post(criar))
        .route("/{id}", patch(atualizar))
        .route("/{id}", delete(remover))
        .route("/{id}/pay-invoice", post(pagar_fatura))
        .route("/{id}/link-invoice-payment", post(vincular_pagamento))
}

#[derive(Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Conta {
    pub id: Uuid,
    pub loginhub_id: i32,
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub bank_code: Option<String>,
    pub custom_icon_url: Option<String>,
    pub current_balance: String,
    pub freeze_balance: bool,
    pub credit_limit: Option<String>,
    pub closing_day: Option<String>,
    pub due_day: Option<String>,
    pub empresa_id: Option<Uuid>,
    #[serde(serialize_with = "crate::money::util::ts")]
    pub created_at: DateTime<Utc>,
}

const COLS: &str = "id, loginhub_id, name, type::text as kind, bank_code, custom_icon_url, current_balance::text as current_balance, \
    freeze_balance, credit_limit::text as credit_limit, closing_day::text as closing_day, due_day::text as due_day, empresa_id, created_at";

/// zod `.nullish()` + `.partial()`: distingue "campo ausente" de "campo null".
fn dupla<'de, D, T>(d: D) -> Result<Option<Option<T>>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(d).map(Some)
}

/// Campo que, se presente, não aceita `null` (zod `.optional()`/`.default()`).
fn so_presente<'de, D, T>(d: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(d).map(Some)
}

fn len16(s: &str) -> usize {
    s.encode_utf16().count()
}

/// Corta em `n` unidades UTF-16 (o `.slice(0, n)` do JS).
fn corta16(s: &str, n: usize) -> String {
    let u: Vec<u16> = s.encode_utf16().take(n).collect();
    String::from_utf16_lossy(&u)
}

/// `Number.prototype.toFixed(2)`: empate exato (ex.: 0.125) arredonda para longe do zero; o `format!` do Rust vai ao par.
fn to_fixed2(x: f64) -> String {
    // `{:.40}` imprime a expansão decimal exata do f64: empate = dígito 5 na 3ª casa e só zeros depois.
    let exato = format!("{:.40}", x.abs());
    let frac = exato.split_once('.').map(|(_, f)| f).unwrap_or("");
    if frac.len() > 2 && frac.as_bytes()[2] == b'5' && frac[3..].bytes().all(|b| b == b'0') {
        return format!("{:.2}", x + x.signum() * 0.001);
    }
    format!("{x:.2}")
}

/// `id` de rota inválido: no Node o Postgres rejeita o cast e vira 500.
fn uuid_ou_500(id: &str) -> AppResult<Uuid> {
    Uuid::parse_str(id)
        .map_err(|e| AppError::Internal(anyhow::anyhow!("uuid inválido na rota: {e}")))
}

fn http(status: u16, code: &str) -> AppError {
    AppError::code(
        StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_REQUEST),
        code,
    )
}

#[derive(Deserialize, Clone, Copy)]
#[serde(rename_all = "snake_case")]
enum Tipo {
    Checking,
    Savings,
    CreditCard,
    Wallet,
    Investment,
    Other,
    Cash,
}

impl Tipo {
    fn as_str(self) -> &'static str {
        match self {
            Tipo::Checking => "checking",
            Tipo::Savings => "savings",
            Tipo::CreditCard => "credit_card",
            Tipo::Wallet => "wallet",
            Tipo::Investment => "investment",
            Tipo::Other => "other",
            Tipo::Cash => "cash",
        }
    }
}

fn texto(campo: &str, v: &str, min: usize, max: usize) -> AppResult<String> {
    let t = v.trim();
    if len16(t) < min || len16(t) > max {
        return Err(AppError::validation(format!("{campo} inválido")));
    }
    Ok(t.to_string())
}

fn dia_valido(campo: &str, v: i64) -> AppResult<()> {
    if (1..=31).contains(&v) {
        Ok(())
    } else {
        Err(AppError::validation(format!("{campo} inválido")))
    }
}

fn finito(campo: &str, v: f64) -> AppResult<f64> {
    if v.is_finite() {
        Ok(v)
    } else {
        Err(AppError::validation(format!("{campo} inválido")))
    }
}

// ---------------------------------------------------------------- GET /
async fn listar(State(st): State<AppState>, user: AuthUser) -> AppResult<Json<Vec<Conta>>> {
    let rows = sqlx::query_as::<_, Conta>(
        &(format!("select {COLS} from money_accounts where loginhub_id = $1 order by name asc")),
    )
    .bind(user.loginhub_id)
    .fetch_all(&st.db)
    .await?;
    Ok(Json(rows))
}

// ---------------------------------------------------------------- POST /
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CriarBody {
    name: String,
    #[serde(rename = "type")]
    kind: Tipo,
    #[serde(default)]
    bank_code: Option<String>,
    #[serde(default)]
    custom_icon_url: Option<String>,
    #[serde(default, deserialize_with = "so_presente")]
    current_balance: Option<f64>,
    #[serde(default, deserialize_with = "so_presente")]
    freeze_balance: Option<bool>,
    #[serde(default)]
    credit_limit: Option<f64>,
    #[serde(default)]
    closing_day: Option<i64>,
    #[serde(default)]
    due_day: Option<i64>,
    #[serde(default)]
    empresa_id: Option<Uuid>,
}

/// Valor monetário opcional: `valor ? valor.toFixed(2) : null` (zero vira null, como no Node).
fn dinheiro_ou_nulo(v: Option<f64>) -> Option<String> {
    v.filter(|x| *x != 0.0).map(to_fixed2)
}

/// Dia do mês opcional: `dia ? String(dia) : null`.
fn dia_ou_nulo(v: Option<i64>) -> Option<String> {
    v.filter(|d| *d != 0).map(|d| d.to_string())
}

async fn criar(
    State(st): State<AppState>,
    user: AuthUser,
    ValidJson(b): ValidJson<CriarBody>,
) -> AppResult<(StatusCode, Json<Conta>)> {
    let nome = texto("name", &b.name, 1, 120)?;
    let bank_code = b
        .bank_code
        .as_deref()
        .map(|v| texto("bankCode", v, 1, 32))
        .transpose()?;
    let icone = b
        .custom_icon_url
        .as_deref()
        .map(|v| texto("customIconUrl", v, 0, 500_000))
        .transpose()?;
    let saldo = finito("currentBalance", b.current_balance.unwrap_or(0.0))?;
    let limite = b
        .credit_limit
        .map(|v| finito("creditLimit", v))
        .transpose()?;
    for (c, d) in [("closingDay", b.closing_day), ("dueDay", b.due_day)] {
        if let Some(d) = d {
            dia_valido(c, d)?;
        }
    }
    if !garantir_empresa_do_dono(&st.db, user.loginhub_id, b.empresa_id).await? {
        return Err(AppError::bad_request("empresa_invalida"));
    }
    let row = sqlx::query_as::<_, Conta>(&(format!(
        "insert into money_accounts (loginhub_id, name, type, bank_code, custom_icon_url, current_balance, freeze_balance,
           credit_limit, closing_day, due_day, empresa_id)
         values ($1, $2, $3::money_account_type, $4, $5, $6::text::numeric, $7, $8::text::numeric, $9::text::numeric, $10::text::numeric, $11)
         returning {COLS}"
    )))
    .bind(user.loginhub_id)
    .bind(nome)
    .bind(b.kind.as_str())
    .bind(bank_code)
    .bind(icone)
    .bind(to_fixed2(saldo))
    .bind(b.freeze_balance.unwrap_or(false))
    .bind(dinheiro_ou_nulo(limite))
    .bind(dia_ou_nulo(b.closing_day))
    .bind(dia_ou_nulo(b.due_day))
    .bind(b.empresa_id)
    .fetch_one(&st.db)
    .await?;
    Ok((StatusCode::CREATED, Json(row)))
}

// ---------------------------------------------------------------- PATCH /:id
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct AtualizarBody {
    #[serde(default, deserialize_with = "so_presente")]
    name: Option<String>,
    #[serde(default, rename = "type", deserialize_with = "so_presente")]
    kind: Option<Tipo>,
    #[serde(default, deserialize_with = "dupla")]
    bank_code: Option<Option<String>>,
    #[serde(default, deserialize_with = "dupla")]
    custom_icon_url: Option<Option<String>>,
    #[serde(default, deserialize_with = "so_presente")]
    current_balance: Option<f64>,
    #[serde(default, deserialize_with = "so_presente")]
    freeze_balance: Option<bool>,
    #[serde(default, deserialize_with = "dupla")]
    credit_limit: Option<Option<f64>>,
    #[serde(default, deserialize_with = "dupla")]
    closing_day: Option<Option<i64>>,
    #[serde(default, deserialize_with = "dupla")]
    due_day: Option<Option<i64>>,
    #[serde(default, deserialize_with = "dupla")]
    empresa_id: Option<Option<Uuid>>,
}

/// Valor de uma coluna do UPDATE dinâmico, já no formato em que é ligado à consulta.
enum Valor {
    Txt(Option<String>),
    Bool(bool),
    Uuid(Option<Uuid>),
}

async fn atualizar(
    State(st): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
    ValidJson(b): ValidJson<AtualizarBody>,
) -> AppResult<Json<Conta>> {
    let mut sets: Vec<(&str, &str, Valor)> = vec![]; // (coluna, cast, valor)
    if let Some(v) = &b.name {
        sets.push(("name", "", Valor::Txt(Some(texto("name", v, 1, 120)?))));
    }
    if let Some(k) = b.kind {
        sets.push((
            "type",
            "::money_account_type",
            Valor::Txt(Some(k.as_str().to_string())),
        ));
    }
    if let Some(v) = &b.bank_code {
        sets.push((
            "bank_code",
            "",
            Valor::Txt(
                v.as_deref()
                    .map(|s| texto("bankCode", s, 1, 32))
                    .transpose()?,
            ),
        ));
    }
    if let Some(v) = &b.custom_icon_url {
        sets.push((
            "custom_icon_url",
            "",
            Valor::Txt(
                v.as_deref()
                    .map(|s| texto("customIconUrl", s, 0, 500_000))
                    .transpose()?,
            ),
        ));
    }
    if let Some(v) = b.current_balance {
        sets.push((
            "current_balance",
            "::text::numeric",
            Valor::Txt(Some(to_fixed2(finito("currentBalance", v)?))),
        ));
    }
    if let Some(v) = b.freeze_balance {
        sets.push(("freeze_balance", "", Valor::Bool(v)));
    }
    if let Some(v) = b.credit_limit {
        sets.push((
            "credit_limit",
            "::text::numeric",
            Valor::Txt(dinheiro_ou_nulo(
                v.map(|x| finito("creditLimit", x)).transpose()?,
            )),
        ));
    }
    for (col, v) in [("closing_day", b.closing_day), ("due_day", b.due_day)] {
        if let Some(v) = v {
            if let Some(d) = v {
                dia_valido(col, d)?;
            }
            sets.push((col, "::text::numeric", Valor::Txt(dia_ou_nulo(v))));
        }
    }
    if let Some(v) = b.empresa_id {
        if !garantir_empresa_do_dono(&st.db, user.loginhub_id, v).await? {
            return Err(AppError::bad_request("empresa_invalida"));
        }
        sets.push(("empresa_id", "", Valor::Uuid(v)));
    }
    let id = uuid_ou_500(&id)?;
    // Sem nenhum campo o drizzle lança "No values to set" (500).
    if sets.is_empty() {
        return Err(AppError::Internal(anyhow::anyhow!("No values to set")));
    }
    let lista: Vec<String> = sets
        .iter()
        .enumerate()
        .map(|(i, (c, cast, _))| format!("{c} = ${}{cast}", i + 3))
        .collect();
    let sql = format!(
        "update money_accounts set {} where id = $1 and loginhub_id = $2 returning {COLS}",
        lista.join(", ")
    );
    let mut q = sqlx::query_as::<_, Conta>(&(sql))
        .bind(id)
        .bind(user.loginhub_id);
    for (_, _, v) in sets {
        q = match v {
            Valor::Txt(t) => q.bind(t),
            Valor::Bool(x) => q.bind(x),
            Valor::Uuid(u) => q.bind(u),
        };
    }
    q.fetch_optional(&st.db)
        .await?
        .map(Json)
        .ok_or_else(AppError::not_found)
}

// ---------------------------------------------------------------- DELETE /:id
async fn remover(
    State(st): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
) -> AppResult<StatusCode> {
    let id = uuid_ou_500(&id)?;
    let r = sqlx::query("delete from money_accounts where id = $1 and loginhub_id = $2")
        .bind(id)
        .bind(user.loginhub_id)
        .execute(&st.db)
        .await?;
    if r.rows_affected() == 0 {
        return Err(AppError::not_found());
    }
    Ok(StatusCode::NO_CONTENT)
}

// ---------------------------------------------------------------- lançamento (linha completa do `returning *`)
#[derive(Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
struct Lancamento {
    id: Uuid,
    loginhub_id: i32,
    description: String,
    amount: String,
    #[serde(rename = "type")]
    kind: String,
    status: String,
    #[serde(serialize_with = "crate::money::util::ts")]
    occurred_at: DateTime<Utc>,
    category_id: Uuid,
    account_id: Option<Uuid>,
    subscription_id: Option<Uuid>,
    investment_id: Option<Uuid>,
    loan_id: Option<Uuid>,
    invoice_card_id: Option<Uuid>,
    receipt_base64: Option<String>,
    receipt_mime_type: Option<String>,
    empresa_id: Option<Uuid>,
    #[serde(serialize_with = "crate::money::util::ts")]
    created_at: DateTime<Utc>,
    #[serde(serialize_with = "crate::money::util::ts")]
    updated_at: DateTime<Utc>,
}

const COLS_TX: &str = "id, loginhub_id, description, amount::text as amount, type::text as kind, status::text as status, occurred_at, \
    category_id, account_id, subscription_id, investment_id, loan_id, invoice_card_id, receipt_base64, receipt_mime_type, empresa_id, \
    created_at, updated_at";

// ---------------------------------------------------------------- POST /:id/pay-invoice
const MIMES_COMPROVANTE: [&str; 4] = ["image/png", "image/jpeg", "image/webp", "application/pdf"];
const MAX_COMPROVANTE_BYTES: usize = 5 * 1024 * 1024;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ComprovanteBody {
    mime_type: String,
    base64: String,
}

/// Comprovante validado: mimeType permitido e base64 sem o prefixo `data:...;base64,`.
struct Comprovante {
    mime: String,
    base64: String,
}

fn valida_comprovante(c: ComprovanteBody) -> AppResult<Comprovante> {
    let erro = |m: &str| AppError::validation(m.to_string());
    if !MIMES_COMPROVANTE.contains(&c.mime_type.as_str()) {
        return Err(erro("mimeType inválido"));
    }
    let mut b64 = c.base64.as_str();
    // ^data:[\w.+-]+/[\w.+-]+;base64,
    if let Some(resto) = b64.strip_prefix("data:") {
        if let Some((cab, corpo)) = resto.split_once(";base64,") {
            let tok = |s: &str| {
                !s.is_empty()
                    && s.chars()
                        .all(|ch| ch.is_ascii_alphanumeric() || "_.+-".contains(ch))
            };
            if cab.split_once('/').is_some_and(|(a, b)| tok(a) && tok(b)) {
                b64 = corpo;
            }
        }
    }
    let b64 = b64.trim();
    let sem_pad = b64.trim_end_matches('=');
    let valido = !b64.is_empty()
        && b64.len() - sem_pad.len() <= 2
        && !sem_pad.is_empty()
        && sem_pad
            .bytes()
            .all(|x| x.is_ascii_alphanumeric() || x == b'+' || x == b'/');
    if !valido {
        return Err(erro("Receipt is not valid base64"));
    }
    if (b64.len() * 3).div_ceil(4) > MAX_COMPROVANTE_BYTES {
        return Err(erro("Receipt exceeds maximum size"));
    }
    Ok(Comprovante {
        mime: c.mime_type,
        base64: b64.to_string(),
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PagarFaturaBody {
    amount: f64,
    #[serde(default, deserialize_with = "dupla")]
    source_account_id: Option<Option<Uuid>>,
    category_id: Uuid,
    date: String,
    #[serde(default, deserialize_with = "so_presente")]
    description: Option<String>,
    #[serde(default, deserialize_with = "dupla")]
    receipt: Option<Option<ComprovanteBody>>,
}

/// zod `z.string().datetime()`: ISO 8601 com `Z` (sem deslocamento).
fn data_iso(s: &str) -> AppResult<DateTime<Utc>> {
    if !s.ends_with('Z') {
        return Err(AppError::validation("Invalid datetime"));
    }
    DateTime::parse_from_rfc3339(s)
        .map(|d| d.with_timezone(&Utc))
        .map_err(|_| AppError::validation("Invalid datetime"))
}

async fn inserir_lancamento(
    tx: &mut Transaction<'_, Postgres>,
    user_id: i32,
    p: &NovoLancamento<'_>,
) -> AppResult<Lancamento> {
    let row = sqlx::query_as::<_, Lancamento>(&(format!(
        "insert into money_transactions (loginhub_id, description, amount, type, status, occurred_at, category_id, account_id,
           receipt_base64, receipt_mime_type)
         values ($1, $2, $3::text::numeric, $4::money_transaction_type, 'paid', $5, $6, $7, $8, $9)
         returning {COLS_TX}"
    )))
    .bind(user_id)
    .bind(p.descricao)
    .bind(p.valor)
    .bind(p.tipo)
    .bind(p.data)
    .bind(p.categoria)
    .bind(p.conta)
    .bind(p.comprovante.map(|c| c.base64.as_str()))
    .bind(p.comprovante.map(|c| c.mime.as_str()))
    .fetch_one(&mut **tx)
    .await?;
    Ok(row)
}

struct NovoLancamento<'a> {
    descricao: &'a str,
    valor: &'a str,
    tipo: &'a str,
    data: DateTime<Utc>,
    categoria: Uuid,
    conta: Uuid,
    comprovante: Option<&'a Comprovante>,
}

async fn pagar_fatura(
    State(st): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
    ValidJson(b): ValidJson<PagarFaturaBody>,
) -> AppResult<(StatusCode, Json<Value>)> {
    if !b.amount.is_finite() || b.amount <= 0.0 {
        return Err(AppError::validation("amount inválido"));
    }
    let Some(origem) = b.source_account_id else {
        return Err(AppError::validation("sourceAccountId obrigatório"));
    };
    let data = data_iso(&b.date)?;
    let descricao = match &b.description {
        Some(d) => texto("description", d, 1, 255)?,
        None => "Pagamento de Fatura".to_string(),
    };
    let comprovante = b.receipt.flatten().map(valida_comprovante).transpose()?;
    let cartao = uuid_ou_500(&id)?;

    let mut tx = st.db.begin().await?;
    // 1. Receita na conta do cartão (reduz a dívida). O comprovante fica nela só quando não há conta de origem.
    let na_origem = origem.is_none() || origem == Some(cartao);
    let cc = inserir_lancamento(
        &mut tx,
        user.loginhub_id,
        &NovoLancamento {
            descricao: &descricao,
            valor: &to_fixed2(b.amount),
            tipo: "income",
            data,
            categoria: b.category_id,
            conta: cartao,
            comprovante: if na_origem {
                comprovante.as_ref()
            } else {
                None
            },
        },
    )
    .await?;
    apply_balance_delta(&mut *tx, user.loginhub_id, cartao, &cc.amount).await?;

    // 2. Despesa na conta de origem, se houver (e for outra conta).
    let mut origem_tx: Option<Lancamento> = None;
    if let Some(o) = origem.filter(|o| *o != cartao) {
        let t = inserir_lancamento(
            &mut tx,
            user.loginhub_id,
            &NovoLancamento {
                descricao: &descricao,
                valor: &to_fixed2(-b.amount.abs()),
                tipo: "expense",
                data,
                categoria: b.category_id,
                conta: o,
                comprovante: comprovante.as_ref(),
            },
        )
        .await?;
        apply_balance_delta(&mut *tx, user.loginhub_id, o, &t.amount).await?;
        origem_tx = Some(t);
    }
    tx.commit().await?;
    Ok((
        StatusCode::CREATED,
        Json(json!({ "ccTx": cc, "sourceTx": origem_tx })),
    ))
}

// ---------------------------------------------------------------- POST /:id/link-invoice-payment
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct VincularBody {
    transaction_id: Uuid,
}

#[derive(FromRow)]
struct Origem {
    id: Uuid,
    kind: String,
    amount: String,
    description: String,
    occurred_at: DateTime<Utc>,
    status: String,
    category_id: Uuid,
    account_id: Option<Uuid>,
    subscription_id: Option<Uuid>,
    invoice_card_id: Option<Uuid>,
}

/// Pagamento de fatura = conta de cartão de crédito + categoria com "FATURA" no nome (dentro da transação).
async fn eh_pagamento_fatura(
    tx: &mut Transaction<'_, Postgres>,
    conta: Uuid,
    categoria: Uuid,
) -> AppResult<bool> {
    let r: Option<(bool,)> = sqlx::query_as(
        "select (a.type = 'credit_card' and upper(c.name) like '%FATURA%') from money_accounts a, money_categories c where a.id = $1 and c.id = $2",
    )
    .bind(conta)
    .bind(categoria)
    .fetch_optional(&mut **tx)
    .await?;
    Ok(r.is_some_and(|(b,)| b))
}

/// Valor absoluto de um texto numérico, sem passar por float.
fn abs_texto(v: &str) -> String {
    v.strip_prefix('-').unwrap_or(v).to_string()
}

async fn vincular_pagamento(
    State(st): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
    ValidJson(b): ValidJson<VincularBody>,
) -> AppResult<(StatusCode, Json<Value>)> {
    let cartao = uuid_ou_500(&id)?;
    let uid = user.loginhub_id;
    let mut tx = st.db.begin().await?;

    let tipo_cartao: Option<(String,)> =
        sqlx::query_as("select type::text from money_accounts where id = $1 and loginhub_id = $2")
            .bind(cartao)
            .bind(uid)
            .fetch_optional(&mut *tx)
            .await?;
    let Some((tipo_cartao,)) = tipo_cartao else {
        return Err(http(404, "card_not_found"));
    };
    if tipo_cartao != "credit_card" {
        return Err(http(422, "account_is_not_a_credit_card"));
    }
    let origem = sqlx::query_as::<_, Origem>(
        "select id, type::text as kind, amount::text as amount, description, occurred_at, status::text as status, category_id,
           account_id, subscription_id, invoice_card_id
         from money_transactions where id = $1 and loginhub_id = $2",
    )
    .bind(b.transaction_id)
    .bind(uid)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| http(404, "transaction_not_found"))?;
    if origem.invoice_card_id.is_some() {
        return Err(http(409, "transaction_already_linked"));
    }
    if origem.subscription_id.is_some() {
        return Err(http(409, "transaction_linked_to_subscription"));
    }
    if origem.kind != "expense" {
        return Err(http(422, "transaction_must_be_an_expense"));
    }
    // Despesa já na conta do cartão é compra (ou FATURA que quitou sozinha): vincular contaria em dobro.
    if origem.account_id == Some(cartao) {
        return Err(http(422, "transaction_belongs_to_the_card"));
    }

    // 1. Marca o lançamento existente e o liquida se ainda estava pendente.
    let vinculado: (Uuid, Option<Uuid>) = sqlx::query_as(
        "update money_transactions set invoice_card_id = $3, status = 'paid', updated_at = now()
         where id = $1 and loginhub_id = $2 returning id, invoice_card_id",
    )
    .bind(origem.id)
    .bind(uid)
    .bind(cartao)
    .fetch_one(&mut *tx)
    .await?;
    if let (true, Some(conta)) = (origem.status == "pending", origem.account_id) {
        let fatura = eh_pagamento_fatura(&mut tx, conta, origem.category_id).await?;
        let delta = if fatura {
            abs_texto(&origem.amount)
        } else {
            origem.amount.clone()
        };
        apply_balance_delta(&mut *tx, uid, conta, &delta).await?;
    }

    // 2. Contrapartida (receita) no cartão: a dívida cai e o pagamento aparece no extrato dele.
    let descricao = corta16(
        &format!("Pagamento de Fatura · {}", origem.description),
        255,
    );
    let valor = abs_texto(&origem.amount);
    let (cc_id, cc_valor): (Uuid, String) = sqlx::query_as(
        "insert into money_transactions (loginhub_id, description, amount, type, status, occurred_at, category_id, account_id, invoice_card_id)
         values ($1, $2, $3::text::numeric, 'income', 'paid', $4, $5, $6, $6) returning id, amount::text",
    )
    .bind(uid)
    .bind(descricao)
    .bind(to_fixed2(valor.parse::<f64>().unwrap_or(0.0)))
    .bind(origem.occurred_at)
    .bind(origem.category_id)
    .bind(cartao)
    .fetch_one(&mut *tx)
    .await?;
    apply_balance_delta(&mut *tx, uid, cartao, &cc_valor).await?;
    tx.commit().await?;
    Ok((
        StatusCode::CREATED,
        Json(
            json!({ "linked": { "id": vinculado.0, "invoiceCardId": vinculado.1 }, "ccTx": { "id": cc_id, "amount": cc_valor } }),
        ),
    ))
}
