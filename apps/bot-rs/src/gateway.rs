//! Moabinho IA — com `MOABINHOIA_GATEWAY_SECRET`, quem faz o long-polling é o
//! hub (@moabinho_bot). Ele entrega aqui só os updates deste app, por HTTP na
//! rede interna. A resposta sai direto daqui para a API do Telegram.

use std::sync::Arc;

use axum::Router;
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, State};
use axum::http::{HeaderMap, Method, StatusCode};
use axum::routing::any;
use teloxide::types::Update;

use crate::app::App;
use crate::bot::handle_update;

/// Comparação em tempo constante (o segredo não vaza pelo tempo de resposta).
fn confere(recebido: &str, segredo: &str) -> bool {
    let (a, b) = (recebido.as_bytes(), segredo.as_bytes());
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

async fn receber(State(app): State<Arc<App>>, metodo: Method, headers: HeaderMap, corpo: Bytes) -> StatusCode {
    if metodo != Method::POST {
        return StatusCode::NOT_FOUND;
    }
    let recebido = headers
        .get("x-moabinhoia-secret")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let segredo = app.cfg.gateway_secret.as_deref().unwrap_or("");
    if segredo.is_empty() || !confere(recebido, segredo) {
        return StatusCode::UNAUTHORIZED;
    }

    let update: Update = match serde_json::from_slice(&corpo) {
        Ok(u) => u,
        Err(_) => return StatusCode::BAD_REQUEST,
    };

    // Responde já: o hub não espera o handler, que pode levar minutos (áudio, IA).
    tokio::spawn(handle_update(app, update));
    StatusCode::NO_CONTENT
}

pub async fn servir(app: Arc<App>) -> anyhow::Result<()> {
    let porta = app.cfg.gateway_port;
    let rota = Router::new()
        .route("/update", any(receber))
        .layer(DefaultBodyLimit::max(1_000_000))
        .with_state(app);

    let listener = tokio::net::TcpListener::bind(("0.0.0.0", porta)).await?;
    tracing::info!("🧙 recebendo do Moabinho IA na porta {porta}");
    axum::serve(listener, rota).await?;
    Ok(())
}

#[cfg(test)]
mod testes {
    use super::confere;

    #[test]
    fn compara_segredos() {
        assert!(confere("abc", "abc"));
        assert!(!confere("abc", "abd"));
        assert!(!confere("abc", "abcd"));
        assert!(!confere("", "abc"));
    }
}
