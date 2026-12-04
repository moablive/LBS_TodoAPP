//! Ícones do bot (idênticos aos de `ui/icons.ts`).

pub const DASHBOARD: &str = "🌐";
pub const CARDS: &str = "💳";
pub const NEW_RECORD: &str = "📝";
pub const SMART_RECEIPT: &str = "📸";
pub const CATEGORY: &str = "🔍";
pub const REPORTS: &str = "📊";
pub const GENERAL_REPORT: &str = "📄";
pub const BALANCES: &str = "💰";
pub const UPCOMING: &str = "🗓";
pub const LOANS: &str = "💵";
pub const CHANGE_CATEGORY: &str = "🔄";
pub const MICROPHONE: &str = "🎙\u{fe0f}";

pub const CALENDAR_TITLE: &str = "🗓";
pub const CALENDAR_MONTH: &str = "🗓";

pub const EXPENSE: &str = "🔴";
pub const INCOME: &str = "🟢";
pub const CREDIT_CARD: &str = "💳";
pub const SUBSCRIPTION: &str = "🔁";
pub const LOAN: &str = "🏦";

/// Emoji do dia do mês ("05" → 0️⃣5️⃣); `None` fora de 00..31.
pub fn dia(dd: &str) -> Option<String> {
    let n: u32 = dd.parse().ok()?;
    if dd.len() != 2 || n > 31 {
        return None;
    }
    Some(dd.chars().map(|c| format!("{c}\u{fe0f}\u{20e3}")).collect::<String>())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dia_formata_como_o_node() {
        assert_eq!(dia("05").unwrap(), "0️⃣5️⃣");
        assert_eq!(dia("31").unwrap(), "3️⃣1️⃣");
        assert_eq!(dia("00").unwrap(), "0️⃣0️⃣");
        assert!(dia("32").is_none());
        assert!(dia("5").is_none());
    }
}
