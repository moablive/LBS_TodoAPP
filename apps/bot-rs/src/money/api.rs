//! Cliente HTTP do back-end financeiro do TodoAPP (porte de `utils/api.ts` do bot do MoneyAPP).
//!
//! Duas famílias de rota, as duas com a `BOT_SERVICE_KEY` em `x-api-key`:
//! - usuário (`/money/transactions`, `/money/categories`…): o bot age em nome do dono com `x-user-id`
//!   (delegação legada do back-end, atrás de `ALLOW_LEGACY_BOT_DELEGATION`, ligada por padrão);
//! - bot (`/bot/money/*`): o usuário vai em `?loginhubId=` (id do TodoAPP no LoginHUB app 4).
//!
//! `backend_api_url` já termina em `/api` (ex.: `http://todoapp_backend:3000/api`).

use crate::config::Config;
use reqwest::{Client, Method};
use serde_json::{Value, json};

/// Erro de uma chamada ao back-end.
#[derive(Debug)]
pub struct ApiError {
    pub status: u16,
    pub body: Value,
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "HTTP {}: {}", self.status, self.body)
    }
}

impl std::error::Error for ApiError {}

pub type ApiResult<T> = Result<T, anyhow::Error>;

/// Número a partir de JSON (aceita número ou string numérica, como o `Number()` do JS).
pub fn num(v: &Value) -> f64 {
    match v {
        Value::Number(n) => n.as_f64().unwrap_or(f64::NAN),
        Value::String(s) => {
            let t = s.trim();
            if t.is_empty() {
                0.0
            } else {
                t.parse::<f64>().unwrap_or(f64::NAN)
            }
        }
        Value::Null => 0.0,
        Value::Bool(b) => f64::from(u8::from(*b)),
        _ => f64::NAN,
    }
}

/// Texto de um campo JSON (número vira texto, como em template literal).
pub fn texto(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

pub struct Api {
    base: String,
    key: String,
    http: Client,
}

impl Api {
    pub fn new(cfg: &Config, http: Client) -> Self {
        Api {
            base: cfg.backend_api_url.trim_end_matches('/').to_string(),
            key: cfg.bot_service_key.clone(),
            http,
        }
    }

    // ---------------------------------------------------------------- rotas de usuário (/money/*)

    async fn request(&self, method: Method, path: &str, loginhub_id: &str, body: Option<&Value>) -> ApiResult<Value> {
        let mut rb = self
            .http
            .request(method, format!("{}/money{path}", self.base))
            .header("x-api-key", &self.key)
            .header("x-user-id", loginhub_id);
        if let Some(b) = body {
            rb = rb.json(b);
        }
        let res = rb.send().await?;
        let status = res.status();
        if !status.is_success() {
            let corpo: Value = res.json().await.unwrap_or(Value::Null);
            return Err(anyhow::anyhow!("HTTP {}: {}", status.as_u16(), corpo));
        }
        if status.as_u16() == 204 {
            return Ok(Value::Null);
        }
        Ok(res.json().await?)
    }

    pub async fn get(&self, path: &str, id: &str) -> ApiResult<Value> {
        self.request(Method::GET, path, id, None).await
    }
    pub async fn post(&self, path: &str, id: &str, body: &Value) -> ApiResult<Value> {
        self.request(Method::POST, path, id, Some(body)).await
    }
    pub async fn patch(&self, path: &str, id: &str, body: &Value) -> ApiResult<Value> {
        self.request(Method::PATCH, path, id, Some(body)).await
    }
    pub async fn delete(&self, path: &str, id: &str) -> ApiResult<Value> {
        self.request(Method::DELETE, path, id, None).await
    }

    // ---------------------------------------------------------------- rotas /bot/* (serviço)

    async fn bot_req(&self, method: Method, path: &str, body: Option<Value>) -> Result<Value, ApiError> {
        let mut rb = self
            .http
            .request(method, format!("{}/bot/money{path}", self.base))
            .header("x-api-key", &self.key);
        if let Some(b) = body {
            rb = rb.json(&b);
        }
        let res = rb.send().await.map_err(|e| ApiError {
            status: 0,
            body: json!({ "message": e.to_string() }),
        })?;
        let status = res.status().as_u16();
        if !(200..300).contains(&status) {
            let corpo: Value = res.json().await.unwrap_or(Value::Null);
            return Err(ApiError { status, body: corpo });
        }
        res.json().await.map_err(|e| ApiError {
            status,
            body: json!({ "message": e.to_string() }),
        })
    }

    /// `None` quando o Telegram não está vinculado (404).
    pub async fn user_id_by_telegram(&self, telegram_id: &str) -> Result<Option<String>, ApiError> {
        match self
            .bot_req(Method::GET, &format!("/users/by-telegram/{telegram_id}"), None)
            .await
        {
            Ok(v) => Ok(v.get("id").filter(|i| !i.is_null()).map(texto)),
            Err(e) if e.status == 404 => Ok(None),
            Err(e) => Err(e),
        }
    }

    pub async fn all_bot_users(&self) -> Result<Vec<Value>, ApiError> {
        let v = self.bot_req(Method::GET, "/users/all", None).await?;
        Ok(v.as_array().cloned().unwrap_or_default())
    }

    pub async fn summary_by_category(&self, id: &str, tipo: &str) -> Result<Vec<Value>, ApiError> {
        let v = self
            .bot_req(
                Method::GET,
                &format!("/summaries/by-category?loginhubId={id}&type={tipo}"),
                None,
            )
            .await?;
        Ok(v.as_array().cloned().unwrap_or_default())
    }

    pub async fn transactions_by_category(&self, id: &str, categoria: &str) -> Result<Value, ApiError> {
        self.bot_req(
            Method::GET,
            &format!("/categories/{categoria}/transactions?loginhubId={id}"),
            None,
        )
        .await
    }

    pub async fn all_summaries(&self, id: &str) -> Result<Vec<Value>, ApiError> {
        let v = self
            .bot_req(Method::GET, &format!("/summaries/all?loginhubId={id}"), None)
            .await?;
        Ok(v.as_array().cloned().unwrap_or_default())
    }

    pub async fn recent_without_receipt(&self, id: &str, limit: u32) -> Result<Vec<Value>, ApiError> {
        let v = self
            .bot_req(
                Method::GET,
                &format!("/transactions/no-receipt?loginhubId={id}&limit={limit}"),
                None,
            )
            .await?;
        Ok(v.as_array().cloned().unwrap_or_default())
    }

    pub async fn dashboard_summary(&self, id: &str) -> Result<Value, ApiError> {
        self.bot_req(Method::GET, &format!("/dashboard/summary?loginhubId={id}"), None)
            .await
    }

    pub async fn accounts_summary(&self, id: &str) -> Result<Vec<Value>, ApiError> {
        let v = self
            .bot_req(Method::GET, &format!("/dashboard/accounts?loginhubId={id}"), None)
            .await?;
        Ok(v.as_array().cloned().unwrap_or_default())
    }

    pub async fn cards_summary(&self, id: &str) -> Result<Vec<Value>, ApiError> {
        let v = self
            .bot_req(Method::GET, &format!("/dashboard/cards?loginhubId={id}"), None)
            .await?;
        Ok(v.as_array().cloned().unwrap_or_default())
    }

    /// O `loginhubId` segue como o back-end o devolveu (número JSON quando numérico).
    pub async fn create_share_link(&self, id: &str, categoria: &str) -> Result<Value, ApiError> {
        let lid: Value = id.parse::<i64>().map(Value::from).unwrap_or_else(|_| Value::from(id));
        self.bot_req(
            Method::POST,
            "/shares",
            Some(json!({ "loginhubId": lid, "categoryId": categoria })),
        )
        .await
    }

    pub async fn loans_summary(&self, id: &str) -> Result<Value, ApiError> {
        self.bot_req(Method::GET, &format!("/loans/summary?loginhubId={id}"), None)
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn num_aceita_string_e_numero() {
        assert_eq!(num(&json!("12.50")), 12.5);
        assert_eq!(num(&json!(3)), 3.0);
        assert_eq!(num(&Value::Null), 0.0);
        assert!(num(&json!("abc")).is_nan());
    }

    #[test]
    fn texto_de_numero() {
        assert_eq!(texto(&json!(12)), "12");
        assert_eq!(texto(&json!("x")), "x");
    }
}
