//! Conversões de data/número no estilo do JavaScript (`new Date(str)`, `Number.toString()`).
use chrono::{DateTime, NaiveDate, NaiveDateTime, TimeZone, Utc};

/// `new Date(texto)` do JS: ISO com ou sem fuso (sem fuso = UTC, como o servidor Node em UTC),
/// só data (`AAAA-MM-DD`, UTC) e `AAAA-MM-DD HH:MM[:SS]`. `None` = Invalid Date.
pub fn parse_js_date(s: &str) -> Option<DateTime<Utc>> {
    let s = s.trim();
    if let Ok(d) = DateTime::parse_from_rfc3339(s) {
        return Some(d.with_timezone(&Utc));
    }
    for fmt in [
        "%Y-%m-%dT%H:%M:%S%.f",
        "%Y-%m-%dT%H:%M",
        "%Y-%m-%d %H:%M:%S%.f",
        "%Y-%m-%d %H:%M",
    ] {
        if let Ok(n) = NaiveDateTime::parse_from_str(s, fmt) {
            return Some(Utc.from_utc_datetime(&n));
        }
    }
    NaiveDate::parse_from_str(s, "%Y-%m-%d")
        .ok()
        .and_then(|d| d.and_hms_opt(0, 0, 0))
        .map(|n| Utc.from_utc_datetime(&n))
}

/// `Number.prototype.toString()` o bastante para valores monetários (inteiro sem ".0").
pub fn js_num_str(n: f64) -> String {
    format!("{n}")
}

/// `d.setUTCMonth(d.getUTCMonth() + meses)` do JS: dia que não existe no mês de destino transborda
/// para o mês seguinte (31/jan + 1 mês = 03/mar).
pub fn somar_meses_js(d: DateTime<Utc>, meses: u32) -> DateTime<Utc> {
    use chrono::Datelike;
    let total = d.year() * 12 + d.month0() as i32 + meses as i32;
    let (ano, mes) = (total.div_euclid(12), total.rem_euclid(12) as u32 + 1);
    let Some(primeiro) = NaiveDate::from_ymd_opt(ano, mes, 1) else {
        return d;
    };
    let alvo = primeiro + chrono::Duration::days(i64::from(d.day()) - 1);
    Utc.from_utc_datetime(&alvo.and_time(d.time()))
}
