//! Fuso do usuário × fuso do banco. Os dois existem, e confundi-los custou caro.
//!
//! `tasks.scheduled_at` é `timestamp` SEM fuso, mas o que ele guarda é o
//! **instante em UTC** — não a hora de parede. O front lê o carimbo como UTC e
//! desenha em São Paulo. Logo, para marcar uma reunião às 16:00 de São Paulo, o
//! que vai para a coluna é **19:00**.
//!
//! A hora de parede ainda é necessária: a IA precisa saber que dia é HOJE para o
//! usuário, e "sexta às 10h" vira um dia do calendário por conta de parede.
//! Daí os dois mundos: `agora_local`/`resolver_quando` trabalham em parede
//! (`NaiveDateTime` de São Paulo) e `parede_para_instante` faz a virada no
//! último passo, na hora de gravar. Nunca grave um valor de parede no banco.

use chrono::{DateTime, Datelike, Duration, NaiveDate, NaiveDateTime, TimeZone, Timelike, Utc};
use chrono_tz::America::Sao_Paulo;
use serde_json::Value;

const DIAS: [&str; 7] = [
    "domingo",
    "segunda-feira",
    "terça-feira",
    "quarta-feira",
    "quinta-feira",
    "sexta-feira",
    "sábado",
];

/// Agora, em hora de parede de São Paulo.
pub fn agora_local() -> NaiveDateTime {
    instante_para_parede(Utc::now())
}

/// Instante real → hora de parede de São Paulo.
pub fn instante_para_parede(i: DateTime<Utc>) -> NaiveDateTime {
    i.with_timezone(&Sao_Paulo).naive_local()
}

/// Carimbo da coluna (UTC sem fuso) → hora de parede de São Paulo.
pub fn carimbo_para_parede(c: NaiveDateTime) -> NaiveDateTime {
    instante_para_parede(Utc.from_utc_datetime(&c))
}

pub fn dia_da_semana(d: NaiveDate) -> usize {
    d.weekday().num_days_from_sunday() as usize
}

/// "quarta-feira, 16/09/2026, 22:25" — o que a IA precisa saber, por extenso.
pub fn descricao_agora(base: NaiveDateTime) -> String {
    format!(
        "{}, {}, {:02}:{:02}",
        DIAS[dia_da_semana(base.date())],
        base.format("%d/%m/%Y"),
        base.hour(),
        base.minute()
    )
}

/// "2026-09-17 15:00:00" a partir dos componentes de PAREDE. Para exibir.
pub fn carimbo_nu(d: NaiveDateTime) -> String {
    d.format("%Y-%m-%d %H:%M:%S").to_string()
}

/// Hora de parede de São Paulo → instante real.
///
/// O deslocamento é descoberto na própria data, não fixado em -3. Numa hora
/// inexistente (horário de verão, hoje extinto) cai no -3 histórico.
pub fn parede_para_instante(parede: NaiveDateTime) -> DateTime<Utc> {
    match Sao_Paulo.from_local_datetime(&parede) {
        chrono::LocalResult::Single(t) => t.with_timezone(&Utc),
        chrono::LocalResult::Ambiguous(primeiro, _) => primeiro.with_timezone(&Utc),
        chrono::LocalResult::None => Utc.from_utc_datetime(&(parede + Duration::hours(3))),
    }
}

/// "2026-09-17 19:00:00" — componentes UTC, que é o que a coluna guarda.
#[cfg(test)]
pub fn carimbo_utc(instante: DateTime<Utc>) -> String {
    instante.format("%Y-%m-%d %H:%M:%S").to_string()
}

/// Referência a data que a IA classificou (ela não faz a conta do calendário).
#[derive(Debug, Default, Clone)]
pub struct QuandoBruto {
    pub tipo: String,
    pub dia_da_semana: Option<String>,
    pub data: Option<String>,
    pub hora: Option<String>,
    pub semana_que_vem: bool,
}

fn texto(v: &Value, chave: &str) -> Option<String> {
    match v.get(chave)? {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

impl QuandoBruto {
    /// Lê o objeto `quando` devolvido pela IA, tolerando campos ausentes.
    pub fn from_json(v: &Value) -> Self {
        Self {
            tipo: texto(v, "tipo").unwrap_or_default(),
            dia_da_semana: texto(v, "diaDaSemana"),
            data: texto(v, "data"),
            hora: texto(v, "hora"),
            semana_que_vem: matches!(v.get("semanaQueVem"), Some(Value::Bool(true))),
        }
    }
}

fn indice_dia(nome: &str) -> Option<i64> {
    Some(match nome {
        "domingo" => 0,
        "segunda" => 1,
        "terca" | "terça" => 2,
        "quarta" => 3,
        "quinta" => 4,
        "sexta" => 5,
        "sabado" | "sábado" => 6,
        _ => return None,
    })
}

/// Meia-noite da segunda-feira que abre a próxima semana.
fn proxima_segunda(agora: NaiveDateTime) -> NaiveDateTime {
    let dow = dia_da_semana(agora.date()) as i64;
    let resto = (8 - dow) % 7;
    let dias = if resto == 0 { 7 } else { resto };
    (agora.date() + Duration::days(dias)).and_time(chrono::NaiveTime::MIN)
}

/// "HH:MM" → (h, m). Hora com 1 ou 2 dígitos, minuto com exatamente 2.
pub fn hora_minuto(s: &str) -> Option<(u32, u32)> {
    let (h, m) = s.trim().split_once(':')?;
    let digitos = |t: &str| !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit());
    if !digitos(h) || !digitos(m) || h.len() > 2 || m.len() != 2 {
        return None;
    }
    let (h, m) = (h.parse::<u32>().ok()?, m.parse::<u32>().ok()?);
    (h <= 23 && m <= 59).then_some((h, m))
}

/// Resolve a data EM CÓDIGO, não na IA.
///
/// O modelo classifica bem a frase ("sexta", "amanhã", "que vem") e erra a
/// aritmética; aqui a conta do calendário é determinística e testável.
pub fn resolver_quando(q: &QuandoBruto, agora: NaiveDateTime) -> Option<NaiveDateTime> {
    // Sem hora não há compromisso: agendar meia-noite calado seria pior do que
    // devolver None e pedir para regravar.
    let (hh, mm) = hora_minuto(q.hora.as_deref().unwrap_or(""))?;
    let base = agora.date().and_hms_opt(hh, mm, 0)?;

    // O modelo inventa rótulo fora da lista; como ele acerta os CAMPOS mesmo
    // errando o rótulo, o tipo é deduzido do que veio junto.
    let mut tipo = q.tipo.as_str();
    if !["hoje", "amanha", "depois_de_amanha", "dia_da_semana", "data"].contains(&tipo) {
        tipo = if q.dia_da_semana.as_deref().is_some_and(|s| !s.is_empty()) {
            "dia_da_semana"
        } else if q.data.as_deref().is_some_and(|s| !s.is_empty()) {
            "data"
        } else if tipo.contains("amanha") || tipo.contains("amanhã") {
            "amanha"
        } else if tipo.contains("hoje") {
            "hoje"
        } else {
            return None;
        };
    }

    match tipo {
        "hoje" => Some(base),
        "amanha" => Some(base + Duration::days(1)),
        "depois_de_amanha" => Some(base + Duration::days(2)),
        "data" => {
            let bruto = q.data.as_deref().unwrap_or("").trim();
            // Pede-se YYYY-MM-DD, mas ele às vezes responde DD/MM/YYYY.
            let dia = parse_data_iso(bruto).or_else(|| parse_data_br(bruto))?;
            dia.and_hms_opt(hh, mm, 0)
        }
        "dia_da_semana" => {
            let chave = q
                .dia_da_semana
                .as_deref()
                .unwrap_or("")
                .to_lowercase()
                .replace("-feira", "")
                .replace(" feira", "");
            let alvo = indice_dia(chave.trim())?;

            let hoje = dia_da_semana(agora.date()) as i64;
            let mut delta = (alvo - hoje + 7) % 7;
            // Mesmo dia com a hora já vencida = a próxima semana.
            if delta == 0 && base <= agora {
                delta = 7;
            }
            let mut quando = base + Duration::days(delta);

            // "que vem" só empurra se a data achada ainda cair NESTA semana.
            if q.semana_que_vem && quando < proxima_segunda(agora) {
                quando += Duration::days(7);
            }
            Some(quando)
        }
        _ => None,
    }
}

fn parse_data_iso(s: &str) -> Option<NaiveDate> {
    let mut p = s.split('-');
    let (a, m, d) = (p.next()?, p.next()?, p.next()?);
    if p.next().is_some() || a.len() != 4 || m.len() != 2 || d.len() != 2 {
        return None;
    }
    NaiveDate::from_ymd_opt(a.parse().ok()?, m.parse().ok()?, d.parse().ok()?)
}

fn parse_data_br(s: &str) -> Option<NaiveDate> {
    let mut p = s.split('/');
    let (d, m, a) = (p.next()?, p.next()?, p.next()?);
    if p.next().is_some() || a.len() != 4 || d.is_empty() || d.len() > 2 || m.is_empty() || m.len() > 2 {
        return None;
    }
    NaiveDate::from_ymd_opt(a.parse().ok()?, m.parse().ok()?, d.parse().ok()?)
}

/// `[+-]hh[:]mm` no fim da string?
fn termina_em_offset(s: &str, com_dois_pontos: bool) -> bool {
    let b = s.as_bytes();
    let tam = if com_dois_pontos { 6 } else { 5 };
    if b.len() < tam {
        return false;
    }
    let t = &b[b.len() - tam..];
    let sinal = t[0] == b'+' || t[0] == b'-';
    let digitos = |x: &[u8]| x.iter().all(u8::is_ascii_digit);
    if com_dois_pontos {
        sinal && digitos(&t[1..3]) && t[3] == b':' && digitos(&t[4..6])
    } else {
        sinal && digitos(&t[1..5])
    }
}

fn tira_fuso(s: &str) -> &str {
    let s = s.trim();
    if let Some(r) = s.strip_suffix('Z') {
        return r;
    }
    for com_dois_pontos in [true, false] {
        if termina_em_offset(s, com_dois_pontos) {
            let corte = s.len() - if com_dois_pontos { 6 } else { 5 };
            if let Some(r) = s.get(..corte) {
                return r;
            }
        }
    }
    s
}

fn dois_digitos(s: Option<&str>) -> Option<u32> {
    let s = s?;
    (s.len() == 2 && s.bytes().all(|b| b.is_ascii_digit())).then(|| s.parse().ok())?
}

/// Normaliza o que a IA devolveu para hora de parede.
///
/// Se vier com `Z`, o modelo quase sempre quis dizer "15h para o usuário" e
/// carimbou o fuso por hábito do exemplo — respeitar o Z deslocaria a reunião em
/// 3 horas. Por isso o fuso é descartado, não convertido.
pub fn para_hora_de_parede(iso: &str) -> Option<NaiveDateTime> {
    let limpo = tira_fuso(iso);
    let data = parse_data_iso(limpo.get(..10)?)?;
    let sep = limpo.get(10..11)?;
    if sep != "T" && sep != " " {
        return None;
    }
    let hora = limpo.get(11..)?;
    let h = dois_digitos(hora.get(0..2))?;
    if hora.get(2..3)? != ":" {
        return None;
    }
    let m = dois_digitos(hora.get(3..5))?;
    let s = match hora.get(5..6) {
        Some(":") => dois_digitos(hora.get(6..8))?,
        _ => 0,
    };
    data.and_hms_opt(h, m, s)
}

#[cfg(test)]
mod testes {
    use super::*;

    fn dt(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(y, mo, d)
            .and_then(|x| x.and_hms_opt(h, mi, 0))
            .unwrap_or_default()
    }

    fn q(tipo: &str, hora: &str) -> QuandoBruto {
        QuandoBruto { tipo: tipo.into(), hora: Some(hora.into()), ..Default::default() }
    }

    // 2026-09-16 é uma quarta-feira.
    const AGORA: fn() -> NaiveDateTime = || dt(2026, 9, 16, 22, 25);

    #[test]
    fn parede_16h_vira_19h_utc() {
        let i = parede_para_instante(dt(2026, 9, 17, 16, 0));
        assert_eq!(carimbo_utc(i), "2026-09-17 19:00:00");
    }

    #[test]
    fn ida_e_volta_do_fuso() {
        let parede = dt(2026, 12, 2, 8, 30);
        assert_eq!(instante_para_parede(parede_para_instante(parede)), parede);
    }

    #[test]
    fn hoje_amanha_depois() {
        assert_eq!(resolver_quando(&q("hoje", "15:00"), AGORA()), Some(dt(2026, 9, 16, 15, 0)));
        assert_eq!(resolver_quando(&q("amanha", "09:30"), AGORA()), Some(dt(2026, 9, 17, 9, 30)));
        assert_eq!(
            resolver_quando(&q("depois_de_amanha", "9:30"), AGORA()),
            Some(dt(2026, 9, 18, 9, 30))
        );
    }

    #[test]
    fn sem_hora_nao_agenda() {
        assert_eq!(resolver_quando(&QuandoBruto { tipo: "hoje".into(), ..Default::default() }, AGORA()), None);
        assert_eq!(resolver_quando(&q("hoje", "25:00"), AGORA()), None);
        assert_eq!(resolver_quando(&q("hoje", "15:0"), AGORA()), None);
    }

    #[test]
    fn sexta_e_a_proxima_ainda_por_vir() {
        let mut x = q("dia_da_semana", "10:00");
        x.dia_da_semana = Some("sexta-feira".into());
        assert_eq!(resolver_quando(&x, AGORA()), Some(dt(2026, 9, 18, 10, 0)));
    }

    #[test]
    fn mesmo_dia_com_hora_vencida_vai_para_a_semana_seguinte() {
        let mut x = q("dia_da_semana", "10:00");
        x.dia_da_semana = Some("quarta".into());
        assert_eq!(resolver_quando(&x, AGORA()), Some(dt(2026, 9, 23, 10, 0)));
    }

    #[test]
    fn que_vem_empurra_so_se_ainda_cair_nesta_semana() {
        // Quarta 16/09: "sexta que vem" = sexta da outra semana (25/09).
        let mut x = q("dia_da_semana", "15:00");
        x.dia_da_semana = Some("sexta".into());
        x.semana_que_vem = true;
        assert_eq!(resolver_quando(&x, AGORA()), Some(dt(2026, 9, 25, 15, 0)));
        // "terça que vem" numa quarta já é a da outra semana: não soma 7 de novo.
        x.dia_da_semana = Some("terça".into());
        assert_eq!(resolver_quando(&x, AGORA()), Some(dt(2026, 9, 22, 15, 0)));
    }

    #[test]
    fn data_iso_e_br() {
        let mut x = q("data", "08:00");
        x.data = Some("2026-12-25".into());
        assert_eq!(resolver_quando(&x, AGORA()), Some(dt(2026, 12, 25, 8, 0)));
        x.data = Some("25/12/2026".into());
        assert_eq!(resolver_quando(&x, AGORA()), Some(dt(2026, 12, 25, 8, 0)));
        x.data = Some("lixo".into());
        assert_eq!(resolver_quando(&x, AGORA()), None);
    }

    #[test]
    fn tipo_inventado_e_deduzido_dos_campos() {
        let mut x = q("semana_que_vem", "15:00");
        x.dia_da_semana = Some("quinta".into());
        assert_eq!(resolver_quando(&x, AGORA()), Some(dt(2026, 9, 17, 15, 0)));
        assert_eq!(resolver_quando(&q("inventado", "15:00"), AGORA()), None);
    }

    #[test]
    fn hora_de_parede_descarta_o_fuso() {
        let esperado = Some(dt(2026, 9, 17, 15, 0));
        assert_eq!(para_hora_de_parede("2026-09-17T15:00:00Z"), esperado);
        assert_eq!(para_hora_de_parede("2026-09-17T15:00:00-03:00"), esperado);
        assert_eq!(para_hora_de_parede("2026-09-17 15:00:00"), esperado);
        assert_eq!(para_hora_de_parede("2026-09-17T15:00"), esperado);
        assert_eq!(para_hora_de_parede("amanhã"), None);
    }

    #[test]
    fn descricao_por_extenso() {
        assert_eq!(descricao_agora(AGORA()), "quarta-feira, 16/09/2026, 22:25");
    }
}
