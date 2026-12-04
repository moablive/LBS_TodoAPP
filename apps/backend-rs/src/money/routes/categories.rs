//! Porta de `routes/categories.ts`.
use axum::{
    extract::{Path, State},
    http::StatusCode,
    routing::{get, patch},
    Json, Router,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Deserializer, Serialize};
use sqlx::{FromRow, PgPool};
use uuid::Uuid;

use crate::{
    money::auth::AuthUser,
    money::error::{AppError, AppResult},
    money::validate::{ValidJson, ValidQuery},
    state::AppState,
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/", get(listar).post(criar))
        .route("/{id}", patch(atualizar).delete(remover))
}

#[derive(Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Categoria {
    pub id: Uuid,
    pub loginhub_id: i32,
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub color: Option<String>,
    #[serde(serialize_with = "crate::money::util::ts")]
    pub created_at: DateTime<Utc>,
}

const COLS: &str = "id, loginhub_id, name, type::text as kind, color, created_at";

/// Campo que, se presente, não pode ser `null` (zod `.optional()` sem `.nullable()`).
fn so_presente<'de, D, T>(d: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(d).map(Some)
}

/// Comprimento como o `.length` do JS (unidades UTF-16: emoji conta 2).
fn len16(s: &str) -> usize {
    s.encode_utf16().count()
}

#[derive(Deserialize, Clone, Copy)]
#[serde(rename_all = "snake_case")]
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

fn nome_valido(n: &str) -> AppResult<String> {
    let n = n.trim();
    if n.is_empty() || len16(n) > 120 {
        return Err(AppError::validation("nome inválido"));
    }
    Ok(n.to_string())
}

fn cor_valida(c: &str) -> AppResult<()> {
    let ok = c.strip_prefix('#').is_some_and(|h| {
        (h.len() == 6 || h.len() == 8) && h.bytes().all(|b| b.is_ascii_hexdigit())
    });
    if ok {
        Ok(())
    } else {
        Err(AppError::validation("Expected #RRGGBB or #RRGGBBAA"))
    }
}

/// `id` de rota inválido: no Node o Postgres rejeita o cast e vira 500.
fn uuid_ou_500(id: &str) -> AppResult<Uuid> {
    Uuid::parse_str(id)
        .map_err(|e| AppError::Internal(anyhow::anyhow!("uuid inválido na rota: {e}")))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ListaQuery {
    #[serde(rename = "type")]
    kind: Option<Tipo>,
}

async fn listar(
    State(st): State<AppState>,
    user: AuthUser,
    ValidQuery(q): ValidQuery<ListaQuery>,
) -> AppResult<Json<Vec<Categoria>>> {
    let rows = sqlx::query_as::<_, Categoria>(&(format!(
        "select {COLS} from money_categories where loginhub_id = $1 and ($2::text is null or type::text = $2) order by created_at desc"
    )))
    .bind(user.loginhub_id)
    .bind(q.kind.map(Tipo::as_str))
    .fetch_all(&st.db)
    .await?;
    Ok(Json(rows))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CriarBody {
    name: String,
    #[serde(rename = "type")]
    kind: Tipo,
    #[serde(default, deserialize_with = "so_presente")]
    color: Option<String>,
}

/// Código SQLSTATE do erro do banco, se houver.
fn sqlstate(e: &sqlx::Error) -> Option<String> {
    e.as_database_error()
        .and_then(|d| d.code().map(|c| c.to_string()))
}

async fn criar(
    State(st): State<AppState>,
    user: AuthUser,
    ValidJson(b): ValidJson<CriarBody>,
) -> AppResult<(StatusCode, Json<Categoria>)> {
    let nome = nome_valido(&b.name)?;
    if let Some(c) = &b.color {
        cor_valida(c)?;
    }
    let r = sqlx::query_as::<_, Categoria>(&(format!(
        "insert into money_categories (loginhub_id, name, type, color) values ($1, $2, $3::money_category_type, $4) returning {COLS}"
    )))
    .bind(user.loginhub_id)
    .bind(nome)
    .bind(b.kind.as_str())
    .bind(b.color)
    .fetch_one(&st.db)
    .await;
    match r {
        Ok(row) => Ok((StatusCode::CREATED, Json(row))),
        Err(e) if sqlstate(&e).as_deref() == Some("23505") => {
            Err(AppError::conflict("duplicate_category"))
        }
        Err(e) => Err(e.into()),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AtualizarBody {
    #[serde(default, deserialize_with = "so_presente")]
    name: Option<String>,
    #[serde(default, rename = "type", deserialize_with = "so_presente")]
    kind: Option<Tipo>,
    #[serde(default, deserialize_with = "so_presente")]
    color: Option<String>,
}

async fn atualizar(
    State(st): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
    ValidJson(b): ValidJson<AtualizarBody>,
) -> AppResult<Json<Categoria>> {
    let nome = b.name.as_deref().map(nome_valido).transpose()?;
    if let Some(c) = &b.color {
        cor_valida(c)?;
    }
    let id = uuid_ou_500(&id)?;
    // Só os campos presentes entram no UPDATE; sem nenhum, o drizzle lança "No values to set" (500).
    let mut sets: Vec<String> = vec![];
    let mut n = 3;
    for (campo, cast, presente) in [
        ("name", "", nome.is_some()),
        ("type", "::money_category_type", b.kind.is_some()),
        ("color", "", b.color.is_some()),
    ] {
        if presente {
            sets.push(format!("{campo} = ${n}{cast}"));
            n += 1;
        }
    }
    if sets.is_empty() {
        return Err(AppError::Internal(anyhow::anyhow!("No values to set")));
    }
    let sql = format!(
        "update money_categories set {} where id = $1 and loginhub_id = $2 returning {COLS}",
        sets.join(", ")
    );
    let mut q = sqlx::query_as::<_, Categoria>(&(sql))
        .bind(id)
        .bind(user.loginhub_id);
    if let Some(v) = nome {
        q = q.bind(v);
    }
    if let Some(v) = b.kind {
        q = q.bind(v.as_str());
    }
    if let Some(v) = b.color {
        q = q.bind(v);
    }
    q.fetch_optional(&st.db)
        .await?
        .map(Json)
        .ok_or_else(AppError::not_found)
}

async fn apagar(db: &PgPool, loginhub_id: i32, id: Uuid) -> Result<u64, sqlx::Error> {
    sqlx::query("delete from money_categories where id = $1 and loginhub_id = $2")
        .bind(id)
        .bind(loginhub_id)
        .execute(db)
        .await
        .map(|r| r.rows_affected())
}

async fn remover(
    State(st): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
) -> AppResult<StatusCode> {
    let id = uuid_ou_500(&id)?;
    match apagar(&st.db, user.loginhub_id, id).await {
        Ok(0) => Err(AppError::not_found()),
        Ok(_) => Ok(StatusCode::NO_CONTENT),
        // FK: a categoria ainda tem lançamentos.
        Err(e) if sqlstate(&e).as_deref() == Some("23503") => {
            Err(AppError::conflict("category_in_use"))
        }
        Err(e) => Err(e.into()),
    }
}
