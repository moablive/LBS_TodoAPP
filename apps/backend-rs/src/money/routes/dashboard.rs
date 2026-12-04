//! Porta de `routes/dashboard.ts`: ranking de categorias, evolução por categoria, resumo (KPIs) e
//! evolução do gasto. Toda a agregação é feita no SQL; os números saem como no JS (inteiro sem ".0").
use axum::{extract::State, routing::get, Json, Router};
use chrono::{DateTime, Datelike, Months, NaiveDate, TimeZone, Utc};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::FromRow;
use std::collections::HashMap;

use crate::{
    money::auth::AuthUser,
    money::error::{AppError, AppResult},
    money::util::is_month_string,
    money::validate::ValidQuery,
    state::AppState,
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/categories/ranking", get(ranking))
        .route("/categories/evolution", get(evolucao_categorias))
        .route("/summary", get(resumo))
        .route("/spending-evolution", get(evolucao_gasto))
}

/// Número JSON como o `JSON.stringify` do JS: inteiros sem casa decimal (100, não 100.0).
fn num(n: f64) -> Value {
    if n.is_finite() && n.fract() == 0.0 && n.abs() < 9e15 {
        Value::from(n as i64)
    } else {
        serde_json::Number::from_f64(n)
            .map(Value::Number)
            .unwrap_or(Value::Null)
    }
}

fn nums(v: &[f64]) -> Vec<Value> {
    v.iter().map(|n| num(*n)).collect()
}

/// `parseMonthStart`: o mês pedido (já validado) ou o mês corrente em UTC.
fn mes_inicio(m: Option<&str>) -> DateTime<Utc> {
    let hoje = Utc::now();
    let (y, mo) = m
        .and_then(|s| s.split_once('-'))
        .and_then(|(y, mo)| Some((y.parse::<i32>().ok()?, mo.parse::<u32>().ok()?)))
        .unwrap_or((hoje.year(), hoje.month()));
    let d = NaiveDate::from_ymd_opt(y, mo, 1).unwrap_or_default();
    Utc.from_utc_datetime(&d.and_hms_opt(0, 0, 0).unwrap_or_default())
}

fn soma_meses(d: DateTime<Utc>, delta: i32) -> DateTime<Utc> {
    let r = if delta >= 0 {
        d.checked_add_months(Months::new(delta as u32))
    } else {
        d.checked_sub_months(Months::new(delta.unsigned_abs()))
    };
    r.unwrap_or(d)
}

fn formata_mes(d: DateTime<Utc>) -> String {
    d.format("%Y-%m").to_string()
}

fn dias_no_mes(inicio: DateTime<Utc>) -> usize {
    (soma_meses(inicio, 1) - inicio).num_days() as usize
}

fn valida_mes(m: &Option<String>) -> AppResult<()> {
    if m.as_deref().is_some_and(|m| !is_month_string(m)) {
        return Err(AppError::validation("Expected YYYY-MM"));
    }
    Ok(())
}

/// `type` do zod: 'expense' (padrão) ou 'income'.
fn valida_tipo(t: &Option<String>) -> AppResult<&'static str> {
    match t.as_deref() {
        None | Some("expense") => Ok("expense"),
        Some("income") => Ok("income"),
        Some(_) => Err(AppError::validation("Invalid enum value")),
    }
}

// ---------------------------------------------------------------- ranking
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RankingQuery {
    month: Option<String>,
    #[serde(rename = "type")]
    kind: Option<String>,
    include_zero: Option<String>,
    limit: Option<String>,
}

#[derive(FromRow)]
struct LinhaRanking {
    id: uuid::Uuid,
    name: String,
    color: Option<String>,
    atual: f64,
    anterior: f64,
}

async fn ranking(
    State(st): State<AppState>,
    user: AuthUser,
    ValidQuery(q): ValidQuery<RankingQuery>,
) -> AppResult<Json<Value>> {
    valida_mes(&q.month)?;
    let tipo = valida_tipo(&q.kind)?;
    // `z.coerce.boolean()`: qualquer texto não vazio vira true (inclusive "false").
    let incluir_zero = q.include_zero.as_deref().is_some_and(|s| !s.is_empty());
    let limite = match q.limit.as_deref() {
        None => None,
        Some(s) => match s.trim().parse::<f64>() {
            Ok(n) if n.fract() == 0.0 && (1.0..=50.0).contains(&n) => Some(n as usize),
            _ => return Err(AppError::validation("limit inválido")),
        },
    };
    let inicio = mes_inicio(q.month.as_deref());
    let (proximo, anterior) = (soma_meses(inicio, 1), soma_meses(inicio, -1));

    let rows = sqlx::query_as::<_, LinhaRanking>(
        "select id, name, color, current_total::float8 as atual, previous_total::float8 as anterior from (select c.id, c.name, c.color,
           coalesce(sum(case when t.occurred_at >= $3 and t.occurred_at < $4 then abs(t.amount) end), 0) as current_total,
           coalesce(sum(case when t.occurred_at >= $2 and t.occurred_at < $3 then abs(t.amount) end), 0) as previous_total
         from money_categories c
         left join money_transactions t on t.category_id = c.id and t.loginhub_id = $1 and t.type::text = $5
           and t.occurred_at >= $2 and t.occurred_at < $4
         where c.loginhub_id = $1 and c.type::text = $5
         group by c.id
         order by current_total desc) r",
    )
    .bind(user.loginhub_id)
    .bind(anterior)
    .bind(inicio)
    .bind(proximo)
    .bind(tipo)
    .fetch_all(&st.db)
    .await?;

    let total_atual: f64 = rows.iter().map(|r| r.atual).sum();
    let total_anterior: f64 = rows.iter().map(|r| r.anterior).sum();
    let mut itens: Vec<(f64, Value)> = rows
        .iter()
        .map(|r| {
            let variacao = if r.anterior == 0.0 {
                if r.atual == 0.0 { num(0.0) } else { Value::Null }
            } else {
                num(((r.atual - r.anterior) / r.anterior) * 100.0)
            };
            let share = if total_atual == 0.0 { 0.0 } else { (r.atual / total_atual) * 100.0 };
            (
                r.atual,
                json!({ "categoryId": r.id, "name": r.name, "color": r.color, "current": num(r.atual), "previous": num(r.anterior), "share": num(share), "variationPct": variacao }),
            )
        })
        .collect();
    if !incluir_zero {
        itens.retain(|(atual, _)| *atual > 0.0);
    }
    if let Some(l) = limite {
        itens.truncate(l);
    }
    let ranking: Vec<Value> = itens.into_iter().map(|(_, v)| v).collect();
    Ok(Json(
        json!({ "month": formata_mes(inicio), "type": tipo, "totalCurrent": num(total_atual), "totalPrevious": num(total_anterior), "ranking": ranking }),
    ))
}

// ---------------------------------------------------------------- evolução por categoria
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EvolucaoQuery {
    month: Option<String>,
    #[serde(rename = "type")]
    kind: Option<String>,
}

#[derive(FromRow)]
struct LinhaDia {
    category_id: uuid::Uuid,
    name: Option<String>,
    color: Option<String>,
    dia: i32,
    total: f64,
}

struct CatTotal {
    name: String,
    color: Option<String>,
    total: f64,
}

/// Acumula uma série diária (índice 1..=dias) como o gráfico de linha espera.
fn acumulado(diario: &[f64], dias: usize) -> Vec<f64> {
    let mut acc = 0.0;
    (1..=dias)
        .map(|d| {
            acc += diario.get(d).copied().unwrap_or(0.0);
            acc
        })
        .collect()
}

async fn evolucao_categorias(
    State(st): State<AppState>,
    user: AuthUser,
    ValidQuery(q): ValidQuery<EvolucaoQuery>,
) -> AppResult<Json<Value>> {
    valida_mes(&q.month)?;
    let tipo = valida_tipo(&q.kind)?;
    let inicio = mes_inicio(q.month.as_deref());
    let proximo = soma_meses(inicio, 1);
    let dias = dias_no_mes(inicio);

    let rows = sqlx::query_as::<_, LinhaDia>(
        "select t.category_id, c.name, c.color,
           extract(day from t.occurred_at at time zone 'utc')::int as dia,
           sum(abs(t.amount))::float8 as total
         from money_transactions t left join money_categories c on c.id = t.category_id
         where t.loginhub_id = $1 and t.type::text = $2 and t.occurred_at >= $3 and t.occurred_at < $4
         group by t.category_id, c.name, c.color, 4",
    )
    .bind(user.loginhub_id)
    .bind(tipo)
    .bind(inicio)
    .bind(proximo)
    .fetch_all(&st.db)
    .await?;

    // Totais por categoria na ordem em que aparecem (como o Map do JS), depois as 5 maiores.
    let mut ordem: Vec<uuid::Uuid> = vec![];
    let mut totais: HashMap<uuid::Uuid, CatTotal> = HashMap::new();
    for r in &rows {
        let e = totais.entry(r.category_id).or_insert_with(|| {
            ordem.push(r.category_id);
            CatTotal {
                name: r
                    .name
                    .clone()
                    .filter(|n| !n.is_empty())
                    .unwrap_or_else(|| "Outros".into()),
                color: r.color.clone(),
                total: 0.0,
            }
        });
        e.total += r.total;
    }
    let mut ordenadas: Vec<uuid::Uuid> = ordem;
    ordenadas.sort_by(|a, b| {
        totais[b]
            .total
            .partial_cmp(&totais[a].total)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let top: Vec<uuid::Uuid> = ordenadas.into_iter().take(5).collect();

    let mut diario: HashMap<uuid::Uuid, Vec<f64>> =
        top.iter().map(|id| (*id, vec![0.0; dias + 1])).collect();
    let mut outros = vec![0.0; dias + 1];
    for r in &rows {
        let dia = r.dia as usize;
        if r.dia >= 1 && dia <= dias {
            match diario.get_mut(&r.category_id) {
                Some(v) => v[dia] += r.total,
                None => outros[dia] += r.total,
            }
        }
    }
    let mut datasets: Vec<Value> = top
        .iter()
        .map(|id| {
            let c = &totais[id];
            let cor = c
                .color
                .clone()
                .filter(|x| !x.is_empty())
                .unwrap_or_else(|| "#6366f1".into());
            json!({ "label": c.name, "color": cor, "data": nums(&acumulado(&diario[id], dias)) })
        })
        .collect();
    if outros.iter().sum::<f64>() > 0.0 {
        datasets.push(json!({ "label": "Outros", "color": "#6b7280", "data": nums(&acumulado(&outros, dias)) }));
    }
    let labels: Vec<String> = (1..=dias).map(|d| d.to_string()).collect();
    Ok(Json(
        json!({ "month": formata_mes(inicio), "type": tipo, "labels": labels, "datasets": datasets }),
    ))
}

// ---------------------------------------------------------------- resumo (KPIs)
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MesQuery {
    month: Option<String>,
}

async fn resumo(
    State(st): State<AppState>,
    user: AuthUser,
    ValidQuery(q): ValidQuery<MesQuery>,
) -> AppResult<Json<Value>> {
    valida_mes(&q.month)?;
    let inicio = mes_inicio(q.month.as_deref());
    let proximo = soma_meses(inicio, 1);

    let (receita, despesa): (f64, f64) = sqlx::query_as(
        "select coalesce(sum(case when type::text = 'income' then amount end), 0)::float8,
                coalesce(sum(case when type::text = 'expense' then abs(amount) end), 0)::float8
         from money_transactions where loginhub_id = $1 and occurred_at >= $2 and occurred_at < $3",
    )
    .bind(user.loginhub_id)
    .bind(inicio)
    .bind(proximo)
    .fetch_one(&st.db)
    .await?;
    let (saldo, cartao): (f64, f64) = sqlx::query_as(
        "select coalesce(sum(case when freeze_balance = false and type::text != 'credit_card' then current_balance else 0 end), 0)::float8,
                coalesce(sum(case when freeze_balance = false and type::text = 'credit_card' then abs(current_balance) else 0 end), 0)::float8
         from money_accounts where loginhub_id = $1",
    )
    .bind(user.loginhub_id)
    .fetch_one(&st.db)
    .await?;

    // Saldo inicial = saldo final menos o movimento líquido do mês (aproximação do Node).
    let abertura = saldo - (receita - despesa);
    let economia = if receita > 0.0 {
        ((receita - despesa) / receita) * 100.0
    } else {
        0.0
    };
    Ok(Json(json!({
        "month": formata_mes(inicio), "openingBalance": num(abertura), "income": num(receita), "expense": num(despesa),
        "savingsPct": num(economia), "closingBalance": num(saldo), "creditCardBalance": num(cartao),
    })))
}

// ---------------------------------------------------------------- evolução do gasto
#[derive(FromRow)]
struct LinhaPeriodo {
    atual: bool,
    dia: i32,
    total: f64,
}

async fn evolucao_gasto(
    State(st): State<AppState>,
    user: AuthUser,
    ValidQuery(q): ValidQuery<MesQuery>,
) -> AppResult<Json<Value>> {
    valida_mes(&q.month)?;
    let inicio = mes_inicio(q.month.as_deref());
    let (proximo, anterior) = (soma_meses(inicio, 1), soma_meses(inicio, -1));
    let dias = dias_no_mes(inicio);

    let rows = sqlx::query_as::<_, LinhaPeriodo>(
        "select (t.occurred_at >= $2 and t.occurred_at < $3) as atual,
           extract(day from t.occurred_at at time zone 'utc')::int as dia,
           sum(abs(t.amount))::float8 as total
         from money_transactions t
         where t.loginhub_id = $1 and t.type::text = 'expense' and t.occurred_at >= $4 and t.occurred_at < $3
         group by 1, 2",
    )
    .bind(user.loginhub_id)
    .bind(inicio)
    .bind(proximo)
    .bind(anterior)
    .fetch_all(&st.db)
    .await?;

    let (mut d_atual, mut d_ant) = (vec![0.0; dias + 1], vec![0.0; dias + 1]);
    for r in &rows {
        let alvo = if r.atual { &mut d_atual } else { &mut d_ant };
        if r.dia >= 1 && (r.dia as usize) < alvo.len() {
            alvo[r.dia as usize] = r.total;
        }
    }
    let (c_atual, c_ant) = (acumulado(&d_atual, dias), acumulado(&d_ant, dias));
    let serie: Vec<Value> = (0..dias)
        .map(|i| json!({ "day": i + 1, "current": num(c_atual[i]), "previous": num(c_ant[i]) }))
        .collect();
    Ok(Json(json!({
        "month": formata_mes(inicio),
        "totalCurrent": num(c_atual.last().copied().unwrap_or(0.0)),
        "totalPrevious": num(c_ant.last().copied().unwrap_or(0.0)),
        "series": serie,
    })))
}
