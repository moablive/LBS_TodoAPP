//! Erro de rota com o mesmo formato de resposta do Express: `{ "error": "<codigo>" }`.
use axum::{
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::{json, Value};

#[derive(Debug)]
pub enum AppError {
    /// Resposta já pronta (status + corpo JSON).
    Json(StatusCode, Value),
    /// Falha inesperada: vira 500 `internal_error`, o detalhe só vai para o log.
    Internal(anyhow::Error),
}

pub type AppResult<T> = Result<T, AppError>;

impl AppError {
    pub fn code(status: StatusCode, code: &str) -> Self {
        Self::Json(status, json!({ "error": code }))
    }
    pub fn bad_request(code: &str) -> Self {
        Self::code(StatusCode::BAD_REQUEST, code)
    }
    pub fn unauthorized() -> Self {
        Self::code(StatusCode::UNAUTHORIZED, "unauthorized")
    }
    pub fn forbidden(code: &str) -> Self {
        Self::code(StatusCode::FORBIDDEN, code)
    }
    pub fn not_found() -> Self {
        Self::code(StatusCode::NOT_FOUND, "not_found")
    }
    pub fn conflict(code: &str) -> Self {
        Self::code(StatusCode::CONFLICT, code)
    }
    /// Igual ao `validation_error` do middleware `validate` do Express.
    pub fn validation(mensagem: impl Into<String>) -> Self {
        Self::Json(
            StatusCode::BAD_REQUEST,
            json!({ "error": "validation_error", "issues": { "formErrors": [mensagem.into()], "fieldErrors": {} } }),
        )
    }
}

impl<E: Into<anyhow::Error>> From<E> for AppError {
    fn from(e: E) -> Self {
        Self::Internal(e.into())
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        match self {
            Self::Json(status, body) => (status, Json(body)).into_response(),
            Self::Internal(e) => {
                tracing::error!("erro interno: {e:#}");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(json!({ "error": "internal_error" })),
                )
                    .into_response()
            }
        }
    }
}
