//! Porta de `routes/calendar.ts`: lançamentos e empréstimos do período como itens de calendário (JSON).
use axum::{
    extract::{FromRequestParts, State},
    http::request::Parts,
    routing::get,
    Json, Router,
};
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use sqlx::FromRow;
use uuid::Uuid;

use crate::{
    money::auth::{auth_or_consumer, AuthUser},
    money::error::{AppError, AppResult},
    money::services::datas::parse_js_date,
    money::validate::ValidQuery,
    state::AppState,
};

pub fn router() -> Router<AppState> {
    Router::new().route("/", get(listar))
}

/// `authOrConsumer('calendar.read')`.
struct LeitorCalendario(AuthUser);

impl FromRequestParts<AppState> for LeitorCalendario {
    type Rejection = AppError;
    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        auth_or_consumer(parts, state, &["calendar.read"])
            .await
            .map(Self)
    }
}

#[derive(Deserialize)]
struct Periodo {
    start: Option<String>,
    end: Option<String>,
}

#[derive(FromRow)]
struct Lanc {
    id: Uuid,
    description: String,
    occurred_at: DateTime<Utc>,
    amount: String,
    #[sqlx(rename = "type")]
    tipo: String,
    status: String,
    category_name: Option<String>,
    category_color: Option<String>,
    has_receipt: bool,
}

#[derive(FromRow)]
struct Emp {
    id: Uuid,
    description: String,
    date: DateTime<Utc>,
    valor: String,
    #[sqlx(rename = "type")]
    tipo: String,
    status: String,
    has_receipt: bool,
    has_payment_receipt: bool,
}

fn iso(d: &DateTime<Utc>) -> String {
    d.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()
}

/// `Number(texto)` como número JSON (inteiro quando não há fração).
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

/// `new Date(texto)` — data inválida estoura no driver (500), como no Node.
fn data_ou_500(s: &str) -> AppResult<DateTime<Utc>> {
    parse_js_date(s).ok_or_else(|| AppError::Internal(anyhow::anyhow!("Invalid Date: {s}")))
}

async fn listar(
    State(st): State<AppState>,
    LeitorCalendario(user): LeitorCalendario,
    ValidQuery(q): ValidQuery<Periodo>,
) -> AppResult<Json<Vec<Value>>> {
    let (Some(start), Some(end)) = (
        q.start.filter(|s| !s.is_empty()),
        q.end.filter(|s| !s.is_empty()),
    ) else {
        return Err(AppError::bad_request(
            "Missing start or end query parameters",
        ));
    };
    Ok(Json(itens_periodo(&st, user.loginhub_id, &start, &end).await?))
}

/// Itens do calendário do período (lançamentos e empréstimos); também usado pela camada
/// do calendário do TodoAPP (`/integrations/moneyapp/calendar`).
pub async fn itens_periodo(
    st: &AppState,
    loginhub_id: i32,
    start: &str,
    end: &str,
) -> AppResult<Vec<Value>> {
    let (inicio, fim) = (data_ou_500(start)?, data_ou_500(end)?);

    let lancs = sqlx::query_as::<_, Lanc>(
        "select t.id, t.description, t.occurred_at, t.amount::text as amount, t.type::text as type, t.status::text as status,
                c.name as category_name, c.color as category_color, (t.receipt_base64 is not null and t.receipt_base64 <> '') as has_receipt
         from money_transactions t join money_categories c on c.id = t.category_id
         where t.loginhub_id = $1 and t.occurred_at >= $2 and t.occurred_at <= $3",
    )
    .bind(loginhub_id)
    .bind(inicio)
    .bind(fim)
    .fetch_all(&st.db)
    .await?;
    let emprestimos = sqlx::query_as::<_, Emp>(
        "select id, description, date, coalesce(expected_amount, amount)::text as valor, type::text as type, status::text as status,
                (receipt_base64 is not null and receipt_base64 <> '') as has_receipt,
                (payment_receipt_base64 is not null and payment_receipt_base64 <> '') as has_payment_receipt
         from money_loans where loginhub_id = $1 and date >= $2 and date <= $3",
    )
    .bind(loginhub_id)
    .bind(inicio)
    .bind(fim)
    .fetch_all(&st.db)
    .await?;

    let mut itens: Vec<Value> = Vec::with_capacity(lancs.len() + emprestimos.len());
    for t in &lancs {
        let padrao = if t.tipo == "expense" {
            "#ef4444"
        } else {
            "#22c55e"
        };
        let cor = t
            .category_color
            .as_deref()
            .filter(|c| !c.is_empty())
            .unwrap_or(padrao);
        let mut m = Map::new();
        m.insert("id".into(), json!(format!("tx-{}", t.id)));
        m.insert("title".into(), json!(t.description));
        m.insert("date".into(), json!(iso(&t.occurred_at)));
        m.insert("amount".into(), numero(&t.amount));
        m.insert("type".into(), json!(t.tipo));
        m.insert("status".into(), json!(t.status));
        m.insert("category".into(), json!(t.category_name));
        m.insert("color".into(), json!(cor));
        m.insert("hasReceipt".into(), json!(t.has_receipt));
        itens.push(Value::Object(m));
    }
    for l in &emprestimos {
        let dado = l.tipo == "given";
        itens.push(json!({
            "id": format!("loan-{}", l.id),
            "title": l.description,
            "date": iso(&l.date),
            "amount": numero(&l.valor),
            "type": if dado { "expense" } else { "income" },
            "status": l.status,
            "category": "Empréstimos",
            "color": if dado { "#3b82f6" } else { "#eab308" },
            "hasReceipt": l.has_receipt,
            "hasPaymentReceipt": l.has_payment_receipt,
        }));
    }
    Ok(itens)
}
