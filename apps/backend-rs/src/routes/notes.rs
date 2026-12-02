//! Notas (ex-NotesAPP): árvore de notas, lixeira, links entre notas e workspaces.

use std::collections::HashMap;
use std::sync::OnceLock;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use regex::Regex;
use serde::Serialize;
use sqlx::{PgPool, Postgres, QueryBuilder};

use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
use crate::notes_models::{CreateNote, Note, ReorderNotes, UpdateNote};
use crate::routes::note_workspaces::ensure_workspace;
use crate::state::AppState;
use crate::util::{non_empty, parse_date, ValidJson};

pub fn router() -> Router<AppState> {
    // As rotas estáticas (`/links`, `/trash`, `/reorder`) convivem com `/{id}`: o
    // Axum prefere o segmento fixo, então não há o problema de ordem do Express.
    Router::new()
        .route("/", get(list).post(create))
        .route("/links", get(links))
        .route("/trash", get(trash))
        .route("/trash/empty", post(empty_trash))
        .route("/reorder", post(reorder))
        .route("/{id}", axum::routing::patch(update).delete(soft_delete))
        .route("/{id}/backlinks", get(backlinks))
        .route("/{id}/restore", post(restore))
        .route("/{id}/permanent", delete(permanent_delete))
}

fn workspace_filter(q: &HashMap<String, String>) -> Option<&String> {
    q.get("workspaceId").filter(|w| !w.is_empty())
}

fn invalid(error: &str, message: &str) -> ApiError {
    ApiError::with_message(StatusCode::BAD_REQUEST, error, message)
}

/// Extrai os ids de notas linkadas do conteúdo HTML (grafo).
fn extract_links(content: &str) -> Vec<String> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r#"(?i)<a[^>]*data-note-id=["']([a-f0-9-]+)["']"#).expect("regex fixa"));
    let mut out: Vec<String> = Vec::new();
    for cap in re.captures_iter(content) {
        let id = cap[1].to_string();
        if !out.contains(&id) {
            out.push(id);
        }
    }
    out
}

async fn owns_workspace(db: &PgPool, owner: &str, id: &str) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT 1 FROM note_workspaces WHERE id = $1 AND user_id = $2)")
        .bind(id)
        .bind(owner)
        .fetch_one(db)
        .await
}

async fn workspace_of_note(db: &PgPool, owner: &str, note_id: &str) -> Result<Option<String>, sqlx::Error> {
    let row: Option<Option<String>> =
        sqlx::query_scalar("SELECT workspace_id FROM notes WHERE id = $1 AND user_id = $2")
            .bind(note_id)
            .bind(owner)
            .fetch_optional(db)
            .await?;
    Ok(row.flatten())
}

/// Workspace onde a nota nasce: o do pai (a sub-árvore nunca se divide), o pedido
/// pelo cliente, ou o primeiro do usuário como último recurso.
async fn resolve_workspace(
    db: &PgPool,
    owner: &str,
    requested: Option<String>,
    parent_id: Option<&str>,
) -> Result<Option<String>, sqlx::Error> {
    if let Some(parent) = parent_id {
        if let Some(inherited) = workspace_of_note(db, owner, parent).await? {
            return Ok(Some(inherited));
        }
    }
    if requested.is_some() {
        return Ok(requested);
    }
    Ok(ensure_workspace(db, owner).await?.into_iter().next().map(|w| w.id))
}

/// Move a nota e TODA a sub-árvore dela para um workspace.
async fn move_subtree(db: &PgPool, owner: &str, note_id: &str, workspace_id: &str) -> Result<(), sqlx::Error> {
    sqlx::query(
        "WITH RECURSIVE sub AS (
           SELECT id FROM notes WHERE id = $1 AND user_id = $2
           UNION ALL
           SELECT n.id FROM notes n JOIN sub ON n.parent_id = sub.id
         )
         UPDATE notes SET workspace_id = $3 WHERE user_id = $2 AND id IN (SELECT id FROM sub)",
    )
    .bind(note_id)
    .bind(owner)
    .bind(workspace_id)
    .execute(db)
    .await?;
    Ok(())
}

/// Valida um `parent_id` proposto: o pai existe, é do usuário, não é a própria
/// nota e não cria ciclo (não pode ser descendente dela). `Some(msg)` = inválido.
async fn validate_parent(
    db: &PgPool,
    owner: &str,
    parent_id: &str,
    self_id: Option<&str>,
) -> Result<Option<&'static str>, sqlx::Error> {
    if self_id == Some(parent_id) {
        return Ok(Some("a nota não pode ser pai de si mesma"));
    }
    let mut current = Some(parent_id.to_string());
    let mut seen: Vec<String> = Vec::new();
    while let Some(id) = current {
        if seen.contains(&id) {
            break; // proteção contra dado já cíclico
        }
        seen.push(id.clone());
        let row: Option<Option<String>> =
            sqlx::query_scalar("SELECT parent_id FROM notes WHERE id = $1 AND user_id = $2")
                .bind(&id)
                .bind(owner)
                .fetch_optional(db)
                .await?;
        let Some(parent_of_current) = row else { return Ok(Some("nota pai inexistente")) };
        if self_id == Some(id.as_str()) {
            return Ok(Some("movimento criaria um ciclo na árvore"));
        }
        current = parent_of_current;
    }
    Ok(None)
}

async fn next_order(db: &PgPool, owner: &str, parent_id: Option<&str>, workspace_id: Option<&str>) -> Result<i32, sqlx::Error> {
    // Notas raiz são ordenadas dentro do próprio workspace.
    let max: Option<i32> = sqlx::query_scalar(
        r#"SELECT MAX("order") FROM notes
           WHERE user_id = $1
             AND (($2::text IS NULL AND parent_id IS NULL) OR parent_id = $2)
             AND ($2::text IS NOT NULL OR $3::text IS NULL OR workspace_id = $3)"#,
    )
    .bind(owner)
    .bind(parent_id)
    .bind(workspace_id)
    .fetch_one(db)
    .await?;
    Ok(max.map_or(0, |m| m + 1))
}

/// Substitui os links de saída da nota pelos achados no conteúdo; só entram alvos
/// que existem e são do mesmo usuário (a FK recusaria o resto).
async fn sync_links(db: &PgPool, owner: &str, note_id: &str, content: Option<&str>) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM note_links WHERE source_note_id = $1").bind(note_id).execute(db).await?;
    let targets = extract_links(content.unwrap_or(""));
    if !targets.is_empty() {
        sqlx::query(
            "INSERT INTO note_links (source_note_id, target_note_id)
             SELECT $1, id FROM notes WHERE id = ANY($2) AND user_id = $3 ON CONFLICT DO NOTHING",
        )
        .bind(note_id)
        .bind(&targets)
        .bind(owner)
        .execute(db)
        .await?;
    }
    Ok(())
}

fn parse_remind(raw: Option<&str>) -> ApiResult<Option<DateTime<Utc>>> {
    match raw.filter(|s| !s.is_empty()) {
        None => Ok(None),
        Some(s) => parse_date(s)
            .map(|d| Some(d.and_utc()))
            .ok_or_else(|| ApiError::bad_request(format!("data inválida: {s}"))),
    }
}

async fn list(
    State(st): State<AppState>,
    user: AuthUser,
    Query(q): Query<HashMap<String, String>>,
) -> ApiResult<Json<Vec<Note>>> {
    let rows = sqlx::query_as::<_, Note>(
        r#"SELECT * FROM notes WHERE user_id = $1 AND deleted_at IS NULL AND ($2::text IS NULL OR workspace_id = $2)
           ORDER BY "order" ASC, updated_at DESC"#,
    )
    .bind(user.owner_id())
    .bind(workspace_filter(&q))
    .fetch_all(&st.db)
    .await?;
    Ok(Json(rows))
}

#[derive(Debug, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
struct Edge {
    source_note_id: String,
    target_note_id: String,
}

/// Arestas do grafo de todas as notas vivas do usuário.
async fn links(State(st): State<AppState>, user: AuthUser) -> ApiResult<Json<Vec<Edge>>> {
    let rows = sqlx::query_as::<_, Edge>(
        "SELECT l.source_note_id, l.target_note_id FROM note_links l
         JOIN notes n ON n.id = l.source_note_id WHERE n.user_id = $1 AND n.deleted_at IS NULL",
    )
    .bind(user.owner_id())
    .fetch_all(&st.db)
    .await?;
    Ok(Json(rows))
}

#[derive(Debug, Serialize, sqlx::FromRow)]
struct Backlink {
    id: String,
    title: String,
    icon: Option<String>,
}

/// Notas que referenciam a nota atual.
async fn backlinks(State(st): State<AppState>, user: AuthUser, Path(id): Path<String>) -> ApiResult<Json<Vec<Backlink>>> {
    let rows = sqlx::query_as::<_, Backlink>(
        "SELECT n.id, n.title, n.icon FROM notes n JOIN note_links l ON l.source_note_id = n.id
         WHERE l.target_note_id = $1 AND n.user_id = $2 AND n.deleted_at IS NULL ORDER BY n.updated_at",
    )
    .bind(id)
    .bind(user.owner_id())
    .fetch_all(&st.db)
    .await?;
    Ok(Json(rows))
}

/// Lixeira (soft-deleted), mais recentes primeiro.
async fn trash(
    State(st): State<AppState>,
    user: AuthUser,
    Query(q): Query<HashMap<String, String>>,
) -> ApiResult<Json<Vec<Note>>> {
    let rows = sqlx::query_as::<_, Note>(
        "SELECT * FROM notes WHERE user_id = $1 AND deleted_at IS NOT NULL AND ($2::text IS NULL OR workspace_id = $2)
         ORDER BY deleted_at DESC",
    )
    .bind(user.owner_id())
    .bind(workspace_filter(&q))
    .fetch_all(&st.db)
    .await?;
    Ok(Json(rows))
}

async fn create(
    State(st): State<AppState>,
    user: AuthUser,
    ValidJson(b): ValidJson<CreateNote>,
) -> ApiResult<(StatusCode, Json<Note>)> {
    if b.title.is_empty() || b.title.chars().count() > 255 {
        return Err(ApiError::bad_request("title deve ter de 1 a 255 caracteres"));
    }
    if b.cover_position_y.is_some_and(|y| !(0..=100).contains(&y)) {
        return Err(ApiError::bad_request("coverPositionY fora de 0..100"));
    }
    let owner = user.owner_id();
    let parent_id = non_empty(b.parent_id.clone());
    let remind_at = parse_remind(b.remind_at.as_deref())?;

    if let Some(parent) = parent_id.as_deref() {
        if let Some(msg) = validate_parent(&st.db, &owner, parent, None).await? {
            return Err(invalid("invalid_parent", msg));
        }
    }
    let requested = non_empty(b.workspace_id.clone());
    if let Some(ws) = requested.as_deref() {
        if !owns_workspace(&st.db, &owner, ws).await? {
            return Err(ApiError::status(StatusCode::BAD_REQUEST, "invalid_workspace"));
        }
    }

    let workspace_id = resolve_workspace(&st.db, &owner, requested, parent_id.as_deref()).await?;
    let order = match b.order {
        Some(o) => o,
        None => next_order(&st.db, &owner, parent_id.as_deref(), workspace_id.as_deref()).await?,
    };
    let id = uuid::Uuid::new_v4().to_string();

    let row = sqlx::query_as::<_, Note>(
        r#"INSERT INTO notes (id, user_id, title, content, folder_id, parent_id, workspace_id, "order", is_evergreen,
                              is_favorite, cover_image, cover_position_y, icon, remind_at)
           VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14) RETURNING *"#,
    )
    .bind(&id)
    .bind(&owner)
    .bind(&b.title)
    .bind(non_empty(b.content.clone()))
    .bind(non_empty(b.folder_id))
    .bind(&parent_id)
    .bind(&workspace_id)
    .bind(order)
    .bind(b.is_evergreen.unwrap_or(false))
    .bind(b.is_favorite.unwrap_or(false))
    .bind(non_empty(b.cover_image))
    .bind(b.cover_position_y.unwrap_or(50))
    .bind(non_empty(b.icon))
    .bind(remind_at)
    .fetch_one(&st.db)
    .await?;

    if b.content.is_some() {
        sync_links(&st.db, &owner, &id, b.content.as_deref()).await?;
    }
    Ok((StatusCode::CREATED, Json(row)))
}

/// Grava a ordem das filhas de um pai (ou da raiz, com `parentId: null`), em
/// transação: ordem pela metade é pior que ordem velha. `user_id` no WHERE: sem
/// ele, saber o id de uma nota alheia bastaria para reordenar a árvore de outra pessoa.
async fn reorder(State(st): State<AppState>, user: AuthUser, ValidJson(b): ValidJson<ReorderNotes>) -> ApiResult<StatusCode> {
    let owner = user.owner_id();
    let mut tx = st.db.begin().await?;
    for (order, id) in b.note_ids.iter().enumerate() {
        sqlx::query(r#"UPDATE notes SET "order" = $1, parent_id = $2 WHERE id = $3 AND user_id = $4"#)
            .bind(order as i32)
            .bind(&b.parent_id)
            .bind(id)
            .bind(&owner)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn update(
    State(st): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
    ValidJson(p): ValidJson<UpdateNote>,
) -> ApiResult<Json<Note>> {
    let owner = user.owner_id();
    if p.title.as_deref().is_some_and(|t| t.is_empty() || t.chars().count() > 255) {
        return Err(ApiError::bad_request("title deve ter de 1 a 255 caracteres"));
    }
    if p.cover_position_y.is_some_and(|y| !(0..=100).contains(&y)) {
        return Err(ApiError::bad_request("coverPositionY fora de 0..100"));
    }
    let remind_at = match &p.remind_at {
        Some(v) => Some(parse_remind(v.as_deref())?),
        None => None,
    };

    if let Some(Some(parent)) = &p.parent_id {
        if !parent.is_empty() {
            if let Some(msg) = validate_parent(&st.db, &owner, parent, Some(&id)).await? {
                return Err(invalid("invalid_parent", msg));
            }
        }
    }

    // Mudou de pai ou de workspace? A nota inteira (com a sub-árvore) muda de
    // workspace: explicitamente, ou herdando o do novo pai.
    let mut target_workspace: Option<String> = None;
    if p.workspace_id.is_some() || p.parent_id.is_some() {
        if let Some(Some(ws)) = p.workspace_id.as_ref().filter(|w| w.as_deref().is_some_and(|s| !s.is_empty())) {
            if !owns_workspace(&st.db, &owner, ws).await? {
                return Err(ApiError::status(StatusCode::BAD_REQUEST, "invalid_workspace"));
            }
            target_workspace = Some(ws.clone());
        } else if let Some(Some(parent)) = &p.parent_id {
            if !parent.is_empty() {
                target_workspace = workspace_of_note(&st.db, &owner, parent).await?;
            }
        }
    }

    let mut qb = QueryBuilder::<Postgres>::new("UPDATE notes SET updated_at = now()");
    if let Some(ws) = &target_workspace {
        qb.push(", workspace_id = ").push_bind(ws.clone());
    }
    if let Some(v) = &p.title {
        qb.push(", title = ").push_bind(v.clone());
    }
    if let Some(v) = &p.content {
        qb.push(", content = ").push_bind(non_empty(v.clone()));
    }
    if let Some(v) = &p.folder_id {
        qb.push(", folder_id = ").push_bind(non_empty(v.clone()));
    }
    if let Some(v) = &p.parent_id {
        qb.push(", parent_id = ").push_bind(non_empty(v.clone()));
    }
    if let Some(v) = p.order {
        qb.push(", \"order\" = ").push_bind(v);
    }
    if let Some(v) = p.is_evergreen {
        qb.push(", is_evergreen = ").push_bind(v);
    }
    if let Some(v) = p.is_favorite {
        qb.push(", is_favorite = ").push_bind(v);
    }
    if let Some(v) = &p.cover_image {
        qb.push(", cover_image = ").push_bind(non_empty(v.clone()));
    }
    if let Some(v) = p.cover_position_y {
        qb.push(", cover_position_y = ").push_bind(v);
    }
    if let Some(v) = &p.icon {
        qb.push(", icon = ").push_bind(non_empty(v.clone()));
    }
    if let Some(v) = remind_at {
        qb.push(", remind_at = ").push_bind(v);
    }
    qb.push(" WHERE id = ").push_bind(id.clone()).push(" AND user_id = ").push_bind(owner.clone());
    qb.push(" RETURNING *");

    let row = qb.build_query_as::<Note>().fetch_optional(&st.db).await?.ok_or_else(ApiError::not_found)?;

    if let Some(content) = &p.content {
        sync_links(&st.db, &owner, &id, content.as_deref()).await?;
    }
    if let Some(ws) = &target_workspace {
        move_subtree(&st.db, &owner, &id, ws).await?;
    }
    Ok(Json(row))
}

/// Move para a LIXEIRA: a nota e TODA a sub-árvore recebem `deleted_at`.
async fn soft_delete(State(st): State<AppState>, user: AuthUser, Path(id): Path<String>) -> ApiResult<StatusCode> {
    sqlx::query(
        "WITH RECURSIVE sub AS (
           SELECT id FROM notes WHERE id = $1 AND user_id = $2
           UNION ALL
           SELECT n.id FROM notes n JOIN sub ON n.parent_id = sub.id
         )
         UPDATE notes SET deleted_at = now(), updated_at = now() WHERE user_id = $2 AND id IN (SELECT id FROM sub)",
    )
    .bind(&id)
    .bind(user.owner_id())
    .execute(&st.db)
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Restaura da lixeira. Se o pai original sumiu ou ainda está na lixeira, a nota
/// volta como raiz (evita ficar invisível pendurada num pai inexistente).
async fn restore(State(st): State<AppState>, user: AuthUser, Path(id): Path<String>) -> ApiResult<Json<Note>> {
    let owner = user.owner_id();
    let mut tx = st.db.begin().await?;
    sqlx::query(
        "WITH RECURSIVE sub AS (
           SELECT id FROM notes WHERE id = $1 AND user_id = $2
           UNION ALL
           SELECT n.id FROM notes n JOIN sub ON n.parent_id = sub.id
         )
         UPDATE notes SET deleted_at = NULL, updated_at = now() WHERE user_id = $2 AND id IN (SELECT id FROM sub)",
    )
    .bind(&id)
    .bind(&owner)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "UPDATE notes SET parent_id = NULL WHERE id = $1 AND user_id = $2 AND parent_id IS NOT NULL
           AND parent_id NOT IN (SELECT id FROM notes WHERE user_id = $2 AND deleted_at IS NULL)",
    )
    .bind(&id)
    .bind(&owner)
    .execute(&mut *tx)
    .await?;
    let row = sqlx::query_as::<_, Note>("SELECT * FROM notes WHERE id = $1 AND user_id = $2")
        .bind(&id)
        .bind(&owner)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(ApiError::not_found)?;
    tx.commit().await?;
    Ok(Json(row))
}

/// Apaga de vez; a FK `parent_id ON DELETE CASCADE` leva junto a sub-árvore.
async fn permanent_delete(State(st): State<AppState>, user: AuthUser, Path(id): Path<String>) -> ApiResult<StatusCode> {
    sqlx::query("DELETE FROM notes WHERE id = $1 AND user_id = $2").bind(id).bind(user.owner_id()).execute(&st.db).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Esvazia a lixeira (restrito ao workspace quando vem `?workspaceId=`).
async fn empty_trash(
    State(st): State<AppState>,
    user: AuthUser,
    Query(q): Query<HashMap<String, String>>,
) -> ApiResult<StatusCode> {
    sqlx::query(
        "DELETE FROM notes WHERE user_id = $1 AND deleted_at IS NOT NULL AND ($2::text IS NULL OR workspace_id = $2)",
    )
    .bind(user.owner_id())
    .bind(workspace_filter(&q))
    .execute(&st.db)
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::extract_links;

    #[test]
    fn extracts_unique_note_links_from_html() {
        let html = r##"<p><a class="x" data-note-id="abc-123">A</a> e <a data-note-id='abc-123'>de novo</a>
                      <a href="#" data-note-id="def-456">B</a><a href="x">sem id</a></p>"##;
        assert_eq!(extract_links(html), vec!["abc-123", "def-456"]);
        assert!(extract_links("").is_empty());
    }
}
