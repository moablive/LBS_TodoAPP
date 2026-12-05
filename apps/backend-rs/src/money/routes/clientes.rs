//! Porta de `routes/clientes.ts`: cadastro PÚBLICO de clientes da página /assine (só grava).
//! Proteções preservadas: limite por IP (20 por 15 min, em memória) e dígitos verificadores de CPF/CNPJ.
use std::{
    collections::HashMap,
    sync::{LazyLock, Mutex},
    time::{Duration, Instant},
};

use axum::{
    extract::State,
    http::{HeaderMap, StatusCode},
    routing::post,
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::{
    money::error::{AppError, AppResult},
    money::validate::ValidJson,
    state::AppState,
};

pub fn router() -> Router<AppState> {
    Router::new().route("/", post(cadastrar))
}

// ── CPF / CNPJ ───────────────────────────────────────────────────────────────
fn repetido(d: &[u32]) -> bool {
    d.iter().all(|x| *x == d[0])
}

fn cpf_valido(d: &[u32]) -> bool {
    if d.len() != 11 || repetido(d) {
        return false;
    }
    let digito = |ate: usize| {
        let soma: u32 = (0..ate).map(|i| d[i] * (ate as u32 + 1 - i as u32)).sum();
        let resto = (soma * 10) % 11;
        if resto == 10 {
            0
        } else {
            resto
        }
    };
    digito(9) == d[9] && digito(10) == d[10]
}

fn cnpj_valido(d: &[u32]) -> bool {
    if d.len() != 14 || repetido(d) {
        return false;
    }
    let digito = |ate: usize| {
        let pesos: &[u32] = if ate == 12 {
            &[5, 4, 3, 2, 9, 8, 7, 6, 5, 4, 3, 2]
        } else {
            &[6, 5, 4, 3, 2, 9, 8, 7, 6, 5, 4, 3, 2]
        };
        let soma: u32 = (0..ate).map(|i| d[i] * pesos[i]).sum();
        let resto = soma % 11;
        if resto < 2 {
            0
        } else {
            11 - resto
        }
    };
    digito(12) == d[12] && digito(13) == d[13]
}

// ── Limite por IP ────────────────────────────────────────────────────────────
const JANELA: Duration = Duration::from_secs(15 * 60);
const MAX_POR_JANELA: u32 = 20;
static BALDES: LazyLock<Mutex<HashMap<String, (u32, Instant)>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn passou_do_limite(ip: &str) -> bool {
    let agora = Instant::now();
    let Ok(mut b) = BALDES.lock() else {
        return false;
    };
    if b.len() > 2000 {
        b.retain(|_, (_, expira)| *expira > agora);
    }
    match b.get_mut(ip) {
        Some((n, expira)) if *expira > agora => {
            *n += 1;
            *n > MAX_POR_JANELA
        }
        _ => {
            b.insert(ip.to_string(), (1, agora + JANELA));
            false
        }
    }
}

/// IP real: o nginx do front carimba `X-Real-IP` / `X-Forwarded-For` (a Cloudflare manda `CF-Connecting-IP`).
fn ip_do_cliente(h: &HeaderMap) -> String {
    let get = |n: &str| h.get(n).and_then(|v| v.to_str().ok());
    let bruto = get("cf-connecting-ip")
        .or_else(|| get("x-real-ip"))
        .unwrap_or_else(|| {
            get("x-forwarded-for")
                .unwrap_or("")
                .split(',')
                .next()
                .unwrap_or("")
        });
    bruto.trim().to_string()
}

// ── Validação do corpo (zod `clienteSchema`, não estrito: campos extras são ignorados) ──
fn len16(s: &str) -> usize {
    s.encode_utf16().count()
}

/// Formato de e-mail do zod v3 (sem lookahead): sem ponto inicial/duplo, domínio com TLD alfabético.
fn email_valido(e: &str) -> bool {
    let Some((local, dominio)) = e.rsplit_once('@') else {
        return false;
    };
    let local_ok = !local.is_empty()
        && !local.starts_with('.')
        && !e.contains("..")
        && local
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_'+-.".contains(c))
        && local
            .chars()
            .last()
            .is_some_and(|c| c.is_ascii_alphanumeric() || "_+-".contains(c));
    let labels: Vec<&str> = dominio.split('.').collect();
    let dom_ok = labels.len() >= 2
        && labels[..labels.len() - 1].iter().all(|l| {
            l.chars().next().is_some_and(|c| c.is_ascii_alphanumeric())
                && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        })
        && labels
            .last()
            .is_some_and(|t| t.len() >= 2 && t.chars().all(|c| c.is_ascii_alphabetic()));
    local_ok && dom_ok
}

fn pedido_valido(p: &str) -> bool {
    let Some(r) = p.strip_prefix("LH-") else {
        return false;
    };
    let Some((n, h)) = r.split_once('-') else {
        return false;
    };
    !n.is_empty()
        && n.bytes().all(|b| b.is_ascii_digit())
        && (8..=48).contains(&h.len())
        && h.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

#[derive(Deserialize)]
struct ClienteBody {
    nome: String,
    email: String,
    #[serde(default)]
    telefone: Option<String>,
    documento: String,
    #[serde(default)]
    afiliado: Option<String>,
    #[serde(default)]
    pedido: Option<String>,
    /// Módulos escolhidos na página de venda (`tarefas`, `notas`, `email`, `dinheiro`).
    #[serde(default)]
    modulos: Option<Vec<String>>,
    /// `mensal` ou `anual`.
    #[serde(default)]
    ciclo: Option<String>,
}

const MODULOS_VALIDOS: [&str; 4] = ["tarefas", "notas", "email", "dinheiro"];

struct Cliente {
    nome: String,
    email: String,
    telefone: Option<String>,
    documento: String,
    afiliado: Option<String>,
    pedido: Option<String>,
    modulos: Option<Vec<String>>,
    ciclo: Option<String>,
}

fn validar(b: ClienteBody) -> AppResult<Cliente> {
    let erro = |m: &str| AppError::validation(m.to_string());
    let nome = b.nome.trim().to_string();
    if !(2..=255).contains(&len16(&nome)) {
        return Err(erro("nome inválido"));
    }
    let email = b.email.trim().to_lowercase();
    if !email_valido(&email) || len16(&email) > 255 {
        return Err(erro("email inválido"));
    }
    let telefone = b.telefone.map(|t| t.trim().to_string());
    if telefone.as_deref().is_some_and(|t| len16(t) > 30) {
        return Err(erro("telefone inválido"));
    }
    let documento = b.documento.trim().to_string();
    if len16(&documento) > 20 {
        return Err(erro("documento inválido"));
    }
    let afiliado = b.afiliado.map(|a| a.trim().to_string());
    if afiliado.as_deref().is_some_and(|a| len16(a) > 40) {
        return Err(erro("afiliado inválido"));
    }
    let pedido = b.pedido.map(|p| p.trim().to_string());
    if pedido.as_deref().is_some_and(|p| !pedido_valido(p)) {
        return Err(erro("pedido inválido"));
    }
    let modulos = match b.modulos {
        None => None,
        Some(m) => {
            let mut limpos: Vec<String> = m.into_iter().map(|x| x.trim().to_lowercase()).collect();
            limpos.sort();
            limpos.dedup();
            if limpos.is_empty() || limpos.iter().any(|x| !MODULOS_VALIDOS.contains(&x.as_str())) {
                return Err(erro("módulos inválidos"));
            }
            Some(limpos)
        }
    };
    let ciclo = match b.ciclo.map(|c| c.trim().to_lowercase()) {
        None => None,
        Some(c) if c == "mensal" || c == "anual" => Some(c),
        Some(_) => return Err(erro("ciclo inválido")),
    };
    Ok(Cliente {
        nome,
        email,
        telefone,
        documento,
        afiliado,
        pedido,
        modulos,
        ciclo,
    })
}

async fn cadastrar(
    State(st): State<AppState>,
    headers: HeaderMap,
    ValidJson(body): ValidJson<ClienteBody>,
) -> AppResult<(StatusCode, Json<Value>)> {
    let c = validar(body)?;
    if passou_do_limite(&ip_do_cliente(&headers)) {
        return Err(AppError::Json(
            StatusCode::TOO_MANY_REQUESTS,
            json!({ "error": "muitas_tentativas", "message": "Muitas tentativas. Aguarde alguns minutos." }),
        ));
    }
    let documento: String = c.documento.chars().filter(char::is_ascii_digit).collect();
    let digitos: Vec<u32> = documento.chars().filter_map(|ch| ch.to_digit(10)).collect();
    let tipo = if documento.len() == 14 { "cnpj" } else { "cpf" };
    let ok = if tipo == "cpf" {
        cpf_valido(&digitos)
    } else {
        cnpj_valido(&digitos)
    };
    if !ok {
        return Err(AppError::Json(
            StatusCode::BAD_REQUEST,
            json!({ "error": "documento_invalido", "message": "CPF ou CNPJ inválido. Confira os números." }),
        ));
    }
    let telefone: String = c
        .telefone
        .unwrap_or_default()
        .chars()
        .filter(char::is_ascii_digit)
        .take(20)
        .collect();
    let telefone = (!telefone.is_empty()).then_some(telefone);
    let afiliado = c.afiliado.filter(|a| !a.is_empty());

    // Um cadastro por e-mail: quem volta ao formulário atualiza o que digitou. O `pedido` só é
    // gravado quando vem — a primeira chamada, sem ele, não apaga a referência de uma assinatura anterior.
    sqlx::query(
        "insert into money_clientes (email, nome, telefone, documento, tipo_documento, afiliado, pedido, modulos, ciclo, updated_at)
         values ($1, $2, $3, $4, $5, $6, $7, $8, $9, now())
         on conflict (email) do update set nome = excluded.nome, telefone = excluded.telefone, documento = excluded.documento,
           tipo_documento = excluded.tipo_documento, afiliado = excluded.afiliado, updated_at = now(),
           pedido = coalesce(excluded.pedido, money_clientes.pedido),
           modulos = coalesce(excluded.modulos, money_clientes.modulos), ciclo = coalesce(excluded.ciclo, money_clientes.ciclo)",
    )
    .bind(&c.email)
    .bind(&c.nome)
    .bind(telefone)
    .bind(&documento)
    .bind(tipo)
    .bind(afiliado)
    .bind(c.pedido.filter(|p| !p.is_empty()))
    .bind(c.modulos)
    .bind(c.ciclo)
    .execute(&st.db)
    .await?;
    Ok((StatusCode::CREATED, Json(json!({ "ok": true }))))
}
