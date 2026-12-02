//! Erro de API: corpo JSON pequeno, sem vazar detalhe interno.

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::{json, Value};

#[derive(Debug)]
pub enum ApiError {
    /// Status + corpo JSON arbitrário (compatível com os corpos do backend antigo).
    Body(StatusCode, Value),
    Internal(String),
}

pub type ApiResult<T> = Result<T, ApiError>;

impl ApiError {
    pub fn status(status: StatusCode, error: &str) -> Self {
        Self::Body(status, json!({ "error": error }))
    }
    pub fn with_message(status: StatusCode, error: &str, message: &str) -> Self {
        Self::Body(status, json!({ "error": error, "message": message }))
    }
    pub fn unauthorized() -> Self {
        Self::status(StatusCode::UNAUTHORIZED, "unauthorized")
    }
    pub fn not_found() -> Self {
        Self::status(StatusCode::NOT_FOUND, "not_found")
    }
    pub fn bad_request(msg: impl Into<String>) -> Self {
        Self::Body(
            StatusCode::BAD_REQUEST,
            json!({ "error": "validation_error", "message": msg.into() }),
        )
    }
    pub fn internal(e: impl std::fmt::Display) -> Self {
        Self::Internal(e.to_string())
    }
}

impl From<sqlx::Error> for ApiError {
    fn from(e: sqlx::Error) -> Self {
        // 23503 = chave estrangeira: o cliente apontou para um grupo/calendário
        // que não existe. É erro de quem chamou, não do servidor.
        if let sqlx::Error::Database(db) = &e {
            match db.code().as_deref() {
                Some("23503") => return Self::bad_request("referência inexistente"),
                // 22001 = texto maior que a coluna aceita (ids são varchar curtos no banco real).
                Some("22001") => return Self::bad_request("valor longo demais"),
                _ => {}
            }
        }
        Self::Internal(format!("db: {e}"))
    }
}

impl From<reqwest::Error> for ApiError {
    fn from(e: reqwest::Error) -> Self {
        Self::Internal(format!("http: {e}"))
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        match self {
            Self::Body(status, body) => (status, Json(body)).into_response(),
            Self::Internal(detail) => {
                tracing::error!(error = %detail, "erro interno");
                (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": "internal_error" })))
                    .into_response()
            }
        }
    }
}
