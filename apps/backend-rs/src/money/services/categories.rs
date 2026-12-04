//! Porta de `packages/services/src/categories.ts`.
use sqlx::PgPool;

const DEFAULT_CATEGORIES: [(&str, &str); 29] = [
    ("Controle 📊", "expense"),
    ("Alimentação 🍔|/🍽️", "expense"),
    ("Assinaturas 📺", "expense"),
    ("Barbearia & Estética 💈", "expense"),
    ("CARRO 🛻", "expense"),
    ("Casa 🏠", "expense"),
    ("Comunicação 📶", "expense"),
    ("Empréstimos 🧾", "expense"),
    ("Estacionamento 🅿️", "expense"),
    ("Estudos 📚", "expense"),
    ("Farmácia 💊", "expense"),
    ("FATURAS 💳", "expense"),
    ("Impostos 📄", "expense"),
    ("Investimentos 📈", "expense"),
    ("Lazer 🍻", "expense"),
    ("Locações 📦", "expense"),
    ("Mercado 🛒", "expense"),
    ("Salário 💵", "income"),
    ("Saúde 🩺", "expense"),
    ("TI 🤖", "expense"),
    ("Transporte 🚕", "expense"),
    ("Vestuário 👕", "expense"),
    ("Viagens 🎒", "expense"),
    ("Honorários 💼", "income"),
    ("Combustível ⛽", "expense"),
    ("Contabilidade 🧮", "expense"),
    ("Advogado ⚖️", "expense"),
    ("Pensão 💸", "expense"),
    ("Lavagem 🧽", "expense"),
];

const PRESET_COLORS: [&str; 8] = [
    "#ef4444", "#f97316", "#eab308", "#22c55e", "#06b6d4", "#3b82f6", "#8b5cf6", "#ec4899",
];

/// Semeia as categorias padrão do usuário. Idempotente.
pub async fn ensure_default_categories(db: &PgPool, loginhub_id: i32) -> anyhow::Result<()> {
    for (i, (name, kind)) in DEFAULT_CATEGORIES.iter().enumerate() {
        sqlx::query(
            "insert into money_categories (loginhub_id, name, type, color) values ($1, $2, $3::money_category_type, $4)
             on conflict (loginhub_id, name, type) do nothing",
        )
        .bind(loginhub_id)
        .bind(name)
        .bind(kind)
        .bind(PRESET_COLORS[i % PRESET_COLORS.len()])
        .execute(db)
        .await?;
    }
    Ok(())
}
