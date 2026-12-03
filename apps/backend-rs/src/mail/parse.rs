//! Leitura de uma mensagem RFC 5322/MIME já baixada: remetente, assunto, corpo em texto puro limpo.
//!
//! Tudo aqui é dado de terceiros e não confiável: nada de HTML, sem NUL (o Postgres recusa),
//! tamanhos limitados.

use chrono::{DateTime, NaiveDateTime};
use mail_parser::MessageParser;

pub const MAX_BODY_CHARS: usize = 20_000;
const SNIPPET_CHARS: usize = 200;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ParsedMail {
    pub message_id: Option<String>,
    pub from_name: Option<String>,
    pub from_email: String,
    pub to_text: Option<String>,
    pub subject: String,
    pub body_text: String,
    pub snippet: String,
    pub sent_at: Option<NaiveDateTime>,
    /// Lista, newsletter ou resposta automática (cabeçalhos List-*, Precedence, Auto-Submitted).
    pub is_bulk: bool,
}

fn clip(s: &str, max: usize) -> String {
    s.chars().filter(|c| *c != '\0').take(max).collect()
}

/// Colapsa espaços, tira controles e limita o tamanho.
fn one_line(s: &str, max: usize) -> String {
    let joined = s.split_whitespace().collect::<Vec<_>>().join(" ");
    clip(&joined, max)
}

/// Remove citação (`>`), assinatura (`-- `), linhas em excesso e controles. Limita o tamanho.
pub fn clean_body(raw: &str) -> String {
    let mut out: Vec<&str> = Vec::new();
    let mut blank = 0;
    for line in raw.lines() {
        let l = line.trim_end();
        if l == "--" || l == "-- " || line.starts_with("-- ") && line.trim() == "--" {
            break;
        }
        if l.trim_start().starts_with('>') {
            continue;
        }
        if l.trim().is_empty() {
            blank += 1;
            if blank > 1 {
                continue;
            }
        } else {
            blank = 0;
        }
        out.push(l);
    }
    let text: String = out.join("\n").chars().filter(|c| *c == '\n' || *c == '\t' || !c.is_control()).collect();
    clip(text.trim(), MAX_BODY_CHARS)
}

pub fn parse(raw: &[u8]) -> Option<ParsedMail> {
    let msg = MessageParser::default().parse(raw)?;

    let (from_name, from_email) = msg
        .from()
        .and_then(|a| a.first())
        .map(|a| (a.name().map(|n| one_line(n, 120)).filter(|n| !n.is_empty()), a.address().unwrap_or("").to_lowercase()))
        .unwrap_or((None, String::new()));

    let to_text = msg.to().map(|a| {
        a.iter().filter_map(|x| x.address()).collect::<Vec<_>>().join(", ")
    });

    let body = msg.body_text(0).map(|b| b.into_owned()).unwrap_or_default();
    let body_text = clean_body(&body);

    let header = |name: &str| msg.header_raw(name).map(|v| v.trim().to_lowercase());
    let is_bulk = msg.header_raw("List-Unsubscribe").is_some()
        || msg.header_raw("List-Id").is_some()
        || header("Precedence").is_some_and(|p| p == "bulk" || p == "list" || p == "junk")
        || header("Auto-Submitted").is_some_and(|v| v != "no");

    Some(ParsedMail {
        message_id: msg.message_id().map(|m| clip(m, 300)),
        from_name,
        from_email: clip(&from_email, 320),
        to_text: to_text.filter(|t| !t.is_empty()).map(|t| clip(&t, 500)),
        subject: one_line(msg.subject().unwrap_or(""), 300),
        snippet: one_line(&body_text, SNIPPET_CHARS),
        body_text,
        sent_at: msg.date().and_then(|d| DateTime::from_timestamp(d.to_timestamp(), 0)).map(|d| d.naive_utc()),
        is_bulk,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIMPLE: &str = "From: \"Maria Souza\" <Maria@Exemplo.com>\r\nTo: eu@gmail.com\r\nSubject: Reunião   amanhã\r\nDate: Wed, 02 Dec 2026 10:00:00 -0300\r\nMessage-ID: <abc@exemplo.com>\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nOi,\r\n\r\nPreciso do relatório até sexta.\r\n\r\n> citação antiga\r\n-- \r\nMaria\r\n";

    #[test]
    fn parses_basic_fields() {
        let p = parse(SIMPLE.as_bytes()).unwrap();
        assert_eq!(p.from_email, "maria@exemplo.com");
        assert_eq!(p.from_name.as_deref(), Some("Maria Souza"));
        assert_eq!(p.subject, "Reunião amanhã");
        assert_eq!(p.message_id.as_deref(), Some("abc@exemplo.com"));
        assert!(p.body_text.contains("relatório até sexta"));
        assert!(!p.body_text.contains("citação"));
        assert!(!p.body_text.contains("Maria\n"));
        assert!(!p.is_bulk);
        assert_eq!(p.sent_at.unwrap().to_string(), "2026-12-02 13:00:00");
    }

    #[test]
    fn list_headers_mark_bulk() {
        let raw = "From: n@loja.com\r\nSubject: Promo\r\nList-Unsubscribe: <mailto:x@loja.com>\r\n\r\nOferta\r\n";
        assert!(parse(raw.as_bytes()).unwrap().is_bulk);
    }

    #[test]
    fn html_only_becomes_text_without_tags() {
        let raw = "From: a@b.com\r\nSubject: h\r\nContent-Type: text/html; charset=utf-8\r\n\r\n<html><body><script>alert(1)</script><p>Olá <b>mundo</b></p></body></html>\r\n";
        let p = parse(raw.as_bytes()).unwrap();
        assert!(p.body_text.contains("Olá"));
        assert!(!p.body_text.contains('<'));
    }

    #[test]
    fn nul_and_controls_are_stripped_and_size_capped() {
        let big = "x".repeat(MAX_BODY_CHARS * 2);
        let cleaned = clean_body(&format!("a\0b\u{7}c\n{big}"));
        assert!(!cleaned.contains('\0') && !cleaned.contains('\u{7}'));
        assert!(cleaned.chars().count() <= MAX_BODY_CHARS);
    }

    #[test]
    fn garbage_does_not_panic() {
        let _ = parse(&[0xff, 0xfe, 0x00, 0x01]);
        let _ = parse(b"");
    }
}
