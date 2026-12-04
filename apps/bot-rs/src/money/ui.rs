//! Teclados e botões (equivale a `ui/index.ts`).

use crate::money::icons;
use serde_json::Value;
use teloxide::types::{InlineKeyboardButton, InlineKeyboardMarkup, KeyboardButton, KeyboardMarkup};

/// Rótulos do teclado principal (as mesmas strings servem de gatilho dos `hears`).
pub fn rotulo(icone: &str, texto: &str) -> String {
    format!("{icone} {texto}")
}

pub fn btn_dashboard() -> String {
    rotulo(icons::DASHBOARD, "Dashboard")
}
pub fn btn_cards() -> String {
    rotulo(icons::CARDS, "Cartões")
}
pub fn btn_register() -> String {
    rotulo(icons::NEW_RECORD, "Registrar Novo")
}
pub fn btn_scan() -> String {
    rotulo(icons::SMART_RECEIPT, "IA Comprovante")
}
pub fn btn_voice() -> String {
    rotulo(icons::MICROPHONE, "Transação por Voz")
}
pub fn btn_view_category() -> String {
    rotulo(icons::CATEGORY, "Ver Categoria")
}
pub fn btn_change_category() -> String {
    rotulo(icons::CHANGE_CATEGORY, "Trocar Categoria")
}
pub fn btn_reports() -> String {
    rotulo(icons::REPORTS, "Ver Relatórios")
}
pub fn btn_general_report() -> String {
    rotulo(icons::GENERAL_REPORT, "Relatório Geral")
}
pub fn btn_balances() -> String {
    rotulo(icons::BALANCES, "Saldos das Contas")
}
pub fn btn_upcoming() -> String {
    rotulo(icons::UPCOMING, "Próximos Lançamentos")
}
pub fn btn_loans() -> String {
    rotulo(icons::LOANS, "Empréstimos")
}

/// Botão do teclado principal do TodoAPP que abre este submenu.
pub const BTN_DINHEIRO: &str = "💰 Dinheiro";
/// Volta do submenu financeiro para o teclado principal.
pub const BTN_VOLTAR: &str = "⬅️ Menu principal";

/// O texto é um botão do submenu financeiro (ou o que o abre)? Quem está num fluxo do TodoAPP
/// abandona o fluxo ao tocar nele, como num comando `/…`.
pub fn eh_botao_do_menu(texto: &str) -> bool {
    texto == BTN_DINHEIRO
        || texto == BTN_VOLTAR
        || [
            btn_dashboard(),
            btn_cards(),
            btn_register(),
            btn_scan(),
            btn_voice(),
            btn_view_category(),
            btn_change_category(),
            btn_reports(),
            btn_general_report(),
            btn_balances(),
            btn_upcoming(),
            btn_loans(),
        ]
        .iter()
        .any(|b| b == texto)
}

/// Teclado do submenu financeiro: persistente e redimensionado.
pub fn main_menu() -> KeyboardMarkup {
    let linha = |v: Vec<String>| v.into_iter().map(KeyboardButton::new).collect::<Vec<_>>();
    let rows = vec![
        linha(vec![btn_dashboard(), btn_cards()]),
        linha(vec![btn_register(), btn_scan()]),
        linha(vec![btn_voice()]),
        linha(vec![btn_view_category(), btn_change_category()]),
        linha(vec![btn_reports(), btn_general_report()]),
        linha(vec![btn_balances(), btn_upcoming()]),
        linha(vec![btn_loans(), BTN_VOLTAR.to_string()]),
    ];
    KeyboardMarkup::new(rows).resize_keyboard().persistent()
}

/// Botão de callback.
pub fn cb(texto: impl Into<String>, dados: impl Into<String>) -> InlineKeyboardButton {
    InlineKeyboardButton::callback(texto, dados)
}

/// `[❌ Cancelar]` (callback `cancel_wizard`).
pub fn cancelar() -> Vec<InlineKeyboardButton> {
    vec![cb("❌ Cancelar", "cancel_wizard")]
}

/// Teclado só com o botão de cancelar.
pub fn so_cancelar() -> InlineKeyboardMarkup {
    InlineKeyboardMarkup::new(vec![cancelar()])
}

/// Linhas com 2 botões cada, callback = id (categorias e contas).
pub fn pares(itens: &[(String, String)], com_cancelar: bool) -> InlineKeyboardMarkup {
    let mut rows: Vec<Vec<InlineKeyboardButton>> = Vec::new();
    let mut linha: Vec<InlineKeyboardButton> = Vec::new();
    for (id, nome) in itens {
        linha.push(cb(nome.clone(), id.clone()));
        if linha.len() == 2 {
            rows.push(std::mem::take(&mut linha));
        }
    }
    if !linha.is_empty() {
        rows.push(linha);
    }
    if com_cancelar {
        rows.push(cancelar());
    }
    InlineKeyboardMarkup::new(rows)
}

/// (id, name) de uma lista JSON de categorias/contas.
pub fn id_nome(lista: &Value) -> Vec<(String, String)> {
    lista
        .as_array()
        .map(|a| {
            a.iter()
                .map(|c| {
                    (
                        crate::money::api::texto(c.get("id").unwrap_or(&Value::Null)),
                        crate::money::api::texto(c.get("name").unwrap_or(&Value::Null)),
                    )
                })
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pares_agrupa_de_dois_em_dois() {
        let itens: Vec<(String, String)> = (1..=5).map(|i| (format!("id{i}"), format!("N{i}"))).collect();
        let kb = pares(&itens, true);
        let tam: Vec<usize> = kb.inline_keyboard.iter().map(Vec::len).collect();
        assert_eq!(tam, vec![2, 2, 1, 1]);
    }

    #[test]
    fn rotulos_batem_com_o_node() {
        assert_eq!(btn_voice(), "🎙️ Transação por Voz");
        assert_eq!(btn_upcoming(), "🗓 Próximos Lançamentos");
        assert_eq!(btn_dashboard(), "🌐 Dashboard");
    }

    #[test]
    fn reconhece_botao_do_submenu() {
        assert!(eh_botao_do_menu("💰 Dinheiro"));
        assert!(eh_botao_do_menu("💵 Empréstimos"));
        assert!(!eh_botao_do_menu("📋 Listar Tarefas"));
    }

    #[test]
    fn submenu_tem_voltar() {
        let kb = main_menu();
        assert!(kb.keyboard.iter().flatten().any(|b| b.text == BTN_VOLTAR));
    }
}
