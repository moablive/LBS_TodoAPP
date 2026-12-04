//! Porta de `routes/agente.ts`: API do 💰 Financeiro do Conselho (consumidor de serviço com
//! consentimento do dono). Só LER e LANÇAR PENDENTE — nada aqui marca como pago, edita, apaga ou mexe em saldo.
use std::collections::HashMap;

use axum::{
    extract::{FromRequestParts, State},
    http::{request::Parts, StatusCode},
    routing::{get, post},
    Json, Router,
};
use serde::Serialize;
use serde_json::{json, Value};
use sqlx::{FromRow, PgPool};
use uuid::Uuid;

use crate::{
    money::auth::{somente_consumidor, AuthUser},
    money::error::{AppError, AppResult},
    money::routes::empresas::{garantir_empresa_do_dono, resumo_por_empresa},
    money::services::transacoes::{
        data_js, listar_transacoes, to_fixed2, uuid_zod, FiltrosTransacao, TransacaoLista,
    },
    money::util::{is_month_string, mes_atual_sp},
    money::validate::{ValidJson, ValidQuery},
    state::AppState,
};

/// Marca de quem lançou, visível na lista do app.
pub const PREFIXO_AGENTE: &str = "[Financeiro] ";

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/empresas", get(empresas))
        .route("/resumo", get(resumo))
        .route("/contas", get(contas))
        .route("/categorias", get(categorias))
        .route("/transacoes", get(transacoes))
        .route("/assinaturas", get(assinaturas))
        .route("/emprestimos", get(emprestimos))
        .route("/investimentos", get(investimentos))
        .route("/lancamentos", post(lancar))
}

/// `somenteConsumidor('financas.read')`.
struct Leitor(AuthUser);

impl FromRequestParts<AppState> for Leitor {
    type Rejection = AppError;
    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        somente_consumidor(parts, state, &["financas.read"])
            .await
            .map(Self)
    }
}

/// `somenteConsumidor('financas.lancar-pendente')`.
struct Lancador(AuthUser);

impl FromRequestParts<AppState> for Lancador {
    type Rejection = AppError;
    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        somente_consumidor(parts, state, &["financas.lancar-pendente"])
            .await
            .map(Self)
    }
}

#[derive(Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
struct EmpresaAgente {
    id: Uuid,
    nome: String,
    cnpj: Option<String>,
    parent_id: Option<Uuid>,
}

async fn empresas(
    State(st): State<AppState>,
    Leitor(u): Leitor,
) -> AppResult<Json<Vec<EmpresaAgente>>> {
    let rows = sqlx::query_as("select id, nome, cnpj, parent_id from money_empresas where loginhub_id = $1 order by nome asc")
        .bind(u.loginhub_id)
        .fetch_all(&st.db)
        .await?;
    Ok(Json(rows))
}

async fn resumo(
    State(st): State<AppState>,
    Leitor(u): Leitor,
    ValidQuery(q): ValidQuery<HashMap<String, String>>,
) -> AppResult<Json<Value>> {
    if q.keys().any(|k| k != "month")
        || q.get("month").map(|m| !is_month_string(m)).unwrap_or(false)
    {
        return Err(AppError::validation("Expected YYYY-MM"));
    }
    let mes = q.get("month").cloned().unwrap_or_else(mes_atual_sp);
    let empresas = resumo_por_empresa(&st.db, u.loginhub_id, &mes).await?;
    Ok(Json(json!({ "month": mes, "empresas": empresas })))
}

#[derive(Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
struct ContaAgente {
    id: Uuid,
    nome: String,
    tipo: String,
    banco: Option<String>,
    saldo: String,
    congelada: bool,
    limite: Option<String>,
    fechamento: Option<String>,
    vencimento: Option<String>,
    empresa_id: Option<Uuid>,
}

async fn contas(
    State(st): State<AppState>,
    Leitor(u): Leitor,
) -> AppResult<Json<Vec<ContaAgente>>> {
    let rows = sqlx::query_as(
        "select id, name as nome, type::text as tipo, bank_code as banco, current_balance::text as saldo,
           freeze_balance as congelada, credit_limit::text as limite, closing_day::text as fechamento,
           due_day::text as vencimento, empresa_id
         from money_accounts where loginhub_id = $1 order by name asc",
    )
    .bind(u.loginhub_id)
    .fetch_all(&st.db)
    .await?;
    Ok(Json(rows))
}

#[derive(Serialize, FromRow)]
struct CategoriaAgente {
    id: Uuid,
    nome: String,
    tipo: String,
}

async fn categorias(
    State(st): State<AppState>,
    Leitor(u): Leitor,
) -> AppResult<Json<Vec<CategoriaAgente>>> {
    let rows = sqlx::query_as("select id, name as nome, type::text as tipo from money_categories where loginhub_id = $1 order by name asc")
        .bind(u.loginhub_id)
        .fetch_all(&st.db)
        .await?;
    Ok(Json(rows))
}

async fn transacoes(
    State(st): State<AppState>,
    Leitor(u): Leitor,
    ValidQuery(q): ValidQuery<HashMap<String, String>>,
) -> AppResult<Json<Vec<TransacaoLista>>> {
    let f = FiltrosTransacao::da_query(&q)?;
    Ok(Json(listar_transacoes(&st.db, u.loginhub_id, &f).await?))
}

#[derive(Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
struct AssinaturaAgente {
    id: Uuid,
    descricao: String,
    valor: String,
    tipo: String,
    status: String,
    dia_cobranca: Option<String>,
    categoria_id: Uuid,
    conta_id: Option<Uuid>,
}

async fn assinaturas(
    State(st): State<AppState>,
    Leitor(u): Leitor,
) -> AppResult<Json<Vec<AssinaturaAgente>>> {
    let rows = sqlx::query_as(
        "select id, description as descricao, amount::text as valor, type::text as tipo, status::text as status,
           billing_day::text as dia_cobranca, category_id as categoria_id, account_id as conta_id
         from money_subscriptions where loginhub_id = $1 order by description asc",
    )
    .bind(u.loginhub_id)
    .fetch_all(&st.db)
    .await?;
    Ok(Json(rows))
}

#[derive(Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
struct EmprestimoAgente {
    id: Uuid,
    descricao: String,
    valor: String,
    valor_esperado: Option<String>,
    #[serde(serialize_with = "crate::money::util::ts")]
    data: chrono::DateTime<chrono::Utc>,
    tipo: String,
    status: String,
    conta_id: Option<Uuid>,
}

async fn emprestimos(
    State(st): State<AppState>,
    Leitor(u): Leitor,
) -> AppResult<Json<Vec<EmprestimoAgente>>> {
    let rows = sqlx::query_as(
        "select id, description as descricao, amount::text as valor, expected_amount::text as valor_esperado, date as data,
           type::text as tipo, status::text as status, account_id as conta_id
         from money_loans where loginhub_id = $1 order by date desc",
    )
    .bind(u.loginhub_id)
    .fetch_all(&st.db)
    .await?;
    Ok(Json(rows))
}

#[derive(Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
struct InvestimentoAgente {
    id: Uuid,
    nome: String,
    tipo: String,
    quantidade: String,
    preco_compra: String,
    preco_atual: String,
    #[serde(serialize_with = "crate::money::util::ts")]
    data_compra: chrono::DateTime<chrono::Utc>,
    meta: Option<String>,
    conta_id: Option<Uuid>,
}

async fn investimentos(
    State(st): State<AppState>,
    Leitor(u): Leitor,
) -> AppResult<Json<Vec<InvestimentoAgente>>> {
    let rows = sqlx::query_as(
        "select id, name as nome, type::text as tipo, quantity::text as quantidade, buy_price::text as preco_compra,
           current_price::text as preco_atual, buy_date as data_compra, goal_amount::text as meta, account_id as conta_id
         from money_investments where loginhub_id = $1 order by name asc",
    )
    .bind(u.loginhub_id)
    .fetch_all(&st.db)
    .await?;
    Ok(Json(rows))
}

// ------------------------------------------------------------------ lançamento pendente

/// Corpo validado de `POST /lancamentos` (estrito).
struct Lancamento {
    descricao: String,
    valor: f64,
    tipo: String,
    data: chrono::DateTime<chrono::Utc>,
    categoria_id: Uuid,
    conta_id: Option<Uuid>,
    empresa_id: Option<Uuid>,
}

fn erro(msg: &str) -> AppError {
    AppError::validation(msg.to_string())
}

fn uuid_nulo(o: &serde_json::Map<String, Value>, chave: &str) -> AppResult<Option<Uuid>> {
    match o.get(chave) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => uuid_zod(s)
            .map(Some)
            .ok_or_else(|| erro(&format!("{chave} inválido"))),
        Some(_) => Err(erro(&format!("{chave} inválido"))),
    }
}

fn validar_lancamento(v: &Value) -> AppResult<Lancamento> {
    let o = v.as_object().ok_or_else(|| erro("Expected object"))?;
    const CHAVES: [&str; 7] = [
        "descricao",
        "valor",
        "tipo",
        "data",
        "categoriaId",
        "contaId",
        "empresaId",
    ];
    if o.keys().any(|k| !CHAVES.contains(&k.as_str())) {
        return Err(erro("Unrecognized key(s) in object"));
    }
    let descricao = o
        .get("descricao")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.encode_utf16().count() <= 200);
    let valor = o
        .get("valor")
        .and_then(Value::as_f64)
        .filter(|n| *n > 0.0 && *n <= 10_000_000.0);
    let tipo = o
        .get("tipo")
        .and_then(Value::as_str)
        .filter(|t| *t == "expense" || *t == "income");
    let data = o.get("data").and_then(data_js);
    let categoria = o
        .get("categoriaId")
        .and_then(Value::as_str)
        .and_then(uuid_zod);
    let (Some(descricao), Some(valor), Some(tipo), Some(data), Some(categoria_id)) =
        (descricao, valor, tipo, data, categoria)
    else {
        return Err(erro("corpo inválido"));
    };
    Ok(Lancamento {
        descricao: descricao.to_string(),
        valor,
        tipo: tipo.to_string(),
        data,
        categoria_id,
        conta_id: uuid_nulo(o, "contaId")?,
        empresa_id: uuid_nulo(o, "empresaId")?,
    })
}

async fn existe(
    db: &PgPool,
    sql: &'static str,
    id: Uuid,
    uid: i32,
) -> AppResult<Option<(String,)>> {
    Ok(sqlx::query_as(sql)
        .bind(id)
        .bind(uid)
        .fetch_optional(db)
        .await?)
}

async fn lancar(
    State(st): State<AppState>,
    Lancador(u): Lancador,
    ValidJson(corpo): ValidJson<Value>,
) -> AppResult<(StatusCode, Json<Value>)> {
    let b = validar_lancamento(&corpo)?;
    let uid = u.loginhub_id;
    let Some((tipo_cat,)) = existe(
        &st.db,
        "select type::text from money_categories where id = $1 and loginhub_id = $2",
        b.categoria_id,
        uid,
    )
    .await?
    else {
        return Err(AppError::bad_request("categoria_invalida"));
    };
    if tipo_cat != b.tipo {
        return Err(AppError::bad_request("categoria_de_outro_tipo"));
    }
    if let Some(conta) = b.conta_id {
        if existe(
            &st.db,
            "select id::text from money_accounts where id = $1 and loginhub_id = $2",
            conta,
            uid,
        )
        .await?
        .is_none()
        {
            return Err(AppError::bad_request("conta_invalida"));
        }
    }
    if !garantir_empresa_do_dono(&st.db, uid, b.empresa_id).await? {
        return Err(AppError::bad_request("empresa_invalida"));
    }
    let valor = if b.tipo == "expense" {
        -b.valor
    } else {
        b.valor
    };
    let (id, descricao, amount, status, data): (Uuid, String, String, String, chrono::DateTime<chrono::Utc>) = sqlx::query_as(
        "insert into money_transactions (loginhub_id, description, amount, type, status, occurred_at, category_id, account_id, empresa_id)
         values ($1, $2, $3::numeric, $4::money_transaction_type, 'pending', $5, $6, $7, $8)
         returning id, description, amount::text, status::text, occurred_at",
    )
    .bind(uid)
    .bind(format!("{PREFIXO_AGENTE}{}", b.descricao))
    .bind(to_fixed2(valor))
    .bind(&b.tipo)
    .bind(b.data)
    .bind(b.categoria_id)
    .bind(b.conta_id)
    .bind(b.empresa_id)
    .fetch_one(&st.db)
    .await
    .map(|(id, d, a, s, dt): (Uuid, String, String, String, chrono::DateTime<chrono::Utc>)| (id, d, a, s, dt))?;
    let consumidor = u.consumer.as_ref().map(|c| c.id.as_str()).unwrap_or("?");
    tracing::info!("[agente] {consumidor} lançou pendente {id} ({amount}) para {uid}");
    Ok((
        StatusCode::CREATED,
        Json(
            json!({ "id": id, "descricao": descricao, "valor": amount, "status": status, "data": data.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string() }),
        ),
    ))
}
