//! Formatação de valores e datas (equivale a `utils/format.ts`).

use crate::money::jsdate;
use chrono::{DateTime, Utc};

/// "R$ 150.50" (como o bot original; ponto decimal).
pub fn brl(v: f64) -> String {
    // `(-0).toFixed(2)` é "0.00" no JS.
    let v = if v == 0.0 { 0.0 } else { v };
    format!("R$ {v:.2}")
}

/// Escapa texto para o parse_mode HTML do Telegram.
pub fn esc_html(t: &str) -> String {
    t.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn instante(texto: &str) -> Option<DateTime<Utc>> {
    jsdate::parse(texto)
}

/// dd/mm/aaaa no fuso de São Paulo.
#[allow(dead_code)]
pub fn dmy(texto: &str) -> String {
    match instante(texto) {
        Some(d) => jsdate::to_local(&d).format("%d/%m/%Y").to_string(),
        None => "Invalid Date".into(),
    }
}

/// dd/mm/aaaa HH:MM no fuso de São Paulo.
pub fn dmyt(texto: &str) -> String {
    match instante(texto) {
        Some(d) => jsdate::to_local(&d).format("%d/%m/%Y %H:%M").to_string(),
        None => "Invalid Date".into(),
    }
}

/// Nome do mês em pt-BR, minúsculo (1..=12).
pub fn nome_mes(m: u32) -> &'static str {
    const M: [&str; 12] = [
        "janeiro",
        "fevereiro",
        "março",
        "abril",
        "maio",
        "junho",
        "julho",
        "agosto",
        "setembro",
        "outubro",
        "novembro",
        "dezembro",
    ];
    M.get((m as usize).wrapping_sub(1)).copied().unwrap_or("")
}

/// Tamanho em unidades UTF-16 (o `.length` do JavaScript).
pub fn len16(s: &str) -> usize {
    s.encode_utf16().count()
}

/// Corta em pedaços de até `max` unidades UTF-16, sempre em quebra de linha.
pub fn pedacos(s: &str, max: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut atual = String::new();
    for linha in s.split_inclusive('\n') {
        if len16(&atual) + len16(linha) > max && !atual.is_empty() {
            out.push(std::mem::take(&mut atual));
        }
        if len16(linha) > max {
            // linha gigante: corta por caracteres
            let mut parte = String::new();
            for c in linha.chars() {
                if len16(&parte) + c.len_utf16() > max {
                    out.push(std::mem::take(&mut parte));
                }
                parte.push(c);
            }
            atual.push_str(&parte);
        } else {
            atual.push_str(linha);
        }
    }
    if !atual.trim().is_empty() {
        out.push(atual);
    }
    out
}

/// `encodeURIComponent` do JavaScript.
pub fn encode_uri_component(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Trunca por unidades UTF-16 (o `substring(0, n)` do JS), sem partir par substituto.
pub fn trunca16(s: &str, n: usize) -> String {
    let mut out = String::new();
    let mut u = 0;
    for c in s.chars() {
        if u + c.len_utf16() > n {
            break;
        }
        u += c.len_utf16();
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn brl_formata() {
        assert_eq!(brl(150.5), "R$ 150.50");
        assert_eq!(brl(-0.0), "R$ 0.00");
        assert_eq!(brl(-12.345), "R$ -12.35");
    }

    #[test]
    fn escapa_html() {
        assert_eq!(esc_html("a & <b>"), "a &amp; &lt;b&gt;");
    }

    #[test]
    fn datas_em_sao_paulo() {
        // SAFETY: só os testes de data leem TZ; remover uma variável ausente não corre risco.
        unsafe { std::env::remove_var("TZ") };
        assert_eq!(dmy("2026-12-02T01:00:00.000Z"), "01/12/2026");
        assert_eq!(dmyt("2026-12-02T15:04:00.000Z"), "02/12/2026 12:04");
    }

    #[test]
    fn pedacos_respeita_limite() {
        let t = "aaaa\nbbbb\ncccc\n";
        let p = pedacos(t, 10);
        assert_eq!(p, vec!["aaaa\nbbbb\n".to_string(), "cccc\n".to_string()]);
    }

    #[test]
    fn uri() {
        assert_eq!(encode_uri_component("a b&ç"), "a%20b%26%C3%A7");
    }

    #[test]
    fn trunca() {
        assert_eq!(trunca16("abcdef", 3), "abc");
    }
}
