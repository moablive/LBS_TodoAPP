//! Porta de `routes/voiceEntries.ts`: registro por voz (contas ditas ao bot do Telegram).
//! Não são lançamentos: ficam aqui, sem categoria obrigatória e sem tocar no saldo, até o dono
//! confirmar no app — aí nasce a transação (mesma regra de POST /transactions) e a entrada vira `confirmed`.
//! Guia: "Projeto - MoneyAPP ／ Registro por voz (plano)", pasta 📦 Documentação do servidor do Drive.
use axum::{
    body::Bytes,
    extract::{Path, State},
    http::StatusCode,
    routing::{delete, get, patch, post},
    Json, Router,
};
use chrono::{DateTime, NaiveDate, NaiveDateTime, Utc};
use serde::{de::DeserializeOwned, Deserialize, Deserializer, Serialize};
use serde_json::{json, Value};
use sqlx::{FromRow, PgPool};
use uuid::Uuid;

use crate::{
    money::auth::AuthUser,
    money::error::{AppError, AppResult},
    money::routes::empresas::garantir_empresa_do_dono,
    money::services::ledger::{apply_balance_delta, is_fatura_payment_tx},
    money::validate::ValidQuery,
    state::AppState,
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/", get(listar).post(criar))
        .route("/summary", get(resumo))
        .route("/source/{key}", delete(desfazer_por_origem))
        .route("/confirm-batch", post(confirmar_lote))
        .route("/{id}", patch(atualizar).delete(apagar))
        .route("/{id}/confirm", post(confirmar))
}

const COLS: &str = "id, loginhub_id, transcription, description, amount::text as amount, type::text as type, occurred_at, \
    suggested_category_id, suggested_account_id, category_id, account_id, empresa_id, status, transaction_id, source, \
    external_key, created_at, confirmed_at";

#[derive(Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
struct Entrada {
    id: Uuid,
    loginhub_id: i32,
    transcription: String,
    description: String,
    amount: String,
    #[sqlx(rename = "type")]
    #[serde(rename = "type")]
    tipo: String,
    #[serde(serialize_with = "crate::money::util::ts")]
    occurred_at: DateTime<Utc>,
    suggested_category_id: Option<Uuid>,
    suggested_account_id: Option<Uuid>,
    category_id: Option<Uuid>,
    account_id: Option<Uuid>,
    empresa_id: Option<Uuid>,
    status: String,
    transaction_id: Option<Uuid>,
    source: String,
    external_key: Option<String>,
    #[serde(serialize_with = "crate::money::util::ts")]
    created_at: DateTime<Utc>,
    #[serde(serialize_with = "crate::money::util::ts_opt")]
    confirmed_at: Option<DateTime<Utc>>,
}

// ------------------------------------------------------------------ validação (zod)

/// Campo que, se presente, não pode ser `null` (zod `.partial()` não aceita null).
fn nao_nulo<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

/// Campo `.nullable()`/`.nullish()` em `.partial()`: distingue ausente × null.
fn dupla<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    d: D,
) -> Result<Option<Option<T>>, D::Error> {
    Option::<T>::deserialize(d).map(Some)
}

/// `z.coerce.date()`: aceita texto de data (ISO) ou milissegundos; recusa o resto.
#[derive(Clone, Copy)]
struct Data(DateTime<Utc>);

impl<'de> Deserialize<'de> for Data {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let v = Value::deserialize(d)?;
        let r = match &v {
            Value::String(s) => parse_data(s),
            Value::Number(n) => n.as_i64().and_then(DateTime::from_timestamp_millis),
            _ => None,
        };
        r.map(Data)
            .ok_or_else(|| serde::de::Error::custom("Invalid date"))
    }
}

fn parse_data(s: &str) -> Option<DateTime<Utc>> {
    let s = s.trim();
    if let Ok(d) = DateTime::parse_from_rfc3339(s) {
        return Some(d.with_timezone(&Utc));
    }
    for f in [
        "%Y-%m-%dT%H:%M:%S%.f",
        "%Y-%m-%dT%H:%M",
        "%Y-%m-%d %H:%M:%S%.f",
    ] {
        if let Ok(n) = NaiveDateTime::parse_from_str(s, f) {
            return Some(n.and_utc());
        }
    }
    NaiveDate::parse_from_str(s, "%Y-%m-%d")
        .ok()
        .and_then(|d| d.and_hms_opt(0, 0, 0))
        .map(|n| n.and_utc())
}

#[derive(Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Tipo {
    Expense,
    Income,
}

impl Tipo {
    fn as_str(self) -> &'static str {
        match self {
            Tipo::Expense => "expense",
            Tipo::Income => "income",
        }
    }
}

fn texto_ok(s: &str, max: usize) -> AppResult<String> {
    let t = s.trim();
    if t.is_empty() || t.chars().count() > max {
        return Err(AppError::validation("texto inválido"));
    }
    Ok(t.to_string())
}

fn valor_ok(v: f64) -> AppResult<f64> {
    if v.is_finite() && v > 0.0 && v <= 99_999_999.0 {
        Ok(v)
    } else {
        Err(AppError::validation("valor inválido"))
    }
}

/// `Number.prototype.toFixed(2)`: meio exato arredonda para cima (o `format!` do Rust vai para o par).
fn to_fixed2(v: f64) -> String {
    let t = v * 100.0;
    if (v * 8.0).fract() == 0.0 && t.fract() == 0.5 {
        return format!("{:.2}", (t.floor() + 1.0) / 100.0);
    }
    format!("{v:.2}")
}

/// Corpo JSON tolerante, como o `express.json()` (sem corpo vira `{}`), com erro `validation_error`.
fn corpo<T: DeserializeOwned>(b: &Bytes) -> AppResult<T> {
    let bruto: &[u8] = if b.iter().all(u8::is_ascii_whitespace) {
        b"{}"
    } else {
        b
    };
    serde_json::from_slice(bruto).map_err(|e| AppError::validation(e.to_string()))
}

fn uuid_ou_400(s: &str) -> AppResult<Uuid> {
    Uuid::parse_str(s).map_err(|_| AppError::bad_request("id_invalido"))
}

// ------------------------------------------------------------------ escolhas válidas

/// Categoria e conta têm de ser do dono; a categoria, do mesmo tipo da entrada.
async fn validar_escolhas(
    db: &PgPool,
    loginhub_id: i32,
    tipo: &str,
    categoria: Option<Uuid>,
    conta: Option<Uuid>,
    empresa: Option<Uuid>,
) -> AppResult<Option<&'static str>> {
    if let Some(c) = categoria {
        let r: Option<(String,)> = sqlx::query_as(
            "select type::text from money_categories where id = $1 and loginhub_id = $2",
        )
        .bind(c)
        .bind(loginhub_id)
        .fetch_optional(db)
        .await?;
        match r {
            None => return Ok(Some("categoria_invalida")),
            Some((t,)) if t != tipo => return Ok(Some("categoria_de_outro_tipo")),
            _ => {}
        }
    }
    if let Some(a) = conta {
        let r: Option<(Uuid,)> =
            sqlx::query_as("select id from money_accounts where id = $1 and loginhub_id = $2")
                .bind(a)
                .bind(loginhub_id)
                .fetch_optional(db)
                .await?;
        if r.is_none() {
            return Ok(Some("conta_invalida"));
        }
    }
    if !garantir_empresa_do_dono(db, loginhub_id, empresa).await? {
        return Ok(Some("empresa_invalida"));
    }
    Ok(None)
}

// ------------------------------------------------------------------ confirmar

#[derive(Default)]
struct Escolhas {
    categoria: Option<Uuid>,
    conta: Option<Option<Uuid>>,
    empresa: Option<Option<Uuid>>,
}

/// Vira lançamento: mesma regra de POST /transactions (saldo, pagamento de fatura).
async fn confirmar_entrada(
    db: &PgPool,
    loginhub_id: i32,
    id: Uuid,
    sobre: Escolhas,
) -> AppResult<Entrada> {
    let mut tx = db.begin().await?;
    let sql = format!("select {COLS} from money_voice_entries where id = $1 and loginhub_id = $2");
    let entrada = sqlx::query_as::<_, Entrada>(&(sql))
        .bind(id)
        .bind(loginhub_id)
        .fetch_optional(&mut *tx)
        .await?;
    let Some(entrada) = entrada else {
        return Err(AppError::not_found());
    };
    if entrada.status != "pending" {
        return Err(AppError::conflict("ja_confirmado"));
    }
    let categoria = sobre.categoria.or(entrada.category_id);
    let conta = sobre.conta.unwrap_or(entrada.account_id);
    let empresa = sobre.empresa.unwrap_or(entrada.empresa_id);
    let Some(categoria) = categoria else {
        return Err(AppError::bad_request("categoria_obrigatoria"));
    };
    if let Some(erro) = validar_escolhas(
        db,
        loginhub_id,
        &entrada.tipo,
        Some(categoria),
        conta,
        empresa,
    )
    .await?
    {
        return Err(AppError::bad_request(erro));
    }
    let tipo_conta: Option<(String,)> = match conta {
        Some(a) => {
            sqlx::query_as("select type::text from money_accounts where id = $1")
                .bind(a)
                .fetch_optional(&mut *tx)
                .await?
        }
        None => None,
    };
    // Cartão fica pendente (entra na fatura); o resto já foi pago, como o bot fazia.
    let status = if tipo_conta.is_some_and(|(t,)| t == "credit_card") {
        "pending"
    } else {
        "paid"
    };
    if is_fatura_payment_tx(db, conta, Some(categoria)).await? && status == "paid" {
        return Err(AppError::bad_request("receipt_required_for_fatura_payment"));
    }
    let valor = if entrada.tipo == "expense" {
        format!("-{}", entrada.amount)
    } else {
        entrada.amount.clone()
    };
    let (tx_id,): (Uuid,) = sqlx::query_as(
        "insert into money_transactions (loginhub_id, description, amount, type, status, occurred_at, category_id, account_id, empresa_id)
         values ($1, $2, $3::numeric, $4::money_transaction_type, $5::money_transaction_status, $6, $7, $8, $9) returning id",
    )
    .bind(loginhub_id)
    .bind(&entrada.description)
    .bind(&valor)
    .bind(&entrada.tipo)
    .bind(status)
    .bind(entrada.occurred_at)
    .bind(categoria)
    .bind(conta)
    .bind(empresa)
    .fetch_one(&mut *tx)
    .await?;
    if let (Some(a), "paid") = (conta, status) {
        apply_balance_delta(&mut *tx, loginhub_id, a, &valor).await?;
    }
    let sql = format!(
        "update money_voice_entries set status = 'confirmed', transaction_id = $2, category_id = $3, account_id = $4, empresa_id = $5, confirmed_at = now()
         where id = $1 returning {COLS}"
    );
    let feito = sqlx::query_as::<_, Entrada>(&(sql))
        .bind(id)
        .bind(tx_id)
        .bind(categoria)
        .bind(conta)
        .bind(empresa)
        .fetch_one(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(feito)
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ConfirmarBody {
    #[serde(default, deserialize_with = "nao_nulo")]
    category_id: Option<Uuid>,
    #[serde(default, deserialize_with = "dupla")]
    account_id: Option<Option<Uuid>>,
    #[serde(default, deserialize_with = "dupla")]
    empresa_id: Option<Option<Uuid>>,
}

async fn confirmar(
    State(st): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
    body: Bytes,
) -> AppResult<Json<Entrada>> {
    let b: ConfirmarBody = corpo(&body)?;
    let id = uuid_ou_400(&id)?;
    let sobre = Escolhas {
        categoria: b.category_id,
        conta: b.account_id,
        empresa: b.empresa_id,
    };
    confirmar_entrada(&st.db, user.loginhub_id, id, sobre)
        .await
        .map(Json)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LoteBody {
    ids: Vec<Uuid>,
}

async fn confirmar_lote(
    State(st): State<AppState>,
    user: AuthUser,
    body: Bytes,
) -> AppResult<Json<Value>> {
    let b: LoteBody = corpo(&body)?;
    if b.ids.is_empty() || b.ids.len() > 100 {
        return Err(AppError::validation("ids deve ter de 1 a 100 itens"));
    }
    let (mut ok, mut puladas) = (vec![], vec![]);
    for id in b.ids {
        match confirmar_entrada(&st.db, user.loginhub_id, id, Escolhas::default()).await {
            Ok(_) => ok.push(json!(id)),
            // Erro de regra (HttpError no Node) vira "pulada"; falha inesperada derruba a chamada.
            Err(AppError::Json(_, c)) => puladas
                .push(json!({ "id": id, "error": c.get("error").cloned().unwrap_or(Value::Null) })),
            Err(e) => return Err(e),
        }
    }
    Ok(Json(json!({ "confirmed": ok, "skipped": puladas })))
}

// ------------------------------------------------------------------ listar / resumo

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Filtros {
    status: Option<String>,
    search: Option<String>,
    from: Option<String>,
    to: Option<String>,
    #[serde(rename = "type")]
    tipo: Option<String>,
    min: Option<String>,
    max: Option<String>,
    categoria: Option<String>,
    sort: Option<String>,
    limit: Option<String>,
}

fn numero_nao_negativo(s: Option<&str>) -> AppResult<Option<String>> {
    let Some(s) = s else { return Ok(None) };
    let n: f64 = if s.trim().is_empty() {
        0.0
    } else {
        s.trim()
            .parse()
            .map_err(|_| AppError::validation("número inválido"))?
    };
    if !n.is_finite() || n < 0.0 {
        return Err(AppError::validation("número inválido"));
    }
    Ok(Some(format!("{n}")))
}

fn data_query(s: Option<&str>) -> AppResult<Option<DateTime<Utc>>> {
    s.map(|s| parse_data(s).ok_or_else(|| AppError::validation("Invalid date")))
        .transpose()
}

async fn listar(
    State(st): State<AppState>,
    user: AuthUser,
    ValidQuery(f): ValidQuery<Filtros>,
) -> AppResult<Json<Vec<Entrada>>> {
    let status = f.status.as_deref().unwrap_or("pending");
    if !matches!(status, "pending" | "confirmed" | "all") {
        return Err(AppError::validation("status inválido"));
    }
    if f.tipo
        .as_deref()
        .is_some_and(|t| !matches!(t, "expense" | "income"))
    {
        return Err(AppError::validation("type inválido"));
    }
    let busca = f
        .search
        .as_deref()
        .map(|s| texto_ok(s, 120))
        .transpose()?
        .map(|s| format!("%{s}%"));
    if let Some(c) = f.categoria.as_deref() {
        if c != "sem" && Uuid::parse_str(c).is_err() {
            return Err(AppError::validation("categoria inválida"));
        }
    }
    let limite: i64 = match f.limit.as_deref() {
        None => 100,
        Some(l) => l
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|n| n.fract() == 0.0 && (1.0..=200.0).contains(n))
            .map(|n| n as i64)
            .ok_or_else(|| AppError::validation("limit inválido"))?,
    };
    let ordem = match f.sort.as_deref().unwrap_or("date_desc") {
        "date_desc" => "occurred_at desc, created_at desc",
        "date_asc" => "occurred_at asc",
        "amount_desc" => "money_voice_entries.amount desc",
        "amount_asc" => "money_voice_entries.amount asc",
        _ => return Err(AppError::validation("sort inválido")),
    };
    let sql = format!(
        "select {COLS} from money_voice_entries
         where loginhub_id = $1
           and ($2::text = 'all' or status = $2)
           and ($3::text is null or type::text = $3)
           and ($4::timestamptz is null or occurred_at >= $4)
           and ($5::timestamptz is null or occurred_at < $5)
           and ($6::numeric is null or amount >= $6::numeric)
           and ($7::numeric is null or amount <= $7::numeric)
           and ($8::text is null or case when $8 = 'sem' then category_id is null else category_id::text = $8 end)
           and ($9::text is null or description ilike $9 or transcription ilike $9)
         order by {ordem} limit $10"
    );
    let rows = sqlx::query_as::<_, Entrada>(&(sql))
        .bind(user.loginhub_id)
        .bind(status)
        .bind(f.tipo.as_deref())
        .bind(data_query(f.from.as_deref())?)
        .bind(data_query(f.to.as_deref())?)
        .bind(numero_nao_negativo(f.min.as_deref())?)
        .bind(numero_nao_negativo(f.max.as_deref())?)
        .bind(f.categoria.as_deref())
        .bind(busca)
        .bind(limite)
        .fetch_all(&st.db)
        .await?;
    Ok(Json(rows))
}

/// Contador do selo do menu.
async fn resumo(State(st): State<AppState>, user: AuthUser) -> AppResult<Json<Value>> {
    let (n,): (i32,) = sqlx::query_as("select count(*)::int from money_voice_entries where loginhub_id = $1 and status = 'pending'")
        .bind(user.loginhub_id)
        .fetch_one(&st.db)
        .await?;
    Ok(Json(json!({ "pending": n })))
}

// ------------------------------------------------------------------ criar (bot)

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CriarBody {
    transcription: String,
    description: String,
    amount: f64,
    #[serde(rename = "type")]
    tipo: Tipo,
    occurred_at: Data,
    #[serde(default)]
    suggested_category_id: Option<Uuid>,
    #[serde(default)]
    suggested_account_id: Option<Uuid>,
    #[serde(default)]
    external_key: Option<String>,
}

async fn criar(
    State(st): State<AppState>,
    user: AuthUser,
    body: Bytes,
) -> AppResult<(StatusCode, Json<Entrada>)> {
    let b: CriarBody = corpo(&body)?;
    let transcricao = texto_ok(&b.transcription, 2000)?;
    let descricao = texto_ok(&b.description, 255)?;
    let valor = valor_ok(b.amount)?;
    let chave = b
        .external_key
        .as_deref()
        .map(|k| texto_ok(k, 80))
        .transpose()?;
    let id = user.loginhub_id;
    // Sugestão da IA que não é do dono não é gravada: vira "sem sugestão".
    let categoria: Option<(Uuid,)> = match b.suggested_category_id {
        Some(c) => {
            sqlx::query_as("select id from money_categories where id = $1 and loginhub_id = $2")
                .bind(c)
                .bind(id)
                .fetch_optional(&st.db)
                .await?
        }
        None => None,
    };
    let conta: Option<(Uuid,)> = match b.suggested_account_id {
        Some(a) => {
            sqlx::query_as("select id from money_accounts where id = $1 and loginhub_id = $2")
                .bind(a)
                .bind(id)
                .fetch_optional(&st.db)
                .await?
        }
        None => None,
    };
    let sql = format!(
        "insert into money_voice_entries (loginhub_id, transcription, description, amount, type, occurred_at, suggested_category_id, suggested_account_id, external_key)
         values ($1, $2, $3, $4::numeric, $5::money_transaction_type, $6, $7, $8, $9) on conflict do nothing returning {COLS}"
    );
    let criada = sqlx::query_as::<_, Entrada>(&(sql))
        .bind(id)
        .bind(transcricao)
        .bind(descricao)
        .bind(to_fixed2(valor))
        .bind(b.tipo.as_str())
        .bind(b.occurred_at.0)
        .bind(categoria.map(|c| c.0))
        .bind(conta.map(|c| c.0))
        .bind(chave.as_deref())
        .fetch_optional(&st.db)
        .await?;
    if let Some(c) = criada {
        return Ok((StatusCode::CREATED, Json(c)));
    }
    // O mesmo áudio já foi gravado (reenvio do Telegram): devolve o que existe.
    let sql = format!(
        "select {COLS} from money_voice_entries where loginhub_id = $1 and external_key = $2"
    );
    let existente = sqlx::query_as::<_, Entrada>(&(sql))
        .bind(id)
        .bind(chave.as_deref().unwrap_or(""))
        .fetch_optional(&st.db)
        .await?;
    existente
        .map(|e| (StatusCode::OK, Json(e)))
        .ok_or_else(|| anyhow::anyhow!("entrada não criada nem encontrada").into())
}

// ------------------------------------------------------------------ desfazer (bot)

/// Chave `<chat>:<mensagem>` (o chat pode ser negativo, em grupos): só dígitos.
fn chave_valida(k: &str) -> bool {
    let Some((chat, msg)) = k.split_once(':') else {
        return false;
    };
    let dig = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    dig(chat.strip_prefix('-').unwrap_or(chat)) && dig(msg)
}

async fn desfazer_por_origem(
    State(st): State<AppState>,
    user: AuthUser,
    Path(key): Path<String>,
) -> AppResult<Json<Value>> {
    if !chave_valida(&key) {
        return Err(AppError::bad_request("chave_invalida"));
    }
    let r = sqlx::query("delete from money_voice_entries where loginhub_id = $1 and status = 'pending' and external_key like $2")
        .bind(user.loginhub_id)
        .bind(format!("{key}:%"))
        .execute(&st.db)
        .await?;
    Ok(Json(json!({ "deleted": r.rows_affected() })))
}

// ------------------------------------------------------------------ atualizar / apagar

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct AtualizarBody {
    #[serde(default, deserialize_with = "nao_nulo")]
    description: Option<String>,
    #[serde(default, deserialize_with = "nao_nulo")]
    amount: Option<f64>,
    #[serde(default, rename = "type", deserialize_with = "nao_nulo")]
    tipo: Option<Tipo>,
    #[serde(default, deserialize_with = "nao_nulo")]
    occurred_at: Option<Data>,
    #[serde(default, deserialize_with = "dupla")]
    category_id: Option<Option<Uuid>>,
    #[serde(default, deserialize_with = "dupla")]
    account_id: Option<Option<Uuid>>,
    #[serde(default, deserialize_with = "dupla")]
    empresa_id: Option<Option<Uuid>>,
}

async fn atualizar(
    State(st): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
    body: Bytes,
) -> AppResult<Json<Entrada>> {
    let b: AtualizarBody = corpo(&body)?;
    let descricao = b
        .description
        .as_deref()
        .map(|d| texto_ok(d, 255))
        .transpose()?;
    let valor = b.amount.map(valor_ok).transpose()?.map(to_fixed2);
    let id = uuid_ou_400(&id)?;
    let lh = user.loginhub_id;
    let sql = format!("select {COLS} from money_voice_entries where id = $1 and loginhub_id = $2");
    let atual = sqlx::query_as::<_, Entrada>(&(sql))
        .bind(id)
        .bind(lh)
        .fetch_optional(&st.db)
        .await?;
    let Some(atual) = atual else {
        return Err(AppError::not_found());
    };
    if atual.status != "pending" {
        return Err(AppError::conflict("ja_confirmado"));
    }
    let tipo_final = b.tipo.map(Tipo::as_str).unwrap_or(&atual.tipo);
    // Trocar o tipo invalida a categoria escolhida (categoria é de um tipo só).
    let categoria = match b.category_id {
        Some(c) => c,
        None if tipo_final != atual.tipo => None,
        None => atual.category_id,
    };
    let conta_nova = b.account_id.flatten();
    let empresa_nova = b.empresa_id.flatten();
    if let Some(e) =
        validar_escolhas(&st.db, lh, tipo_final, categoria, conta_nova, empresa_nova).await?
    {
        return Err(AppError::bad_request(e));
    }
    let sql = format!(
        "update money_voice_entries set
           description = coalesce($2, description),
           amount = coalesce($3::numeric, amount),
           type = coalesce($4::money_transaction_type, type),
           occurred_at = coalesce($5, occurred_at),
           account_id = case when $6 then $7 else account_id end,
           empresa_id = case when $8 then $9 else empresa_id end,
           category_id = $10
         where id = $1 returning {COLS}"
    );
    let row = sqlx::query_as::<_, Entrada>(&(sql))
        .bind(id)
        .bind(descricao)
        .bind(valor)
        .bind(b.tipo.map(Tipo::as_str))
        .bind(b.occurred_at.map(|d| d.0))
        .bind(b.account_id.is_some())
        .bind(conta_nova)
        .bind(b.empresa_id.is_some())
        .bind(empresa_nova)
        .bind(categoria)
        .fetch_one(&st.db)
        .await?;
    Ok(Json(row))
}

async fn apagar(
    State(st): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
) -> AppResult<StatusCode> {
    let id = uuid_ou_400(&id)?;
    let r = sqlx::query(
        "delete from money_voice_entries where id = $1 and loginhub_id = $2 and status = 'pending'",
    )
    .bind(id)
    .bind(user.loginhub_id)
    .execute(&st.db)
    .await?;
    if r.rows_affected() == 0 {
        return Err(AppError::not_found());
    }
    Ok(StatusCode::NO_CONTENT)
}
