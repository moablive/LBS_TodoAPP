//! Porta de `routes/investments.ts`. Os erros seguem o Node: validação = 400 `Validation error` + `details`,
//! qualquer falha de banco = 500 `Internal server error` (não o `internal_error` do resto da API).
use axum::{
    body::Bytes,
    extract::{Path, State},
    http::StatusCode,
    routing::{get, post},
    Json, Router,
};
use chrono::{DateTime, Utc};
use serde_json::{json, Map, Value};
use sqlx::{PgPool, Postgres, QueryBuilder};
use uuid::Uuid;

use crate::{
    money::auth::AuthUser,
    money::error::{AppError, AppResult},
    money::services::{
        corpo::valor_ou_vazio,
        investments::{self as svc, Investimento, COLS},
    },
    state::AppState,
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/", get(listar).post(criar))
        .route("/summary", get(resumo))
        .route("/{id}", axum::routing::put(atualizar).delete(remover))
        .route("/{id}/chart", get(grafico))
        .route("/{id}/deposit", post(depositar))
        .route("/{id}/withdraw", post(resgatar))
}

fn e500<E: std::fmt::Display>(e: E) -> AppError {
    tracing::error!("investments: {e}");
    AppError::Json(
        StatusCode::INTERNAL_SERVER_ERROR,
        json!({ "error": "Internal server error" }),
    )
}

fn invalido(details: Vec<Value>) -> AppError {
    AppError::Json(
        StatusCode::BAD_REQUEST,
        json!({ "error": "Validation error", "details": details }),
    )
}

// ------------------------------------------------------------------ validação (zod investmentSchema)

#[derive(Default)]
struct Dados {
    name: Option<String>,
    tipo: Option<String>,
    account_id: Option<Option<Uuid>>,
    quantity: Option<String>,
    buy_price: Option<String>,
    current_price: Option<String>,
    buy_date: Option<DateTime<Utc>>,
    goal_amount: Option<Option<String>>,
    yield_rate: Option<Option<String>>,
    yield_index: Option<Option<String>>,
    notes: Option<Option<String>>,
}

struct Leitor<'a> {
    obj: &'a Map<String, Value>,
    issues: Vec<Value>,
}

impl Leitor<'_> {
    fn problema(&mut self, campo: &str, code: &str, msg: &str) {
        self.issues
            .push(json!({ "code": code, "path": [campo], "message": msg }));
    }

    /// Campo ausente: erro só se obrigatório.
    fn ausente(&mut self, campo: &str, obrigatorio: bool) {
        if obrigatorio {
            self.problema(campo, "invalid_type", "Required");
        }
    }

    fn texto(&mut self, campo: &str, obrigatorio: bool, min: usize, max: usize) -> Option<String> {
        match self.obj.get(campo) {
            None => {
                self.ausente(campo, obrigatorio);
                None
            }
            Some(Value::String(s)) => {
                let n = s.chars().count();
                if n < min {
                    self.problema(
                        campo,
                        "too_small",
                        &format!("String must contain at least {min} character(s)"),
                    );
                } else if n > max {
                    self.problema(
                        campo,
                        "too_big",
                        &format!("String must contain at most {max} character(s)"),
                    );
                } else {
                    return Some(s.clone());
                }
                None
            }
            Some(_) => {
                self.problema(campo, "invalid_type", "Expected string");
                None
            }
        }
    }

    /// `z.string().or(z.number()).transform(String)`.
    fn numerico(&mut self, campo: &str, obrigatorio: bool) -> Option<String> {
        match self.obj.get(campo) {
            None => {
                self.ausente(campo, obrigatorio);
                None
            }
            Some(Value::String(s)) => Some(s.clone()),
            Some(Value::Number(n)) => Some(js_numero(n)),
            Some(_) => {
                self.problema(campo, "invalid_union", "Invalid input");
                None
            }
        }
    }

    /// Versão `.nullable().optional()`: `Some(None)` = null explícito.
    fn nulavel<T>(
        &mut self,
        campo: &str,
        f: impl FnOnce(&mut Self) -> Option<T>,
    ) -> Option<Option<T>> {
        match self.obj.get(campo) {
            None => None,
            Some(Value::Null) => Some(None),
            Some(_) => f(self).map(Some),
        }
    }
}

/// `String(n)` do JS para o número do JSON.
fn js_numero(n: &serde_json::Number) -> String {
    match n.as_f64() {
        Some(f) if n.is_f64() && f.is_finite() && f.fract() == 0.0 && f.abs() < 1e21 => {
            format!("{f:.0}")
        }
        _ => n.to_string(),
    }
}

/// `z.string().datetime()`: ISO-8601 terminado em `Z`.
fn data_iso(s: &str) -> Option<DateTime<Utc>> {
    if !s.ends_with('Z') {
        return None;
    }
    DateTime::parse_from_rfc3339(s)
        .ok()
        .map(|d| d.with_timezone(&Utc))
}

fn ler(corpo: &Value, parcial: bool) -> Result<Dados, AppError> {
    let Some(obj) = corpo.as_object() else {
        return Err(invalido(vec![
            json!({ "code": "invalid_type", "path": [], "message": "Expected object" }),
        ]));
    };
    let obrig = !parcial;
    let mut l = Leitor {
        obj,
        issues: vec![],
    };
    let mut d = Dados {
        name: l.texto("name", obrig, 1, 120),
        ..Default::default()
    };

    d.tipo = match obj.get("type") {
        None => {
            l.ausente("type", obrig);
            None
        }
        Some(Value::String(s))
            if ["stock", "crypto", "fixed_income", "fund", "other"].contains(&s.as_str()) =>
        {
            Some(s.clone())
        }
        Some(_) => {
            l.problema("type", "invalid_enum_value", "Invalid enum value");
            None
        }
    };
    d.account_id = l.nulavel("accountId", |l| match obj.get("accountId") {
        Some(Value::String(s)) => Uuid::parse_str(s).ok().or_else(|| {
            l.problema("accountId", "invalid_string", "Invalid uuid");
            None
        }),
        _ => {
            l.problema("accountId", "invalid_type", "Expected string");
            None
        }
    });
    d.quantity = l.numerico("quantity", obrig);
    d.buy_price = l.numerico("buyPrice", obrig);
    d.current_price = l.numerico("currentPrice", false);
    d.buy_date = match obj.get("buyDate") {
        None => {
            l.ausente("buyDate", obrig);
            None
        }
        Some(Value::String(s)) => data_iso(s).or_else(|| {
            l.problema("buyDate", "invalid_string", "Invalid datetime");
            None
        }),
        Some(_) => {
            l.problema("buyDate", "invalid_union", "Invalid input");
            None
        }
    };
    d.goal_amount = l.nulavel("goalAmount", |l| l.numerico("goalAmount", false));
    d.yield_rate = l.nulavel("yieldRate", |l| l.numerico("yieldRate", false));
    d.yield_index = l.nulavel("yieldIndex", |l| l.texto("yieldIndex", false, 0, 32));
    d.notes = l.nulavel("notes", |l| l.texto("notes", false, 0, usize::MAX));
    // `currentPrice` não aceita null (`.optional()` apenas).
    if matches!(obj.get("currentPrice"), Some(Value::Null)) {
        l.problema("currentPrice", "invalid_union", "Invalid input");
    }
    if l.issues.is_empty() {
        Ok(d)
    } else {
        Err(invalido(l.issues))
    }
}

// ------------------------------------------------------------------ rotas

async fn listar(State(st): State<AppState>, user: AuthUser) -> AppResult<Json<Vec<Value>>> {
    Ok(Json(
        svc::listar(&st.db, user.loginhub_id).await.map_err(e500)?,
    ))
}

async fn resumo(State(st): State<AppState>, user: AuthUser) -> AppResult<Json<Value>> {
    Ok(Json(
        svc::resumo(&st.db, user.loginhub_id).await.map_err(e500)?,
    ))
}

async fn criar(
    State(st): State<AppState>,
    user: AuthUser,
    body: Bytes,
) -> AppResult<(StatusCode, Json<Investimento>)> {
    let d = ler(&valor_ou_vazio(&body)?, false)?;
    let uid = user.loginhub_id;
    // `data.currentPrice || data.buyPrice`: texto vazio também cai no preço de compra.
    let atual = d
        .current_price
        .clone()
        .filter(|s| !s.is_empty())
        .or_else(|| d.buy_price.clone());
    let inserido: Investimento = sqlx::query_as(&(format!(
        "insert into money_investments (loginhub_id, name, type, account_id, quantity, buy_price, current_price, buy_date,
                                  goal_amount, yield_rate, yield_index, notes)
         values ($1, $2, $3::money_investment_type, $4, $5::numeric, $6::numeric, $7::numeric, $8, $9::numeric, $10::numeric, $11, $12)
         returning {COLS}"
    )))
    .bind(uid)
    .bind(d.name)
    .bind(d.tipo)
    .bind(d.account_id.flatten())
    .bind(d.quantity)
    .bind(d.buy_price)
    .bind(atual)
    .bind(d.buy_date)
    .bind(d.goal_amount.flatten())
    .bind(d.yield_rate.flatten())
    .bind(d.yield_index.flatten())
    .bind(d.notes.flatten())
    .fetch_one(&st.db)
    .await
    .map_err(e500)?;
    if let Some(a) = inserido.account_id {
        svc::sincronizar_conta(&st.db, uid, a).await.map_err(e500)?;
    }
    Ok((StatusCode::CREATED, Json(inserido)))
}

async fn buscar(db: &PgPool, uid: i32, id: &str) -> sqlx::Result<Option<Investimento>> {
    sqlx::query_as(
        &(format!("select {COLS} from money_investments where id = $1::uuid and loginhub_id = $2")),
    )
    .bind(id)
    .bind(uid)
    .fetch_optional(db)
    .await
}

/// Acrescenta `, coluna = $n[::tipo]` ao UPDATE (só nomes de coluna fixos, valores sempre por bind).
fn campo<'a, T>(qb: &mut QueryBuilder<'a, Postgres>, coluna: &str, cast: &str, v: T)
where
    T: 'a + sqlx::Encode<'a, Postgres> + sqlx::Type<Postgres> + Send,
{
    qb.push(format!(", {coluna} = "))
        .push_bind(v)
        .push(cast.to_string());
}

async fn atualizar(
    State(st): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
    body: Bytes,
) -> AppResult<Json<Investimento>> {
    let d = ler(&valor_ou_vazio(&body)?, true)?;
    let uid = user.loginhub_id;
    let Some(existente) = buscar(&st.db, uid, &id).await.map_err(e500)? else {
        return Err(AppError::Json(
            StatusCode::NOT_FOUND,
            json!({ "error": "Investment not found" }),
        ));
    };
    let mut qb: QueryBuilder<Postgres> =
        QueryBuilder::new("update money_investments set updated_at = now()");
    if let Some(v) = d.name {
        campo(&mut qb, "name", "", v)
    }
    if let Some(v) = d.tipo {
        campo(&mut qb, "type", "::money_investment_type", v)
    }
    if let Some(v) = d.account_id {
        campo(&mut qb, "account_id", "", v)
    }
    if let Some(v) = d.quantity {
        campo(&mut qb, "quantity", "::numeric", v)
    }
    if let Some(v) = d.buy_price {
        campo(&mut qb, "buy_price", "::numeric", v)
    }
    if let Some(v) = d.current_price {
        campo(&mut qb, "current_price", "::numeric", v)
    }
    if let Some(v) = d.buy_date {
        campo(&mut qb, "buy_date", "", v)
    }
    if let Some(v) = d.goal_amount {
        campo(&mut qb, "goal_amount", "::numeric", v)
    }
    if let Some(v) = d.yield_rate {
        campo(&mut qb, "yield_rate", "::numeric", v)
    }
    if let Some(v) = d.yield_index {
        campo(&mut qb, "yield_index", "", v)
    }
    if let Some(v) = d.notes {
        campo(&mut qb, "notes", "", v)
    }
    qb.push(" where id = ")
        .push_bind(existente.id)
        .push(" and loginhub_id = ")
        .push_bind(uid);
    qb.push(format!(" returning {COLS}"));
    let atualizado: Option<Investimento> = qb
        .build_query_as()
        .fetch_optional(&st.db)
        .await
        .map_err(e500)?;

    if let Some(a) = existente.account_id {
        svc::sincronizar_conta(&st.db, uid, a).await.map_err(e500)?;
    }
    if let Some(novo) = atualizado
        .as_ref()
        .and_then(|u| u.account_id)
        .filter(|n| Some(*n) != existente.account_id)
    {
        svc::sincronizar_conta(&st.db, uid, novo)
            .await
            .map_err(e500)?;
    }
    atualizado.map(Json).ok_or_else(|| {
        AppError::Json(
            StatusCode::NOT_FOUND,
            json!({ "error": "Investment not found" }),
        )
    })
}

async fn grafico(
    State(st): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    let uuid = Uuid::parse_str(&id).map_err(e500)?;
    svc::grafico(&st.db, user.loginhub_id, uuid)
        .await
        .map_err(e500)?
        .map(Json)
        .ok_or_else(|| e500("Investment not found"))
}

async fn remover(
    State(st): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
) -> AppResult<StatusCode> {
    let uid = user.loginhub_id;
    let existente = buscar(&st.db, uid, &id).await.map_err(e500)?;
    let r = sqlx::query("delete from money_investments where id = $1::uuid and loginhub_id = $2")
        .bind(&id)
        .bind(uid)
        .execute(&st.db)
        .await
        .map_err(e500)?;
    if r.rows_affected() == 0 {
        return Err(AppError::Json(
            StatusCode::NOT_FOUND,
            json!({ "error": "Investment not found" }),
        ));
    }
    if let Some(a) = existente.and_then(|e| e.account_id) {
        svc::sincronizar_conta(&st.db, uid, a).await.map_err(e500)?;
    }
    Ok(StatusCode::NO_CONTENT)
}

// ------------------------------------------------------------------ depósito / resgate (corpo sem validação, como no Node)

/// `String(Number(v))` do JS para o `amount` cru do corpo.
fn amount_js(v: Option<&Value>) -> String {
    let f = match v {
        None => f64::NAN,
        Some(Value::Null) => 0.0,
        Some(Value::Bool(b)) => f64::from(u8::from(*b)),
        Some(Value::Number(n)) => n.as_f64().unwrap_or(f64::NAN),
        Some(Value::String(s)) => {
            let t = s.trim();
            if t.is_empty() {
                0.0
            } else {
                t.parse().unwrap_or(f64::NAN)
            }
        }
        Some(_) => f64::NAN,
    };
    if f.is_nan() {
        "NaN".into()
    } else if f.is_infinite() {
        if f > 0.0 {
            "Infinity".into()
        } else {
            "-Infinity".into()
        }
    } else if f.fract() == 0.0 && f.abs() < 1e21 {
        format!("{f:.0}")
    } else {
        format!("{f}")
    }
}

async fn movimento(
    st: AppState,
    user: AuthUser,
    id: String,
    body: Bytes,
    entrada: bool,
) -> AppResult<StatusCode> {
    let corpo = valor_ou_vazio(&body).map_err(|_| e500("corpo inválido"))?;
    let valor = amount_js(corpo.get("amount"));
    // `accountId || null`: string vazia/ausente = sem conta; outro tipo "verdadeiro" estoura no banco (500).
    let conta = match corpo.get("accountId") {
        Some(Value::String(s)) if !s.is_empty() => Some(s.as_str()),
        None | Some(Value::Null) | Some(Value::String(_)) | Some(Value::Bool(false)) => None,
        Some(Value::Number(n)) if n.as_f64() == Some(0.0) => None,
        Some(_) => return Err(e500("accountId inválido")),
    };
    svc::movimentar(&st.db, user.loginhub_id, &id, &valor, conta, entrada)
        .await
        .map_err(e500)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn depositar(
    State(st): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
    body: Bytes,
) -> AppResult<StatusCode> {
    movimento(st, user, id, body, true).await
}

async fn resgatar(
    State(st): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
    body: Bytes,
) -> AppResult<StatusCode> {
    movimento(st, user, id, body, false).await
}
