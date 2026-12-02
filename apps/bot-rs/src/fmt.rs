//! Formatação de texto para o Telegram (HTML) e datas em pt-BR.

use chrono::{Datelike, NaiveDateTime, Timelike};

use crate::tempo::{carimbo_para_parede, dia_da_semana};

pub fn esc_html(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// Para valores de atributo (`href="…"`).
pub fn esc_attr(s: &str) -> String {
    esc_html(s).replace('"', "&quot;")
}

const DIAS_LONGOS: [&str; 7] = [
    "domingo",
    "segunda-feira",
    "terça-feira",
    "quarta-feira",
    "quinta-feira",
    "sexta-feira",
    "sábado",
];

const MESES: [&str; 12] = [
    "janeiro", "fevereiro", "março", "abril", "maio", "junho", "julho", "agosto", "setembro",
    "outubro", "novembro", "dezembro",
];

/// "dd/mm/aaaa, HH:MM:SS" — o `toLocaleString('pt-BR')` do Node, para uma hora
/// de parede.
pub fn data_hora_br(parede: NaiveDateTime) -> String {
    format!("{}, {}", parede.format("%d/%m/%Y"), parede.format("%H:%M:%S"))
}

/// O carimbo da coluna (UTC sem fuso) exibido em São Paulo.
pub fn carimbo_br(c: NaiveDateTime) -> String {
    data_hora_br(carimbo_para_parede(c))
}

pub fn hora_minuto(parede: NaiveDateTime) -> String {
    format!("{:02}:{:02}", parede.hour(), parede.minute())
}

/// "quarta-feira, 02 de dezembro"
pub fn dia_por_extenso(parede: NaiveDateTime) -> String {
    format!(
        "{}, {:02} de {}",
        DIAS_LONGOS[dia_da_semana(parede.date())],
        parede.day(),
        MESES[parede.month0() as usize]
    )
}

#[cfg(test)]
mod testes {
    use super::*;
    use chrono::NaiveDate;

    #[test]
    fn escapa_html() {
        assert_eq!(esc_html("a < b & c > d"), "a &lt; b &amp; c &gt; d");
        assert_eq!(esc_attr("x\"y"), "x&quot;y");
    }

    #[test]
    fn formata_data_pt_br() {
        let d = NaiveDate::from_ymd_opt(2026, 12, 2)
            .and_then(|x| x.and_hms_opt(8, 5, 9))
            .unwrap_or_default();
        assert_eq!(data_hora_br(d), "02/12/2026, 08:05:09");
        assert_eq!(hora_minuto(d), "08:05");
        assert_eq!(dia_por_extenso(d), "quarta-feira, 02 de dezembro");
    }

    #[test]
    fn carimbo_utc_aparece_em_sao_paulo() {
        let c = NaiveDate::from_ymd_opt(2026, 9, 17)
            .and_then(|x| x.and_hms_opt(19, 0, 0))
            .unwrap_or_default();
        assert_eq!(carimbo_br(c), "17/09/2026, 16:00:00");
    }
}
