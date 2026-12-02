//! Ids, datas e comparações pequenas usadas em várias rotas.

use axum::extract::rejection::JsonRejection;
use axum::extract::FromRequest;
use axum::http::StatusCode;
use chrono::{DateTime, NaiveDate, NaiveDateTime, SecondsFormat, Utc};
use serde::{Deserialize, Deserializer, Serializer};

use crate::error::ApiError;

/// Mesmo formato dos ids do app antigo: 8 primeiros caracteres de um UUID v4.
pub fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()[..8].to_string()
}

/// Como `Date.prototype.toISOString`: milissegundos e sufixo `Z`.
pub fn iso(dt: &NaiveDateTime) -> String {
    dt.and_utc().to_rfc3339_opts(SecondsFormat::Millis, true)
}

pub fn iso_utc(dt: &DateTime<Utc>) -> String {
    dt.to_rfc3339_opts(SecondsFormat::Millis, true)
}

/// Equivalente a `new Date(str)` para as formas que o app envia. Sem fuso =
/// UTC (o container do backend antigo rodava em UTC).
pub fn parse_date(s: &str) -> Option<NaiveDateTime> {
    let s = s.trim();
    if let Ok(dt) = DateTime::parse_from_rfc3339(s) {
        return Some(dt.naive_utc());
    }
    for fmt in ["%Y-%m-%dT%H:%M:%S%.f", "%Y-%m-%dT%H:%M", "%Y-%m-%d %H:%M:%S%.f", "%Y-%m-%d %H:%M"] {
        if let Ok(dt) = NaiveDateTime::parse_from_str(s, fmt) {
            return Some(dt);
        }
    }
    NaiveDate::parse_from_str(s, "%Y-%m-%d").ok().and_then(|d| d.and_hms_opt(0, 0, 0))
}

/// Distingue campo ausente (`None`) de `null` explícito (`Some(None)`).
pub fn double_option<'de, T, D>(de: D) -> Result<Option<Option<T>>, D::Error>
where
    T: Deserialize<'de>,
    D: Deserializer<'de>,
{
    Option::<T>::deserialize(de).map(Some)
}

pub fn ser_iso<S: Serializer>(v: &NaiveDateTime, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str(&iso(v))
}
pub fn ser_iso_opt<S: Serializer>(v: &Option<NaiveDateTime>, s: S) -> Result<S::Ok, S::Error> {
    match v {
        Some(d) => s.serialize_str(&iso(d)),
        None => s.serialize_none(),
    }
}
pub fn ser_iso_utc<S: Serializer>(v: &DateTime<Utc>, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str(&iso_utc(v))
}
pub fn ser_iso_utc_opt<S: Serializer>(v: &Option<DateTime<Utc>>, s: S) -> Result<S::Ok, S::Error> {
    match v {
        Some(d) => s.serialize_str(&iso_utc(d)),
        None => s.serialize_none(),
    }
}

/// Comparação em tempo constante para chaves de serviço.
pub fn secure_eq(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let mut diff = (a.len() ^ b.len()) as u8;
    for i in 0..a.len().max(b.len()) {
        diff |= a.get(i).copied().unwrap_or(0) ^ b.get(i).copied().unwrap_or(0);
    }
    diff == 0
}

/// `||` do JS sobre string opcional: vazio vira `None`.
pub fn non_empty(v: Option<String>) -> Option<String> {
    v.filter(|s| !s.is_empty())
}

/// Extrator de JSON que responde `400 validation_error` em vez de 422/500.
pub struct ValidJson<T>(pub T);

impl<S, T> FromRequest<S> for ValidJson<T>
where
    S: Send + Sync,
    T: serde::de::DeserializeOwned,
{
    type Rejection = ApiError;

    async fn from_request(req: axum::extract::Request, state: &S) -> Result<Self, Self::Rejection> {
        match axum::Json::<T>::from_request(req, state).await {
            Ok(axum::Json(v)) => Ok(Self(v)),
            Err(JsonRejection::BytesRejection(e)) => Err(ApiError::Body(
                StatusCode::PAYLOAD_TOO_LARGE,
                serde_json::json!({ "error": "payload_too_large", "message": e.to_string() }),
            )),
            Err(e) => Err(ApiError::bad_request(e.body_text())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_date_shapes() {
        assert_eq!(iso(&parse_date("2026-12-02T10:30:00.000Z").unwrap()), "2026-12-02T10:30:00.000Z");
        assert_eq!(iso(&parse_date("2026-12-02T10:30:00-03:00").unwrap()), "2026-12-02T13:30:00.000Z");
        assert_eq!(iso(&parse_date("2026-12-02T10:30").unwrap()), "2026-12-02T10:30:00.000Z");
        assert_eq!(iso(&parse_date("2026-12-02").unwrap()), "2026-12-02T00:00:00.000Z");
        assert!(parse_date("ontem").is_none());
    }

    #[test]
    fn id_has_eight_chars() {
        assert_eq!(new_id().len(), 8);
    }

    #[test]
    fn secure_eq_works() {
        assert!(secure_eq("abc", "abc"));
        assert!(!secure_eq("abc", "abd"));
        assert!(!secure_eq("abc", "abcd"));
    }
}
