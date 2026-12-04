//! Porta de `packages/services/src/investments.ts` (consultas, rendimento simulado e saldo da conta ligada).
//! O dia é o dia LOCAL do processo (como o `setHours(0,0,0,0)` do Node), então o TZ do container vale.
use chrono::{DateTime, Local, NaiveDate, TimeZone, Utc};
use serde::Serialize;
use serde_json::{json, Value};
use sqlx::{FromRow, PgPool};
use uuid::Uuid;

use crate::money::util::fixed2;

pub const COLS: &str = "id, loginhub_id, account_id, name, type::text as type, quantity::text as quantity, buy_price::text as buy_price, \
current_price::text as current_price, buy_date, goal_amount::text as goal_amount, yield_rate::text as yield_rate, yield_index, notes, created_at, updated_at";

#[derive(Serialize, FromRow, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Investimento {
    pub id: Uuid,
    pub loginhub_id: i32,
    pub account_id: Option<Uuid>,
    pub name: String,
    pub r#type: String,
    pub quantity: String,
    pub buy_price: String,
    pub current_price: String,
    #[serde(serialize_with = "crate::money::util::ts")]
    pub buy_date: DateTime<Utc>,
    pub goal_amount: Option<String>,
    pub yield_rate: Option<String>,
    pub yield_index: Option<String>,
    pub notes: Option<String>,
    #[serde(serialize_with = "crate::money::util::ts")]
    pub created_at: DateTime<Utc>,
    #[serde(serialize_with = "crate::money::util::ts")]
    pub updated_at: DateTime<Utc>,
}

#[derive(Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
struct Conta {
    id: Uuid,
    name: String,
    r#type: String,
    bank_code: Option<String>,
    custom_icon_url: Option<String>,
    #[serde(serialize_with = "num_ser")]
    current_balance: f64,
    #[serde(serialize_with = "crate::money::util::ts")]
    created_at: DateTime<Utc>,
    #[serde(serialize_with = "num_ser_opt")]
    credit_limit: Option<f64>,
    #[serde(serialize_with = "num_ser_opt")]
    closing_day: Option<f64>,
    #[serde(serialize_with = "num_ser_opt")]
    due_day: Option<f64>,
    freeze_balance: bool,
    loginhub_id: i32,
    empresa_id: Option<Uuid>,
}

#[derive(FromRow)]
struct Mov {
    investment_id: Option<Uuid>,
    kind: String,
    amount: String,
    occurred_at: DateTime<Utc>,
}

/// Número JSON como o `JSON.stringify` do JS: inteiros sem `.0`, NaN/Infinity viram `null`.
pub fn num(n: f64) -> Value {
    if n.is_finite() && n.fract() == 0.0 && n.abs() < 1e15 {
        json!(n as i64)
    } else {
        serde_json::Number::from_f64(n)
            .map(Value::Number)
            .unwrap_or(Value::Null)
    }
}

/// Os `numeric` da relação `account` saem como número JSON (o Drizzle os lê via `json_agg`).
fn num_ser<S: serde::Serializer>(n: &f64, s: S) -> Result<S::Ok, S::Error> {
    if n.is_nan() {
        return s.serialize_str("NaN"); // `to_json` do Postgres escreve numeric NaN como texto
    }
    serde::Serialize::serialize(&num(*n), s)
}

fn num_ser_opt<S: serde::Serializer>(n: &Option<f64>, s: S) -> Result<S::Ok, S::Error> {
    serde::Serialize::serialize(&n.map(num), s)
}

/// `parseFloat` do JS para o que o Postgres devolve (texto numérico).
pub fn pf(s: &str) -> f64 {
    s.trim().parse().unwrap_or(f64::NAN)
}

fn dia_local(d: DateTime<Utc>) -> NaiveDate {
    d.with_timezone(&Local).date_naive()
}

/// `currentDate.toISOString()` da meia-noite local do dia.
fn meia_noite_iso(d: NaiveDate) -> String {
    let naive = d.and_hms_opt(0, 0, 0).unwrap_or_default();
    let utc = Local
        .from_local_datetime(&naive)
        .earliest()
        .map(|l| l.with_timezone(&Utc))
        .unwrap_or_else(|| Utc.from_utc_datetime(&naive));
    utc.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()
}

/// Simula o saldo dia a dia da compra até hoje. Devolve (dia, saldo) de cada dia.
fn simular(inv: &Investimento, movs: &[&Mov]) -> Vec<(NaiveDate, f64)> {
    let taxa = pf(inv.yield_rate.as_deref().unwrap_or("100"));
    let diaria = 0.0004 * (taxa / 100.0);
    let inicio = dia_local(inv.buy_date);
    let hoje = Local::now().date_naive();
    let mut saldo = 0.0_f64;
    let mut saida = Vec::new();
    let mut dia = inicio;
    while dia <= hoje {
        for m in movs.iter().filter(|m| dia_local(m.occurred_at) == dia) {
            match m.kind.as_str() {
                "expense" => saldo += pf(&m.amount),
                "income" => saldo -= pf(&m.amount),
                _ => {}
            }
        }
        if dia == inicio && movs.is_empty() {
            saldo = pf(&inv.quantity) * pf(&inv.buy_price);
        }
        if saldo > 0.0 {
            saldo += saldo * diaria;
        }
        saida.push((dia, saldo));
        let Some(prox) = dia.succ_opt() else { break };
        dia = prox;
    }
    saida
}

fn saldo_final(inv: &Investimento, movs: &[&Mov]) -> f64 {
    simular(inv, movs).last().map(|(_, s)| *s).unwrap_or(0.0)
}

/// `getByUserId` sem a relação `account`: renda fixa ganha o `currentPrice` simulado.
pub async fn listar_base(db: &PgPool, uid: i32) -> sqlx::Result<Vec<Investimento>> {
    let mut rows: Vec<Investimento> = sqlx::query_as(
        &(format!(
            "select {COLS} from money_investments where loginhub_id = $1 order by buy_date desc"
        )),
    )
    .bind(uid)
    .fetch_all(db)
    .await?;
    let ids: Vec<Uuid> = rows
        .iter()
        .filter(|r| r.r#type == "fixed_income")
        .map(|r| r.id)
        .collect();
    if ids.is_empty() {
        return Ok(rows);
    }
    let movs: Vec<Mov> = sqlx::query_as(
        "select investment_id, type::text as kind, amount::text as amount, occurred_at from money_transactions
         where loginhub_id = $1 and investment_id = any($2)",
    )
    .bind(uid)
    .bind(&ids)
    .fetch_all(db)
    .await?;
    for inv in rows.iter_mut().filter(|r| r.r#type == "fixed_income") {
        let dele: Vec<&Mov> = movs
            .iter()
            .filter(|m| m.investment_id == Some(inv.id))
            .collect();
        inv.current_price = fixed2(saldo_final(inv, &dele));
    }
    Ok(rows)
}

/// `getByUserId` completo: cada item com a conta ligada (`account`, ou null).
pub async fn listar(db: &PgPool, uid: i32) -> sqlx::Result<Vec<Value>> {
    let rows = listar_base(db, uid).await?;
    let ids: Vec<Uuid> = rows.iter().filter_map(|r| r.account_id).collect();
    let contas: Vec<Conta> = sqlx::query_as(
        "select id, name, type::text as type, bank_code, custom_icon_url, current_balance::float8 as current_balance, created_at,
                credit_limit::float8 as credit_limit, closing_day::float8 as closing_day, due_day::float8 as due_day,
                freeze_balance, loginhub_id, empresa_id from money_accounts where id = any($1)",
    )
    .bind(&ids)
    .fetch_all(db)
    .await?;
    Ok(rows
        .iter()
        .map(|r| {
            let conta = r
                .account_id
                .and_then(|a| contas.iter().find(|c| c.id == a))
                .and_then(|c| serde_json::to_value(c).ok());
            let mut v = serde_json::to_value(r).unwrap_or(Value::Null);
            if let Value::Object(o) = &mut v {
                o.insert("account".into(), conta.unwrap_or(Value::Null));
            }
            v
        })
        .collect())
}

pub async fn resumo(db: &PgPool, uid: i32) -> sqlx::Result<Value> {
    let todos = listar_base(db, uid).await?;
    let (mut investido, mut atual) = (0.0_f64, 0.0_f64);
    for i in &todos {
        let q = pf(&i.quantity);
        // `parseFloat(currentPrice || buyPrice)`: texto vazio cai no preço de compra.
        let cp = if i.current_price.is_empty() {
            &i.buy_price
        } else {
            &i.current_price
        };
        investido += q * pf(&i.buy_price);
        atual += q * pf(cp);
    }
    let lucro = atual - investido;
    let pct = if investido > 0.0 {
        (lucro / investido) * 100.0
    } else {
        0.0
    };
    Ok(json!({
        "totalInvested": num(investido), "currentTotal": num(atual), "profitLoss": num(lucro),
        "percentage": num(pct), "assetCount": todos.len(),
    }))
}

/// `syncAccountBalance`: o saldo da conta vira a soma dos investimentos ligados a ela.
pub async fn sincronizar_conta(db: &PgPool, uid: i32, conta: Uuid) -> sqlx::Result<()> {
    let todos = listar_base(db, uid).await?;
    let total: f64 = todos
        .iter()
        .filter(|i| i.account_id == Some(conta))
        .map(|i| {
            let cp = if i.current_price.is_empty() {
                &i.buy_price
            } else {
                &i.current_price
            };
            pf(&i.quantity) * pf(cp)
        })
        .sum();
    sqlx::query("update money_accounts set current_balance = $3::numeric where id = $1 and loginhub_id = $2")
        .bind(conta)
        .bind(uid)
        .bind(fixed2(total))
        .execute(db)
        .await?;
    Ok(())
}

/// `getPiggyBankChart`: `None` quando o investimento não existe (o Node lança e responde 500).
pub async fn grafico(db: &PgPool, uid: i32, id: Uuid) -> sqlx::Result<Option<Value>> {
    let inv: Option<Investimento> = sqlx::query_as(
        &(format!("select {COLS} from money_investments where id = $1 and loginhub_id = $2")),
    )
    .bind(id)
    .bind(uid)
    .fetch_optional(db)
    .await?;
    let Some(inv) = inv else { return Ok(None) };
    let movs: Vec<Mov> = sqlx::query_as(
        "select investment_id, type::text as kind, amount::text as amount, occurred_at from money_transactions
         where investment_id = $1 order by occurred_at asc",
    )
    .bind(id)
    .fetch_all(db)
    .await?;
    let refs: Vec<&Mov> = movs.iter().collect();
    let serie = simular(&inv, &refs);
    let arred = |n: f64| pf(&fixed2(n));
    let saldo = serie.last().map(|(_, s)| *s).unwrap_or(0.0);
    let pontos: Vec<Value> = serie
        .iter()
        .map(|(d, s)| json!({ "date": meia_noite_iso(*d), "value": num(arred(*s)) }))
        .collect();
    Ok(Some(json!({
        "chart": pontos,
        "currentBalance": num(arred(saldo)),
        "yieldTotal": num(arred(saldo - pf(&inv.quantity) * pf(&inv.buy_price))),
    })))
}

/// Categoria fixa de depósito/resgate (cria se não existir). Devolve o id.
async fn categoria_fixa(
    db: &PgPool,
    uid: i32,
    nome: &str,
    tipo: &str,
    cor: &str,
) -> sqlx::Result<Uuid> {
    let achada: Option<(Uuid,)> =
        sqlx::query_as("select id from money_categories where loginhub_id = $1 and name = $2 and type = $3::money_category_type")
            .bind(uid)
            .bind(nome)
            .bind(tipo)
            .fetch_optional(db)
            .await?;
    if let Some((id,)) = achada {
        return Ok(id);
    }
    let (id,): (Uuid,) = sqlx::query_as("insert into money_categories (loginhub_id, name, type, color) values ($1, $2, $3::money_category_type, $4) returning id")
        .bind(uid)
        .bind(nome)
        .bind(tipo)
        .bind(cor)
        .fetch_one(db)
        .await?;
    Ok(id)
}

/// `deposit` (`entrada = true`, despesa) / `withdraw` (receita). `valor` já é o `String(amount)` do JS.
pub async fn movimentar(
    db: &PgPool,
    uid: i32,
    id: &str,
    valor: &str,
    conta: Option<&str>,
    entrada: bool,
) -> sqlx::Result<()> {
    let (nome, tipo, cor, desc) = if entrada {
        ("Investimentos", "expense", "#3b82f6", "Depósito Cofrinho")
    } else {
        (
            "Resgate Investimento",
            "income",
            "#10b981",
            "Resgate Cofrinho",
        )
    };
    let cat = categoria_fixa(db, uid, nome, tipo, cor).await?;
    sqlx::query(
        "insert into money_transactions (loginhub_id, amount, type, description, occurred_at, category_id, account_id, investment_id)
         values ($1, $2::numeric, $3::money_transaction_type, $4, now(), $5, $6::uuid, $7::uuid)",
    )
    .bind(uid)
    .bind(valor)
    .bind(tipo)
    .bind(desc)
    .bind(cat)
    .bind(conta)
    .bind(id)
    .execute(db)
    .await?;
    let conta_inv: Option<(Option<Uuid>,)> = sqlx::query_as(
        "select account_id from money_investments where id = $1::uuid and loginhub_id = $2",
    )
    .bind(id)
    .bind(uid)
    .fetch_optional(db)
    .await?;
    if let Some((Some(a),)) = conta_inv {
        sincronizar_conta(db, uid, a).await?;
    }
    Ok(())
}
