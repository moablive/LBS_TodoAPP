use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use sqlx::PgPool;

use crate::config::Config;

/// Piso de sessão conhecido de um usuário (segundos desde epoch) e até quando vale.
#[derive(Debug, Clone, Copy)]
pub struct CachedFloor {
    pub floor: Option<i64>,
    pub expires: Instant,
}

#[derive(Clone)]
pub struct AppState {
    pub db: PgPool,
    pub config: Arc<Config>,
    pub http: reqwest::Client,
    pub floors: Arc<Mutex<HashMap<String, CachedFloor>>>,
}

impl AppState {
    pub fn new(db: PgPool, config: Config) -> Self {
        let http = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(15))
            .user_agent("TodoAPP-backend/1.0")
            .build()
            .expect("cliente HTTP");
        Self {
            db,
            config: Arc::new(config),
            http,
            floors: Arc::new(Mutex::new(HashMap::new())),
        }
    }
}
