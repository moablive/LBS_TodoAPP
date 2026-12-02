use axum::middleware::from_fn_with_state;
use axum::Router;

use crate::auth::{require_auth, require_bot_key};
use crate::state::AppState;

mod bot;
mod calendars;
mod feed;
mod groups;
mod integrations;
mod prefs;
mod push;
mod reminders;
mod tasks;
mod telegram;
mod user;

/// Rotas sob `/api`.
///
///  - `/feed/<token>.ics`: pública por design (o token é o segredo);
///  - `/bot/*`: serviço-a-serviço, com a chave de serviço;
///  - o resto: sessão do LoginHUB.
pub fn api_router(state: &AppState) -> Router<AppState> {
    let authed = Router::new()
        .nest("/user", user::router())
        .nest("/telegram", telegram::router())
        .nest("/tasks", tasks::router())
        .nest("/groups", groups::router())
        .nest("/push", push::router(state.clone()))
        .nest("/reminders", reminders::router())
        .nest("/prefs", prefs::router())
        .nest("/integrations", integrations::router())
        .nest("/calendars", calendars::router())
        .layer(from_fn_with_state(state.clone(), require_auth));

    let bot = bot::router()
        .merge(telegram::bot_router())
        .layer(from_fn_with_state(state.clone(), require_bot_key));

    Router::new().nest("/feed", feed::router()).nest("/bot", bot).merge(authed)
}
