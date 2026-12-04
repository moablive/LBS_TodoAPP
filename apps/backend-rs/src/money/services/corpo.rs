//! Leitura de corpo JSON tolerante, como o `express.json()`: corpo vazio vira `{}`.
use axum::body::Bytes;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::money::error::{AppError, AppResult};

/// Corpo como `Value` (vazio = objeto vazio). JSON malformado vira `validation_error`.
pub fn valor_ou_vazio(b: &Bytes) -> AppResult<Value> {
    if b.iter().all(u8::is_ascii_whitespace) {
        return Ok(Value::Object(Default::default()));
    }
    serde_json::from_slice(b).map_err(|e| AppError::validation(e.to_string()))
}

/// Corpo tipado (vazio = `{}`); falha de estrutura vira `validation_error`.
pub fn tipado_ou_vazio<T: DeserializeOwned>(b: &Bytes) -> AppResult<T> {
    serde_json::from_value(valor_ou_vazio(b)?).map_err(|e| AppError::validation(e.to_string()))
}
