//! Autenticação do módulo financeiro, em cima da guarda do TodoAPP (`crate::auth`).
//!
//! O usuário é sempre o do TodoAPP (LoginHUB app 4): a sessão é validada por `crate::auth::require_auth`
//! e este módulo só traduz o `AuthUser` de lá para o formato que as rotas financeiras usam.
//! Os "consumidores de serviço" (Conselho Financeiro, OmegaShell: `x-api-key` + `x-user-id` com escopos)
//! vieram do MoneyAPP e continuam existindo; o `x-user-id` deles passa a ser o id do usuário no TodoAPP.
//!
//! Extratores prontos para as rotas:
//! - `AuthUser`      = sessão do usuário (ou consumidor, nas rotas que o aceitam via `auth_or_consumer`)
//! - `BotKey`        = só a chave de serviço do bot, sem usuário
//! - `auth_or_consumer(parts, state, &["calendar.read"])` / `somente_consumidor(parts, state, &[..])`
use axum::extract::{FromRequestParts, Request, State};
use axum::http::request::Parts;
use axum::http::HeaderMap;
use axum::middleware::Next;
use axum::response::Response;
use serde_json::Value;

use crate::error::ApiError;
use crate::money::config;
use crate::money::error::{AppError, AppResult};
use crate::state::AppState;
use crate::util::secure_eq;

#[derive(Clone, Debug)]
pub struct AuthUser {
    pub loginhub_id: i32,
    /// Preenchido quando quem chamou foi um consumidor de serviço (não o usuário web).
    pub consumer: Option<ConsumerInfo>,
}

#[derive(Clone, Debug)]
pub struct ConsumerInfo {
    pub id: String,
    pub scopes: Vec<String>,
}

fn header_str<'a>(h: &'a HeaderMap, nome: &str) -> Option<&'a str> {
    h.get(nome).and_then(|v| v.to_str().ok())
}

fn x_user_id(h: &HeaderMap) -> Option<i32> {
    let v = header_str(h, "x-user-id")?.trim();
    if v.is_empty() {
        return None;
    }
    v.parse::<f64>().ok().filter(|n| n.is_finite())?;
    v.split('.').next()?.parse().ok()
}

fn tem_api_key(h: &HeaderMap) -> bool {
    header_str(h, "x-api-key").is_some_and(|k| !k.is_empty())
}

/// Porteiro de `/api/money/*`: a requisição com `x-api-key` que não é a chave do bot (ou é a do bot com a
/// delegação legada desligada) passa direto, e o extrator do handler valida o consumidor de serviço;
/// todo o resto (Bearer do LoginHUB ou bot legado) cai na guarda do TodoAPP.
pub async fn guarda(
    State(st): State<AppState>,
    mut req: Request,
    next: Next,
) -> Result<Response, ApiError> {
    let h = req.headers();
    if tem_api_key(h) {
        let chave = header_str(h, "x-api-key").unwrap_or_default();
        let eh_bot = st
            .config
            .bot_service_key
            .as_deref()
            .is_some_and(|b| secure_eq(chave, b));
        if eh_bot {
            // O bot do Telegram age pelo usuário (`x-user-id`) só nas rotas do financeiro: aqui a
            // delegação não depende de `ALLOW_LEGACY_BOT_DELEGATION`, que continua valendo no resto da API.
            if crate::auth::came_from_public_edge(h) && !st.config.trust_edge_service_key {
                return Err(ApiError::unauthorized());
            }
            let id = x_user_id(h).ok_or_else(ApiError::unauthorized)?;
            req.extensions_mut().insert(crate::auth::AuthUser {
                login_hub_id: i64::from(id),
            });
            return Ok(next.run(req).await);
        }
        return Ok(next.run(req).await);
    }
    crate::auth::require_auth(State(st), req, next).await
}

/// Usuário da guarda do TodoAPP (extensão posta por `require_auth`).
fn usuario_da_sessao(parts: &Parts) -> AppResult<AuthUser> {
    let u = parts
        .extensions
        .get::<crate::auth::AuthUser>()
        .ok_or_else(AppError::unauthorized)?;
    let id = i32::try_from(u.login_hub_id).map_err(|_| AppError::unauthorized())?;
    Ok(AuthUser {
        loginhub_id: id,
        consumer: None,
    })
}

impl FromRequestParts<AppState> for AuthUser {
    type Rejection = AppError;
    async fn from_request_parts(
        parts: &mut Parts,
        _state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        usuario_da_sessao(parts)
    }
}

/// `requireBotKey`: só a chave de serviço (rotas `/api/bot/money/*`, que agem por `loginhubId` no query/corpo).
pub struct BotKey;

impl FromRequestParts<AppState> for BotKey {
    type Rejection = AppError;
    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let h = &parts.headers;
        if crate::auth::came_from_public_edge(h) && !state.config.trust_edge_service_key {
            return Err(AppError::unauthorized());
        }
        match (
            header_str(h, "x-api-key"),
            state.config.bot_service_key.as_deref(),
        ) {
            (Some(k), Some(esperada)) if secure_eq(k, esperada) => Ok(Self),
            _ => Err(AppError::unauthorized()),
        }
    }
}

// ---------------------------------------------------------------- consumidores de serviço

struct Consumer {
    id: String,
    secret: String,
    scopes: Vec<String>,
}

pub const ESCOPOS_CONSELHO_FINANCEIRO: [&str; 2] = ["financas.read", "financas.lancar-pendente"];
pub const ESCOPOS_OMEGASHELL: [&str; 1] = ["perfil.foto"];

fn consumidores(state: &AppState) -> Vec<Consumer> {
    let cfg = config::get();
    let mut lista: Vec<Consumer> = match cfg
        .consumers
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        None => state
            .config
            .bot_service_key
            .iter()
            .map(|k| Consumer {
                id: "internal".into(),
                secret: k.clone(),
                scopes: vec![
                    "calendar.read".into(),
                    "receipt.read".into(),
                    "perfil.foto".into(),
                ],
            })
            .collect(),
        Some(bruto) => bruto
            .split(';')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .filter_map(|seg| {
                let mut p = seg.splitn(3, ':');
                let id = p.next()?.trim().to_string();
                let secret = p.next().unwrap_or("").trim().to_string();
                let scopes = p
                    .next()
                    .unwrap_or("")
                    .split(',')
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect();
                (!id.is_empty() && !secret.is_empty()).then_some(Consumer { id, secret, scopes })
            })
            .collect(),
    };
    if let Some(k) = &cfg.conselho_key {
        lista.push(Consumer {
            id: "conselho-financeiro".into(),
            secret: k.clone(),
            scopes: ESCOPOS_CONSELHO_FINANCEIRO
                .iter()
                .map(|s| s.to_string())
                .collect(),
        });
    }
    if let Some(k) = &cfg.omegashell_key {
        lista.push(Consumer {
            id: "omegashell".into(),
            secret: k.clone(),
            scopes: ESCOPOS_OMEGASHELL.iter().map(|s| s.to_string()).collect(),
        });
    }
    lista
}

/// A conta consente ser lida pelo consumidor? (`money_user_settings.settings.leitoresExternos`)
async fn conta_consente(state: &AppState, loginhub_id: i32, consumer_id: &str) -> AppResult<bool> {
    let row: Option<(Value,)> =
        sqlx::query_as("select settings from money_user_settings where loginhub_id = $1")
            .bind(loginhub_id)
            .fetch_optional(&state.db)
            .await?;
    Ok(row
        .and_then(|(s,)| {
            s.get("leitoresExternos")
                .and_then(Value::as_array)
                .map(|a| a.iter().any(|x| x == consumer_id))
        })
        .unwrap_or(false))
}

async fn resolver_consumidor(
    parts: &Parts,
    state: &AppState,
    escopos: &[&str],
) -> AppResult<(Consumer, i32)> {
    let h = &parts.headers;
    let Some(api_key) = header_str(h, "x-api-key").filter(|k| !k.is_empty()) else {
        return Err(AppError::unauthorized());
    };
    if crate::auth::came_from_public_edge(h) && !state.config.trust_edge_service_key {
        return Err(AppError::unauthorized());
    }
    let Some(consumer) = consumidores(state)
        .into_iter()
        .find(|c| secure_eq(&c.secret, api_key))
    else {
        return Err(AppError::unauthorized());
    };
    if !escopos
        .iter()
        .all(|s| consumer.scopes.iter().any(|c| c == s))
    {
        return Err(AppError::forbidden("forbidden_scope"));
    }
    let Some(id) = x_user_id(h) else {
        return Err(AppError::unauthorized());
    };
    Ok((consumer, id))
}

/// `authOrConsumer(...escopos)`: sem `x-api-key` vale a sessão do usuário; com ela exige consumidor conhecido + escopo.
pub async fn auth_or_consumer(
    parts: &mut Parts,
    state: &AppState,
    escopos: &[&str],
) -> AppResult<AuthUser> {
    if !tem_api_key(&parts.headers) {
        return usuario_da_sessao(parts);
    }
    let (consumer, id) = resolver_consumidor(parts, state, escopos).await?;
    if !conta_consente(state, id, &consumer.id).await? {
        if !config::get().enforce_consumer_consent {
            tracing::warn!(
                "[consumers] leitura cross-app sem consentimento: consumer={} loginhubId={id} (permitida; ENFORCE_CONSUMER_CONSENT desligado)",
                consumer.id
            );
        } else {
            return Err(AppError::forbidden("forbidden"));
        }
    }
    Ok(AuthUser {
        loginhub_id: id,
        consumer: Some(ConsumerInfo {
            id: consumer.id,
            scopes: consumer.scopes,
        }),
    })
}

/// `somenteConsumidor(...escopos)`: nunca cai para sessão de usuário; sempre exige consentimento.
pub async fn somente_consumidor(
    parts: &mut Parts,
    state: &AppState,
    escopos: &[&str],
) -> AppResult<AuthUser> {
    let (consumer, id) = resolver_consumidor(parts, state, escopos).await?;
    if !conta_consente(state, id, &consumer.id).await? {
        return Err(AppError::forbidden("sem_consentimento"));
    }
    Ok(AuthUser {
        loginhub_id: id,
        consumer: Some(ConsumerInfo {
            id: consumer.id,
            scopes: consumer.scopes,
        }),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    fn headers(pares: &[(&'static str, &str)]) -> HeaderMap {
        let mut h = HeaderMap::new();
        for (k, v) in pares {
            h.insert(*k, HeaderValue::from_str(v).unwrap());
        }
        h
    }

    #[test]
    fn x_user_id_aceita_inteiro_e_recusa_lixo() {
        assert_eq!(x_user_id(&headers(&[("x-user-id", " 95 ")])), Some(95));
        assert_eq!(x_user_id(&headers(&[("x-user-id", "95.7")])), Some(95));
        assert_eq!(x_user_id(&headers(&[("x-user-id", "abc")])), None);
        assert_eq!(x_user_id(&headers(&[("x-user-id", "")])), None);
        assert_eq!(x_user_id(&headers(&[])), None);
    }

    #[test]
    fn api_key_vazia_nao_conta() {
        assert!(tem_api_key(&headers(&[("x-api-key", "k")])));
        assert!(!tem_api_key(&headers(&[("x-api-key", "")])));
        assert!(!tem_api_key(&headers(&[])));
    }
}
