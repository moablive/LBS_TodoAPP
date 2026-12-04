//! Porta de `routes/subscriptions.ts`: assinaturas recorrentes (resumo, criar, editar, apagar).
use axum::{
    extract::{Path, State},
    http::StatusCode,
    routing::{get, put},
    Json, Router,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Deserializer};
use serde_json::{json, Value};
use sqlx::FromRow;
use uuid::Uuid;

use crate::{
    money::auth::AuthUser,
    money::error::{AppError, AppResult},
    money::services::datas::js_num_str,
    money::validate::ValidJson,
    state::AppState,
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/summary", get(resumo))
        .route("/", axum::routing::post(criar))
        .route("/{id}", put(atualizar).delete(remover))
}

const COLS: &str = "id, loginhub_id, description, amount::text as amount, type::text as type, category_id, account_id, \
    status::text as status, billing_day::text as billing_day, created_at, updated_at";

#[derive(FromRow)]
struct Sub {
    id: Uuid,
    loginhub_id: i32,
    description: String,
    amount: String,
    #[sqlx(rename = "type")]
    tipo: String,
    category_id: Uuid,
    account_id: Option<Uuid>,
    status: String,
    billing_day: Option<String>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

fn iso(d: &DateTime<Utc>) -> String {
    d.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()
}

/// `Number(texto)` como número JSON (inteiro quando não há fração).
fn numero_f(n: f64) -> Value {
    if n.fract() == 0.0 && n.abs() < 1e15 {
        json!(n as i64)
    } else {
        serde_json::Number::from_f64(n)
            .map(Value::Number)
            .unwrap_or(Value::Null)
    }
}

fn numero(s: &str) -> Value {
    numero_f(s.parse::<f64>().unwrap_or(f64::NAN))
}

/// `r.billingDay ? Number(..) : null`.
fn dia(s: &Option<String>) -> Value {
    s.as_deref()
        .filter(|s| !s.is_empty())
        .map(numero)
        .unwrap_or(Value::Null)
}

fn sub_json(s: &Sub) -> Value {
    json!({
        "id": s.id, "loginhubId": s.loginhub_id, "description": s.description, "amount": numero(&s.amount),
        "type": s.tipo, "categoryId": s.category_id, "accountId": s.account_id, "status": s.status,
        "billingDay": dia(&s.billing_day), "createdAt": iso(&s.created_at), "updatedAt": iso(&s.updated_at),
    })
}

fn nao_encontrada() -> AppError {
    AppError::Json(
        StatusCode::NOT_FOUND,
        json!({ "message": "Subscription not found" }),
    )
}

/// Id de rota que o Postgres recusaria (uuid inválido) vira 500, como no Express.
fn id_da_rota(s: &str) -> AppResult<Uuid> {
    Uuid::parse_str(s).map_err(|e| AppError::Internal(e.into()))
}

// ---------------------------------------------------------------- GET /summary

#[derive(FromRow)]
struct ItemResumo {
    id: Uuid,
    loginhub_id: i32,
    description: String,
    amount: String,
    #[sqlx(rename = "type")]
    tipo: String,
    category_id: Uuid,
    account_id: Option<Uuid>,
    status: String,
    billing_day: Option<String>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
    category_name: Option<String>,
    category_color: Option<String>,
    account_name: Option<String>,
    bank_code: Option<String>,
    custom_icon_url: Option<String>,
}

async fn resumo(State(st): State<AppState>, user: AuthUser) -> AppResult<Json<Value>> {
    let rows = sqlx::query_as::<_, ItemResumo>(
        "select s.id, s.loginhub_id, s.description, s.amount::text as amount, s.type::text as type, s.category_id,
                s.account_id, s.status::text as status, s.billing_day::text as billing_day, s.created_at, s.updated_at,
                c.name as category_name, c.color as category_color, a.name as account_name, a.bank_code, a.custom_icon_url
         from money_subscriptions s
         left join money_categories c on s.category_id = c.id
         left join money_accounts a on s.account_id = a.id
         where s.loginhub_id = $1 order by s.created_at desc",
    )
    .bind(user.loginhub_id)
    .fetch_all(&st.db)
    .await?;

    let valor = |r: &ItemResumo| r.amount.parse::<f64>().unwrap_or(0.0);
    let ativas: Vec<&ItemResumo> = rows.iter().filter(|r| r.status == "active").collect();
    let gasto_mensal = ativas
        .iter()
        .filter(|r| r.tipo == "expense" && r.account_id.is_some())
        .fold(0.0, |a, r| a + valor(r));
    let gasto_terceiros = ativas
        .iter()
        .filter(|r| r.tipo == "expense" && r.account_id.is_none())
        .fold(0.0, |a, r| a + valor(r));
    let media = if ativas.is_empty() {
        0.0
    } else {
        gasto_mensal / ativas.len() as f64
    };

    let items: Vec<Value> = rows
        .iter()
        .map(|r| {
            json!({
                "id": r.id, "loginhubId": r.loginhub_id, "description": r.description, "amount": numero(&r.amount),
                "type": r.tipo, "categoryId": r.category_id, "accountId": r.account_id, "status": r.status,
                "billingDay": dia(&r.billing_day), "createdAt": iso(&r.created_at), "updatedAt": iso(&r.updated_at),
                "categoryName": r.category_name, "categoryColor": r.category_color, "accountName": r.account_name,
                "bankCode": r.bank_code, "customIconUrl": r.custom_icon_url,
            })
        })
        .collect();

    Ok(Json(json!({
        "activeCount": ativas.len(),
        "totalCount": rows.len(),
        "gastoMensal": numero_f(gasto_mensal),
        "projecaoAnual": numero_f(gasto_mensal * 12.0),
        "gastoTerceiros": numero_f(gasto_terceiros),
        "mediaServico": numero_f(media),
        "items": items,
    })))
}

// ---------------------------------------------------------------- corpo (zod createSubscriptionSchema)

/// zod `.optional()` sem `.nullable()`: ausente pode, `null` não.
fn nao_nulo<'de, D, T>(d: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(d).map(Some)
}

/// `.nullable().optional()` com `.partial()`: ausente × null × valor.
fn dupla<'de, D, T>(d: D) -> Result<Option<Option<T>>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(d).map(Some)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CriarBody {
    description: String,
    amount: f64,
    #[serde(rename = "type")]
    tipo: String,
    category_id: Uuid,
    #[serde(default)]
    account_id: Option<Uuid>,
    #[serde(default, deserialize_with = "nao_nulo")]
    status: Option<String>,
    #[serde(default)]
    billing_day: Option<f64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AtualizarBody {
    #[serde(default, deserialize_with = "nao_nulo")]
    description: Option<String>,
    #[serde(default, deserialize_with = "nao_nulo")]
    amount: Option<f64>,
    #[serde(default, rename = "type", deserialize_with = "nao_nulo")]
    tipo: Option<String>,
    #[serde(default, deserialize_with = "nao_nulo")]
    category_id: Option<Uuid>,
    #[serde(default, deserialize_with = "dupla")]
    account_id: Option<Option<Uuid>>,
    #[serde(default, deserialize_with = "nao_nulo")]
    status: Option<String>,
    #[serde(default, deserialize_with = "dupla")]
    billing_day: Option<Option<f64>>,
}

fn valida(
    descricao: Option<&str>,
    amount: Option<f64>,
    tipo: Option<&str>,
    status: Option<&str>,
    dia: Option<f64>,
) -> AppResult<()> {
    if descricao.map(str::is_empty).unwrap_or(false) {
        return Err(AppError::validation("A descrição é obrigatória"));
    }
    if amount.map(|a| a <= 0.0).unwrap_or(false) {
        return Err(AppError::validation("O valor deve ser positivo"));
    }
    if tipo
        .map(|t| !matches!(t, "expense" | "income"))
        .unwrap_or(false)
    {
        return Err(AppError::validation("type inválido"));
    }
    if status
        .map(|s| !matches!(s, "active" | "inactive"))
        .unwrap_or(false)
    {
        return Err(AppError::validation("status inválido"));
    }
    if dia
        .map(|d| d.fract() != 0.0 || !(1.0..=31.0).contains(&d))
        .unwrap_or(false)
    {
        return Err(AppError::validation("billingDay inválido"));
    }
    Ok(())
}

async fn criar(
    State(st): State<AppState>,
    user: AuthUser,
    ValidJson(b): ValidJson<CriarBody>,
) -> AppResult<(StatusCode, Json<Value>)> {
    valida(
        Some(&b.description),
        Some(b.amount),
        Some(&b.tipo),
        b.status.as_deref(),
        b.billing_day,
    )?;
    let sql = format!(
        "insert into money_subscriptions (loginhub_id, description, amount, type, category_id, account_id, status, billing_day)
         values ($1, $2, $3::numeric, $4::money_transaction_type, $5, $6, $7::money_subscription_status, $8::numeric) returning {COLS}"
    );
    let s = sqlx::query_as::<_, Sub>(&(sql))
        .bind(user.loginhub_id)
        .bind(&b.description)
        .bind(js_num_str(b.amount))
        .bind(&b.tipo)
        .bind(b.category_id)
        .bind(b.account_id)
        .bind(b.status.as_deref().unwrap_or("active"))
        .bind(b.billing_day.map(js_num_str))
        .fetch_one(&st.db)
        .await?;
    Ok((StatusCode::CREATED, Json(sub_json(&s))))
}

async fn atualizar(
    State(st): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
    ValidJson(b): ValidJson<AtualizarBody>,
) -> AppResult<Json<Value>> {
    valida(
        b.description.as_deref(),
        b.amount,
        b.tipo.as_deref(),
        b.status.as_deref(),
        b.billing_day.flatten(),
    )?;
    let id = id_da_rota(&id)?;

    // billingDay null no Node vira `undefined` e o drizzle ignora o campo (não zera): replicado.
    let dia_novo = b.billing_day.flatten().map(js_num_str);
    let mut sets: Vec<String> = vec![];
    let mut add = |col: &str, cast: &str, presente: bool| {
        if presente {
            sets.push(format!("{col} = ${}{cast}", sets.len() + 3));
        }
    };
    add("description", "", b.description.is_some());
    add("amount", "::numeric", b.amount.is_some());
    add("type", "::money_transaction_type", b.tipo.is_some());
    add("category_id", "", b.category_id.is_some());
    add("account_id", "", b.account_id.is_some());
    add("status", "::money_subscription_status", b.status.is_some());
    add("billing_day", "::numeric", dia_novo.is_some());
    if sets.is_empty() {
        // drizzle: "No values to set" → 500
        return Err(AppError::Internal(anyhow::anyhow!("No values to set")));
    }
    let sql = format!(
        "update money_subscriptions set {} where id = $1 and loginhub_id = $2 returning {COLS}",
        sets.join(", ")
    );
    let mut q = sqlx::query_as::<_, Sub>(&(sql))
        .bind(id)
        .bind(user.loginhub_id);
    if let Some(v) = &b.description {
        q = q.bind(v.clone());
    }
    if let Some(v) = b.amount {
        q = q.bind(js_num_str(v));
    }
    if let Some(v) = &b.tipo {
        q = q.bind(v.clone());
    }
    if let Some(v) = b.category_id {
        q = q.bind(v);
    }
    if let Some(v) = b.account_id {
        q = q.bind(v);
    }
    if let Some(v) = &b.status {
        q = q.bind(v.clone());
    }
    if let Some(v) = dia_novo {
        q = q.bind(v);
    }
    let s = q.fetch_optional(&st.db).await?.ok_or_else(nao_encontrada)?;
    Ok(Json(sub_json(&s)))
}

async fn remover(
    State(st): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
) -> AppResult<StatusCode> {
    let id = id_da_rota(&id)?;
    let r = sqlx::query("delete from money_subscriptions where id = $1 and loginhub_id = $2")
        .bind(id)
        .bind(user.loginhub_id)
        .execute(&st.db)
        .await?;
    if r.rows_affected() == 0 {
        return Err(nao_encontrada());
    }
    Ok(StatusCode::NO_CONTENT)
}
