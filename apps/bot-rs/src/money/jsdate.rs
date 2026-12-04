//! Utilitários de data no estilo do JavaScript (`Date` local com estouro de dia/mês),
//! para reproduzir exatamente o comportamento do bot em Node.

use chrono::{DateTime, Datelike, Duration, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Timelike, Utc};
use chrono_tz::Tz;

/// Fuso do bot: `TZ` do ambiente, senão America/Sao_Paulo.
pub fn tz() -> Tz {
    std::env::var("TZ")
        .ok()
        .and_then(|v| v.parse::<Tz>().ok())
        .unwrap_or(chrono_tz::America::Sao_Paulo)
}

/// Monta uma data local com estouro (mês/dia/hora fora da faixa "rolam", como no `Date` do JS).
pub fn norm(y: i32, m0: i32, d: i32, h: i64, mi: i64, s: i64, nano: u32) -> NaiveDateTime {
    let ano = y.saturating_add(m0.div_euclid(12));
    let mes = m0.rem_euclid(12) as u32 + 1;
    let base = NaiveDate::from_ymd_opt(ano, mes, 1)
        .unwrap_or(NaiveDate::MIN)
        .and_time(NaiveTime::MIN);
    // Soma defensiva: valores absurdos (ex.: dia 2^31) não podem derrubar o bot.
    let somas = [
        Duration::try_days(i64::from(d) - 1),
        Duration::try_hours(h),
        Duration::try_minutes(mi),
        Duration::try_seconds(s),
        Some(Duration::nanoseconds(i64::from(nano))),
    ];
    somas
        .into_iter()
        .flatten()
        .fold(base, |acc, delta| acc.checked_add_signed(delta).unwrap_or(acc))
}

fn partes(dt: &NaiveDateTime) -> (i32, i32, i32, i64, i64, i64, u32) {
    (
        dt.year(),
        dt.month0() as i32,
        dt.day() as i32,
        i64::from(dt.hour()),
        i64::from(dt.minute()),
        i64::from(dt.second()),
        dt.nanosecond(),
    )
}

/// `d.setMonth(m0)`.
pub fn set_month(dt: &NaiveDateTime, m0: i32) -> NaiveDateTime {
    let (y, _, d, h, mi, s, n) = partes(dt);
    norm(y, m0, d, h, mi, s, n)
}

/// `d.setDate(dia)`.
pub fn set_date(dt: &NaiveDateTime, dia: i32) -> NaiveDateTime {
    let (y, m0, _, h, mi, s, n) = partes(dt);
    norm(y, m0, dia, h, mi, s, n)
}

/// `d.setHours(h, mi, s)` (mantém os milissegundos).
pub fn set_hours(dt: &NaiveDateTime, h: i64, mi: i64, s: i64) -> NaiveDateTime {
    let (y, m0, d, _, _, _, n) = partes(dt);
    norm(y, m0, d, h, mi, s, n)
}

/// `d.setMonth(d.getMonth() + 1)`.
pub fn add_month(dt: &NaiveDateTime) -> NaiveDateTime {
    set_month(dt, dt.month0() as i32 + 1)
}

/// `d.setDate(d.getDate() + n)`.
pub fn add_days(dt: &NaiveDateTime, n: i32) -> NaiveDateTime {
    set_date(dt, dt.day() as i32 + n)
}

/// Local → UTC no fuso do bot.
pub fn to_utc(dt: &NaiveDateTime) -> DateTime<Utc> {
    tz().from_local_datetime(dt)
        .earliest()
        .map(|d| d.with_timezone(&Utc))
        .unwrap_or_else(|| Utc.from_utc_datetime(dt))
}

/// UTC → local no fuso do bot.
pub fn to_local(dt: &DateTime<Utc>) -> NaiveDateTime {
    dt.with_timezone(&tz()).naive_local()
}

/// Agora, local.
pub fn now_local() -> NaiveDateTime {
    to_local(&Utc::now())
}

/// `toISOString()`: `2026-12-02T15:04:05.123Z`.
pub fn iso(dt: &DateTime<Utc>) -> String {
    dt.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()
}

/// `new Date(texto)` para os formatos que o bot encontra (ISO com/sem fuso, só data).
/// Sem fuso: data+hora é local; só data é UTC (como no JS).
pub fn parse(texto: &str) -> Option<DateTime<Utc>> {
    let t = texto.trim();
    if let Ok(d) = DateTime::parse_from_rfc3339(t) {
        return Some(d.with_timezone(&Utc));
    }
    for fmt in ["%Y-%m-%dT%H:%M:%S%.f", "%Y-%m-%dT%H:%M", "%Y-%m-%d %H:%M:%S%.f"] {
        if let Ok(n) = NaiveDateTime::parse_from_str(t, fmt) {
            return Some(to_utc(&n));
        }
    }
    if let Ok(d) = NaiveDate::parse_from_str(t, "%Y-%m-%d") {
        return Some(Utc.from_utc_datetime(&d.and_time(NaiveTime::MIN)));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(y: i32, m: u32, d: u32, h: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(y, m, d).unwrap().and_hms_opt(h, 0, 0).unwrap()
    }

    #[test]
    fn set_month_estoura_como_js() {
        // 31/jan + setMonth(1) (fev) => 3/mar em ano comum
        assert_eq!(set_month(&n(2026, 1, 31, 10), 1), n(2026, 3, 3, 10));
    }

    #[test]
    fn add_month_e_days() {
        assert_eq!(add_month(&n(2026, 12, 15, 0)), n(2027, 1, 15, 0));
        assert_eq!(add_days(&n(2026, 12, 30, 0), 7), n(2027, 1, 6, 0));
        assert_eq!(set_date(&n(2026, 2, 10, 0), 0), n(2026, 1, 31, 0));
    }

    #[test]
    fn set_hours_estoura() {
        assert_eq!(set_hours(&n(2026, 5, 1, 0), 25, 0, 0), n(2026, 5, 2, 1));
    }

    #[test]
    fn parse_formatos() {
        assert!(parse("2026-05-01").is_some());
        assert_eq!(iso(&parse("2026-05-01").unwrap()), "2026-05-01T00:00:00.000Z");
        assert_eq!(iso(&parse("2026-05-01T10:00:00Z").unwrap()), "2026-05-01T10:00:00.000Z");
        // sem fuso = local (São Paulo, UTC-3)
        // SAFETY: só os testes de data leem TZ; remover uma variável ausente não corre risco.
        unsafe { std::env::remove_var("TZ") };
        assert_eq!(iso(&parse("2026-05-01T10:00:00").unwrap()), "2026-05-01T13:00:00.000Z");
        assert!(parse("lixo").is_none());
    }
}
