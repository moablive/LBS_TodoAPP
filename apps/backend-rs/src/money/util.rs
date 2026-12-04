//! Utilitários compartilhados pelas rotas.
use chrono::{DateTime, NaiveDate, TimeZone, Utc};

/// `monthBounds` de routes/transactions.ts: [início, fim) do mês `AAAA-MM` em UTC.
pub fn month_bounds(month: &str) -> Option<(DateTime<Utc>, DateTime<Utc>)> {
    let (y, m) = month.split_once('-')?;
    let (y, m): (i32, u32) = (y.parse().ok()?, m.parse().ok()?);
    let start = NaiveDate::from_ymd_opt(y, m, 1)?;
    let (ny, nm) = if m == 12 { (y + 1, 1) } else { (y, m + 1) };
    let end = NaiveDate::from_ymd_opt(ny, nm, 1)?;
    Some((
        Utc.from_utc_datetime(&start.and_hms_opt(0, 0, 0)?),
        Utc.from_utc_datetime(&end.and_hms_opt(0, 0, 0)?),
    ))
}

/// `AAAA-MM` válido (zod `monthStringSchema`).
pub fn is_month_string(s: &str) -> bool {
    s.len() == 7
        && s.as_bytes()[4] == b'-'
        && s[..4].bytes().all(|b| b.is_ascii_digit())
        && matches!(
            &s[5..],
            "01" | "02" | "03" | "04" | "05" | "06" | "07" | "08" | "09" | "10" | "11" | "12"
        )
}

/// Mês corrente em São Paulo (UTC-3, sem horário de verão desde 2019), `AAAA-MM`.
pub fn mes_atual_sp() -> String {
    (Utc::now() - chrono::Duration::hours(3))
        .format("%Y-%m")
        .to_string()
}

/// Número formatado como o `toFixed(2)` do JS.
pub fn fixed2(n: f64) -> String {
    format!("{:.2}", n)
}

/// Serialização de `DateTime<Utc>` idêntica à do JS (`toISOString()`): `2026-12-02T20:21:00.123Z`.
/// Uso: `#[serde(serialize_with = "crate::money::util::ts")]` / `#[serde(serialize_with = "crate::money::util::ts_opt")]`.
pub fn ts<S: serde::Serializer>(d: &DateTime<Utc>, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str(&d.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string())
}

pub fn ts_opt<S: serde::Serializer>(d: &Option<DateTime<Utc>>, s: S) -> Result<S::Ok, S::Error> {
    match d {
        Some(d) => ts(d, s),
        None => s.serialize_none(),
    }
}
