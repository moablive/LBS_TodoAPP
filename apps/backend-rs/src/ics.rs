//! Parser + expansor de iCalendar (RFC 5545), sem dependências de calendário.
//!
//! Porte fiel do `ics.ts` do backend em Node, para a sync produzir exatamente as
//! mesmas chaves de ocorrência (`UID#<instante original em ms>`) e não duplicar
//! tarefas já espelhadas. Cobre o que feeds reais de Proton, Google e Outlook
//! emitem: DTSTART/DTEND/DURATION, TZID (IANA e nomes do Windows), dia inteiro,
//! RRULE (DAILY/WEEKLY/MONTHLY/YEARLY com INTERVAL, COUNT, UNTIL, BYDAY,
//! BYMONTHDAY, BYMONTH), EXDATE, RECURRENCE-ID e STATUS:CANCELLED.
//!
//! A recorrência é expandida no CALENDÁRIO LOCAL do evento (como o RFC define):
//! uma reunião das 09h continua às 09h depois da virada do horário de verão.

use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use chrono::{DateTime, Datelike, NaiveDate, NaiveDateTime, Offset, TimeZone, Timelike};
use chrono_tz::Tz;
use regex::Regex;

// ── Fusos ────────────────────────────────────────────────────────────────────

/// Outlook/Exchange emitem nomes de fuso do Windows em vez de IANA.
fn windows_tz(name: &str) -> Option<&'static str> {
    Some(match name {
        "E. South America Standard Time" => "America/Sao_Paulo",
        "SA Eastern Standard Time" => "America/Fortaleza",
        "SA Western Standard Time" => "America/La_Paz",
        "SA Pacific Standard Time" => "America/Bogota",
        "Argentina Standard Time" => "America/Argentina/Buenos_Aires",
        "UTC" => "UTC",
        "GMT Standard Time" => "Europe/London",
        "W. Europe Standard Time" => "Europe/Berlin",
        "Romance Standard Time" => "Europe/Paris",
        "Central Europe Standard Time" => "Europe/Budapest",
        "Eastern Standard Time" => "America/New_York",
        "Central Standard Time" => "America/Chicago",
        "Mountain Standard Time" => "America/Denver",
        "Pacific Standard Time" => "America/Los_Angeles",
        _ => return None,
    })
}

/// Normaliza o TZID do arquivo para um fuso IANA; qualquer outro cai no padrão.
pub fn resolve_time_zone(tzid: Option<&str>, fallback: Tz) -> Tz {
    let Some(raw) = tzid else { return fallback };
    let clean = raw.trim_matches('"').trim();
    let candidate = windows_tz(clean).unwrap_or(clean);
    candidate.parse::<Tz>().unwrap_or(fallback)
}

/// Deslocamento (ms) do fuso no instante dado.
fn tz_offset_ms(instant_ms: i64, tz: Tz) -> i64 {
    let Some(utc) = DateTime::from_timestamp_millis(instant_ms) else { return 0 };
    i64::from(tz.offset_from_utc_datetime(&utc.naive_utc()).fix().local_minus_utc()) * 1000
}

/// Data/hora "de parede" (sem fuso) — como o RFC representa um horário local.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Civil {
    pub y: i32,
    pub m: u32,
    pub d: u32,
    pub h: u32,
    pub mi: u32,
    pub s: u32,
}

impl Civil {
    fn naive(self) -> Option<NaiveDateTime> {
        NaiveDate::from_ymd_opt(self.y, self.m, self.d)?.and_hms_opt(self.h, self.mi, self.s)
    }

    fn as_utc_ms(self) -> i64 {
        self.naive().map_or(0, |n| n.and_utc().timestamp_millis())
    }

    fn from_utc_ms(ms: i64) -> Self {
        let n = DateTime::from_timestamp_millis(ms).map_or_else(NaiveDateTime::default, |d| d.naive_utc());
        Self { y: n.year(), m: n.month(), d: n.day(), h: n.hour(), mi: n.minute(), s: n.second() }
    }

    fn date(self) -> NaiveDate {
        NaiveDate::from_ymd_opt(self.y, self.m, self.d).unwrap_or_default()
    }

    fn day_num(self) -> i64 {
        i64::from(self.y) * 10_000 + i64::from(self.m) * 100 + i64::from(self.d)
    }

    fn add_days(self, days: i64) -> Self {
        let d = self.date() + chrono::Duration::days(days);
        Self { y: d.year(), m: d.month(), d: d.day(), ..self }
    }

    /// 0 = domingo.
    fn weekday(self) -> u32 {
        self.date().weekday().num_days_from_sunday()
    }
}

fn days_between(a: Civil, b: Civil) -> i64 {
    (b.date() - a.date()).num_days()
}

/// Horário de parede num fuso → instante absoluto (epoch ms). Mesmo algoritmo de
/// duas passadas do original, que acerta a virada de horário de verão.
pub fn civil_to_instant(c: Civil, tz: Tz) -> i64 {
    let as_utc = c.as_utc_ms();
    let first = tz_offset_ms(as_utc, tz);
    let ts = as_utc - first;
    let second = tz_offset_ms(ts, tz);
    if second == first {
        ts
    } else {
        as_utc - second
    }
}

// ── Tokenização ──────────────────────────────────────────────────────────────

#[derive(Debug)]
struct Prop {
    name: String,
    params: HashMap<String, String>,
    value: String,
}

/// Desfaz o "line folding" (continuação começa com espaço ou tab).
fn unfold(raw: &str) -> Vec<String> {
    let normalized = raw.replace("\r\n", "\n").replace('\r', "\n");
    let mut out: Vec<String> = Vec::new();
    for line in normalized.split('\n') {
        if (line.starts_with(' ') || line.starts_with('\t')) && !out.is_empty() {
            if let Some(last) = out.last_mut() {
                last.push_str(&line[1..]);
            }
        } else if !line.is_empty() {
            out.push(line.to_string());
        }
    }
    out
}

fn unescape_text(v: &str) -> String {
    let mut out = String::with_capacity(v.len());
    let mut chars = v.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.peek().copied() {
            Some('n') | Some('N') => {
                out.push('\n');
                chars.next();
            }
            Some(',') => {
                out.push(',');
                chars.next();
            }
            Some(';') => {
                out.push(';');
                chars.next();
            }
            Some('\\') => {
                out.push('\\');
                chars.next();
            }
            _ => out.push('\\'),
        }
    }
    out
}

fn parse_prop(line: &str) -> Option<Prop> {
    // O ':' que separa nome/valor é o primeiro fora de aspas.
    let mut colon = None;
    let mut quoted = false;
    for (i, ch) in line.char_indices() {
        match ch {
            '"' => quoted = !quoted,
            ':' if !quoted => {
                colon = Some(i);
                break;
            }
            _ => {}
        }
    }
    let colon = colon?;
    let (head, value) = (&line[..colon], &line[colon + 1..]);
    let mut segments = head.split(';');
    let name = segments.next().unwrap_or("").to_uppercase();
    let mut params = HashMap::new();
    for seg in segments {
        if let Some((k, v)) = seg.split_once('=') {
            params.insert(k.to_uppercase(), v.trim_matches('"').to_string());
        }
    }
    Some(Prop { name, params, value: value.to_string() })
}

// ── Datas do iCalendar ───────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy)]
struct IcsDate {
    civil: Civil,
    tz: Tz,
    instant: i64,
    all_day: bool,
}

fn re(cell: &'static OnceLock<Regex>, pattern: &str) -> &'static Regex {
    cell.get_or_init(|| Regex::new(pattern).expect("regex fixa"))
}

fn parse_ics_date(prop: &Prop, default_tz: Tz) -> Option<IcsDate> {
    static DATE_ONLY: OnceLock<Regex> = OnceLock::new();
    static DATE_PREFIX: OnceLock<Regex> = OnceLock::new();
    static DATE_TIME: OnceLock<Regex> = OnceLock::new();

    let raw = prop.value.trim();
    let date_only = re(&DATE_ONLY, r"^(\d{4})(\d{2})(\d{2})$").captures(raw);
    if date_only.is_some() || prop.params.get("VALUE").map(String::as_str) == Some("DATE") {
        let m = date_only.or_else(|| re(&DATE_PREFIX, r"^(\d{4})(\d{2})(\d{2})").captures(raw))?;
        // Dia inteiro: meia-noite no fuso de exibição do app.
        let civil = Civil { y: m[1].parse().ok()?, m: m[2].parse().ok()?, d: m[3].parse().ok()?, h: 0, mi: 0, s: 0 };
        civil.naive()?;
        return Some(IcsDate { civil, tz: default_tz, instant: civil_to_instant(civil, default_tz), all_day: true });
    }

    let dt = re(&DATE_TIME, r"^(\d{4})(\d{2})(\d{2})T(\d{2})(\d{2})(\d{2})(Z)?$").captures(raw)?;
    let civil = Civil {
        y: dt[1].parse().ok()?,
        m: dt[2].parse().ok()?,
        d: dt[3].parse().ok()?,
        h: dt[4].parse().ok()?,
        mi: dt[5].parse().ok()?,
        s: dt[6].parse().ok()?,
    };
    civil.naive()?;
    if dt.get(7).is_some() {
        return Some(IcsDate { civil, tz: Tz::UTC, instant: civil.as_utc_ms(), all_day: false });
    }
    let tz = resolve_time_zone(prop.params.get("TZID").map(String::as_str), default_tz);
    Some(IcsDate { civil, tz, instant: civil_to_instant(civil, tz), all_day: false })
}

/// DURATION do RFC: `P[n]W` | `P[n]DT[n]H[n]M[n]S`. Devolve minutos.
fn parse_duration(value: &str) -> Option<i64> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let m = re(&RE, r"^([+-])?P(?:(\d+)W)?(?:(\d+)D)?(?:T(?:(\d+)H)?(?:(\d+)M)?(?:(\d+)S)?)?$").captures(value.trim())?;
    let n = |i: usize| m.get(i).and_then(|x| x.as_str().parse::<i64>().ok()).unwrap_or(0);
    let sign = if m.get(1).map(|x| x.as_str()) == Some("-") { -1 } else { 1 };
    let seconds = n(6) as f64;
    Some(sign * (n(2) * 7 * 24 * 60 + n(3) * 24 * 60 + n(4) * 60 + n(5) + (seconds / 60.0).round() as i64))
}

// ── RRULE ────────────────────────────────────────────────────────────────────

const WEEKDAY_CODES: [&str; 7] = ["SU", "MO", "TU", "WE", "TH", "FR", "SA"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Freq {
    Daily,
    Weekly,
    Monthly,
    Yearly,
}

#[derive(Debug, Clone, Copy)]
struct ByDay {
    /// `2TU` = 2ª terça; `-1FR` = última sexta.
    ordinal: Option<i32>,
    day: u32,
}

#[derive(Debug)]
struct RRule {
    freq: Freq,
    interval: i64,
    count: Option<i64>,
    until_instant: Option<i64>,
    by_day: Vec<ByDay>,
    by_month_day: Vec<i32>,
    by_month: Vec<u32>,
    wkst: u32,
}

fn numbers(raw: Option<&String>) -> Vec<i32> {
    raw.map(String::as_str)
        .unwrap_or("")
        .split(',')
        .filter_map(|n| n.trim().parse::<i32>().ok())
        .filter(|n| *n != 0)
        .collect()
}

fn parse_rrule(value: &str, default_tz: Tz) -> Option<RRule> {
    static BYDAY: OnceLock<Regex> = OnceLock::new();
    let parts: HashMap<String, String> = value
        .split(';')
        .filter_map(|chunk| chunk.split_once('='))
        .filter(|(k, _)| !k.is_empty())
        .map(|(k, v)| (k.to_uppercase(), v.to_string()))
        .collect();

    // SECONDLY/MINUTELY/HOURLY não fazem sentido num calendário de tarefas.
    let freq = match parts.get("FREQ").map(|f| f.to_uppercase()).as_deref() {
        Some("DAILY") => Freq::Daily,
        Some("WEEKLY") => Freq::Weekly,
        Some("MONTHLY") => Freq::Monthly,
        Some("YEARLY") => Freq::Yearly,
        _ => return None,
    };

    let until_instant = parts.get("UNTIL").and_then(|u| {
        parse_ics_date(&Prop { name: "UNTIL".into(), params: HashMap::new(), value: u.clone() }, default_tz)
            .map(|d| d.instant)
    });

    let by_day = parts
        .get("BYDAY")
        .map(String::as_str)
        .unwrap_or("")
        .split(',')
        .filter(|t| !t.is_empty())
        .filter_map(|token| {
            let m = re(&BYDAY, r"(?i)^([+-]?\d+)?(SU|MO|TU|WE|TH|FR|SA)$").captures(token.trim())?;
            let day = WEEKDAY_CODES.iter().position(|c| c.eq_ignore_ascii_case(&m[2]))? as u32;
            Some(ByDay { ordinal: m.get(1).and_then(|o| o.as_str().parse().ok()), day })
        })
        .collect();

    let wkst = parts
        .get("WKST")
        .map(|w| w.to_uppercase())
        .and_then(|w| WEEKDAY_CODES.iter().position(|c| *c == w))
        .map_or(1, |p| p as u32);

    Some(RRule {
        freq,
        interval: parts.get("INTERVAL").and_then(|i| i.parse::<i64>().ok()).filter(|i| *i >= 1).unwrap_or(1),
        count: parts.get("COUNT").and_then(|c| c.parse().ok()),
        until_instant,
        by_day,
        by_month_day: numbers(parts.get("BYMONTHDAY")),
        by_month: numbers(parts.get("BYMONTH")).into_iter().filter_map(|m| u32::try_from(m).ok()).collect(),
        wkst,
    })
}

fn days_in_month(y: i32, m: u32) -> u32 {
    let next = if m == 12 { NaiveDate::from_ymd_opt(y + 1, 1, 1) } else { NaiveDate::from_ymd_opt(y, m + 1, 1) };
    next.and_then(|n| n.pred_opt()).map_or(30, |d| d.day())
}

/// Início da semana (segundo WKST) que contém a data.
fn week_start(c: Civil, wkst: u32) -> Civil {
    c.add_days(-i64::from((c.weekday() + 7 - wkst) % 7))
}

fn matches_by_day(c: Civil, rule: &RRule) -> bool {
    if rule.by_day.is_empty() {
        return true;
    }
    let dow = c.weekday();
    rule.by_day.iter().any(|bd| {
        if bd.day != dow {
            return false;
        }
        let Some(ordinal) = bd.ordinal else { return true };
        if rule.freq == Freq::Monthly {
            let nth = ((c.d - 1) / 7 + 1) as i32;
            if ordinal > 0 {
                return nth == ordinal;
            }
            let from_end = ((days_in_month(c.y, c.m) - c.d) / 7 + 1) as i32;
            return from_end == -ordinal;
        }
        // Ordinais anuais (ex.: 3ª segunda do ano) são raros; trata como simples.
        true
    })
}

/// A data civil é uma ocorrência válida da regra iniciada em `start`?
fn matches_rule(c: Civil, start: Civil, rule: &RRule) -> bool {
    if !rule.by_month.is_empty() && !rule.by_month.contains(&c.m) {
        return false;
    }
    match rule.freq {
        Freq::Daily => days_between(start, c) % rule.interval == 0 && matches_by_day(c, rule),
        Freq::Weekly => {
            let diff = days_between(week_start(start, rule.wkst), week_start(c, rule.wkst));
            if diff % 7 != 0 || (diff / 7) % rule.interval != 0 {
                return false;
            }
            if rule.by_day.is_empty() {
                return c.weekday() == start.weekday();
            }
            matches_by_day(c, rule)
        }
        Freq::Monthly => {
            let months = i64::from(c.y - start.y) * 12 + i64::from(c.m) - i64::from(start.m);
            if months % rule.interval != 0 {
                return false;
            }
            if !rule.by_day.is_empty() {
                return matches_by_day(c, rule);
            }
            if !rule.by_month_day.is_empty() {
                let last = days_in_month(c.y, c.m) as i32;
                return rule.by_month_day.iter().any(|&n| if n > 0 { n == c.d as i32 } else { last + n + 1 == c.d as i32 });
            }
            c.d == start.d
        }
        Freq::Yearly => {
            if i64::from(c.y - start.y) % rule.interval != 0 {
                return false;
            }
            if rule.by_month.is_empty() && c.m != start.m {
                return false;
            }
            if !rule.by_day.is_empty() {
                return matches_by_day(c, rule);
            }
            if !rule.by_month_day.is_empty() {
                return rule.by_month_day.contains(&(c.d as i32));
            }
            c.d == start.d
        }
    }
}

// ── Eventos ──────────────────────────────────────────────────────────────────

#[derive(Debug, Default, Clone)]
struct RawEvent {
    uid: String,
    summary: String,
    description: String,
    location: String,
    url: String,
    organizer: String,
    conference: String,
    start: Option<IcsDate>,
    end: Option<IcsDate>,
    duration_minutes: Option<i64>,
    rrule: Option<String>,
    exdates: Vec<i64>,
    recurrence_id: Option<IcsDate>,
    cancelled: bool,
}

/// Uma ocorrência concreta, pronta para virar tarefa.
#[derive(Debug, Clone)]
pub struct IcsOccurrence {
    pub uid: String,
    /// `uid` para evento simples, `uid#<slot>` para cada ocorrência de uma série
    /// (o slot é o horário ORIGINAL: remarcar atualiza a tarefa em vez de criar outra).
    pub key: String,
    pub summary: String,
    pub start: DateTime<chrono::Utc>,
    pub duration_minutes: i64,
    pub all_day: bool,
    pub location: String,
    pub description: String,
    pub url: String,
    pub organizer: String,
    pub recurring: bool,
}

pub struct ParseOptions {
    pub default_time_zone: Tz,
    pub window_start: DateTime<chrono::Utc>,
    pub window_end: DateTime<chrono::Utc>,
    pub max_per_event: usize,
    pub max_total: usize,
}

impl ParseOptions {
    pub fn new(default_time_zone: Tz, window_start: DateTime<chrono::Utc>, window_end: DateTime<chrono::Utc>) -> Self {
        Self { default_time_zone, window_start, window_end, max_per_event: 400, max_total: 3000 }
    }
}

#[derive(Debug)]
pub struct ParseResult {
    pub occurrences: Vec<IcsOccurrence>,
    pub calendar_name: Option<String>,
    /// `true` quando algum teto foi atingido e o feed foi truncado.
    pub truncated: bool,
}

const DEFAULT_DURATION_MINUTES: i64 = 60;

fn collect_events(raw: &str, default_tz: Tz) -> (Vec<RawEvent>, Option<String>) {
    let mut events = Vec::new();
    let mut calendar_name = None;
    let mut current: Option<RawEvent> = None;
    // VTIMEZONE traz DTSTART/RRULE próprios das regras de horário de verão;
    // usamos a base de fusos do chrono-tz, então o bloco inteiro é ignorado.
    let mut skip_depth = 0usize;
    let mut feed_tz = default_tz;

    for line in unfold(raw) {
        let Some(prop) = parse_prop(&line) else { continue };

        match prop.name.as_str() {
            "BEGIN" => {
                let kind = prop.value.to_uppercase();
                if kind == "VEVENT" && skip_depth == 0 {
                    current = Some(RawEvent::default());
                } else if kind != "VCALENDAR" && current.is_none() {
                    skip_depth += 1;
                } else if current.is_some() && kind != "VEVENT" {
                    skip_depth += 1; // VALARM dentro do evento
                }
                continue;
            }
            "END" => {
                let kind = prop.value.to_uppercase();
                if skip_depth > 0 {
                    skip_depth -= 1;
                } else if kind == "VEVENT" {
                    if let Some(ev) = current.take() {
                        if !ev.uid.is_empty() && ev.start.is_some() {
                            events.push(ev);
                        }
                    }
                }
                continue;
            }
            _ => {}
        }
        if skip_depth > 0 {
            continue;
        }

        let Some(ev) = current.as_mut() else {
            match prop.name.as_str() {
                "X-WR-CALNAME" => {
                    let name = unescape_text(&prop.value).trim().to_string();
                    calendar_name = (!name.is_empty()).then_some(name);
                }
                "X-WR-TIMEZONE" => feed_tz = resolve_time_zone(Some(&prop.value), default_tz),
                _ => {}
            }
            continue;
        };

        let text = || unescape_text(&prop.value).trim().to_string();
        match prop.name.as_str() {
            "UID" => ev.uid = prop.value.trim().to_string(),
            "SUMMARY" => ev.summary = text(),
            "DESCRIPTION" => ev.description = text(),
            "LOCATION" => ev.location = text(),
            "URL" => ev.url = prop.value.trim().to_string(),
            "ORGANIZER" => {
                let cn = prop.params.get("CN").map(|c| unescape_text(c)).unwrap_or_default();
                ev.organizer = if cn.is_empty() {
                    let v = prop.value.trim();
                    v.get(..7).filter(|p| p.eq_ignore_ascii_case("mailto:")).map_or(v, |_| &v[7..]).trim().to_string()
                } else {
                    cn
                };
            }
            "X-GOOGLE-CONFERENCE" => ev.conference = prop.value.trim().to_string(),
            "DTSTART" => ev.start = parse_ics_date(&prop, feed_tz),
            "DTEND" => ev.end = parse_ics_date(&prop, feed_tz),
            "DURATION" => ev.duration_minutes = parse_duration(&prop.value),
            "RRULE" => ev.rrule = Some(prop.value.trim().to_string()),
            "EXDATE" => {
                for piece in prop.value.split(',') {
                    let p = Prop { name: "EXDATE".into(), params: prop.params.clone(), value: piece.to_string() };
                    if let Some(d) = parse_ics_date(&p, feed_tz) {
                        ev.exdates.push(d.instant);
                    }
                }
            }
            "RECURRENCE-ID" => ev.recurrence_id = parse_ics_date(&prop, feed_tz),
            "STATUS" => ev.cancelled = prop.value.trim().eq_ignore_ascii_case("CANCELLED"),
            _ => {}
        }
    }
    (events, calendar_name)
}

fn duration_of(ev: &RawEvent) -> i64 {
    if let Some(d) = ev.duration_minutes.filter(|d| *d > 0) {
        return d;
    }
    if let (Some(start), Some(end)) = (ev.start, ev.end) {
        let minutes = ((end.instant - start.instant) as f64 / 60_000.0).round() as i64;
        if minutes > 0 {
            return minutes;
        }
    }
    if ev.start.is_some_and(|s| s.all_day) {
        return 24 * 60;
    }
    DEFAULT_DURATION_MINUTES
}

fn to_occurrence(ev: &RawEvent, key: String, start_instant: i64, recurring: bool) -> IcsOccurrence {
    IcsOccurrence {
        uid: ev.uid.clone(),
        key,
        summary: if ev.summary.is_empty() { "(sem título)".into() } else { ev.summary.clone() },
        start: DateTime::from_timestamp_millis(start_instant).unwrap_or_default(),
        duration_minutes: duration_of(ev),
        all_day: ev.start.is_some_and(|s| s.all_day),
        location: ev.location.clone(),
        description: ev.description.clone(),
        url: if ev.url.is_empty() { ev.conference.clone() } else { ev.url.clone() },
        organizer: ev.organizer.clone(),
        recurring,
    }
}

/// Lê um feed .ics e devolve as ocorrências dentro da janela pedida.
/// Nunca falha por conteúdo malformado: linha sem sentido é ignorada, porque um
/// feed quebrado deve degradar a sync, não derrubá-la.
pub fn parse_ics(raw: &str, opts: &ParseOptions) -> ParseResult {
    let win_start = opts.window_start.timestamp_millis();
    let win_end = opts.window_end.timestamp_millis();
    let (events, calendar_name) = collect_events(raw, opts.default_time_zone);

    // Ocorrências remarcadas/canceladas chegam como VEVENTs separados com o mesmo
    // UID + RECURRENCE-ID apontando para o horário original.
    let mut overrides: HashMap<String, RawEvent> = HashMap::new();
    let mut masters: Vec<RawEvent> = Vec::new();
    for ev in events {
        match ev.recurrence_id {
            Some(rid) => {
                overrides.insert(format!("{}#{}", ev.uid, rid.instant), ev);
            }
            None => masters.push(ev),
        }
    }

    let mut occurrences: Vec<IcsOccurrence> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut truncated = false;

    // `false` = o teto total foi atingido e o feed foi truncado.
    let push = |occ: IcsOccurrence, seen: &mut HashSet<String>, occurrences: &mut Vec<IcsOccurrence>| -> bool {
        if seen.contains(&occ.key) {
            return true;
        }
        if occurrences.len() >= opts.max_total {
            return false;
        }
        seen.insert(occ.key.clone());
        occurrences.push(occ);
        true
    };

    // Teto de varredura: ~60 anos. Séries antigas com COUNT precisam ser contadas
    // desde o início, mas nunca indefinidamente.
    const MAX_SCAN_DAYS: i64 = 22_000;

    'events: for ev in &masters {
        let Some(start) = ev.start else { continue };
        let rule = ev.rrule.as_deref().and_then(|r| parse_rrule(r, start.tz));

        let Some(rule) = rule else {
            if ev.cancelled {
                continue;
            }
            let end = start.instant + duration_of(ev) * 60_000;
            if end <= win_start || start.instant >= win_end {
                continue;
            }
            if !push(to_occurrence(ev, ev.uid.clone(), start.instant, false), &mut seen, &mut occurrences) {
                truncated = true;
                break 'events;
            }
            continue;
        };

        let exdates: HashSet<i64> = ev.exdates.iter().copied().collect();
        let duration = duration_of(ev) * 60_000;
        let (mut emitted, mut matched) = (0usize, 0i64);
        let win_end_day = Civil::from_utc_ms(win_end + 86_400_000).day_num();

        for scanned in 0..=MAX_SCAN_DAYS {
            let cursor = start.civil.add_days(scanned);
            if cursor.day_num() > win_end_day {
                break;
            }
            if rule.count.is_some_and(|c| matched >= c) {
                break;
            }
            if !matches_rule(cursor, start.civil, &rule) {
                continue;
            }

            let slot = civil_to_instant(cursor, start.tz);
            if rule.until_instant.is_some_and(|u| slot > u) {
                break;
            }
            matched += 1;

            if exdates.contains(&slot) {
                continue;
            }
            let override_ev = overrides.get(&format!("{}#{}", ev.uid, slot));
            let source = override_ev.unwrap_or(ev);
            if source.cancelled {
                continue;
            }

            let actual_start = override_ev.and_then(|o| o.start).map_or(slot, |s| s.instant);
            let actual_duration = override_ev.map_or(duration, |o| duration_of(o) * 60_000);
            if actual_start + actual_duration <= win_start || actual_start >= win_end {
                continue;
            }

            if !push(to_occurrence(source, format!("{}#{}", ev.uid, slot), actual_start, true), &mut seen, &mut occurrences) {
                truncated = true;
                break;
            }
            emitted += 1;
            if emitted >= opts.max_per_event {
                truncated = true;
                break;
            }
        }
        if occurrences.len() >= opts.max_total {
            break;
        }
    }

    occurrences.sort_by_key(|o| o.start);
    ParseResult { occurrences, calendar_name, truncated }
}

// ── Apresentação ─────────────────────────────────────────────────────────────

fn meeting_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    re(
        &RE,
        r#"(?i)https?://[^\s<>"']*(meet\.google\.com|zoom\.us|teams\.microsoft\.com|teams\.live\.com|whereby\.com|meet\.jit\.si)[^\s<>"']*"#,
    )
}

/// Primeiro link de videoconferência encontrado no evento.
pub fn meeting_link(occ: &IcsOccurrence) -> Option<String> {
    [&occ.url, &occ.location, &occ.description]
        .into_iter()
        .filter(|f| !f.is_empty())
        .find_map(|f| meeting_re().find(f))
        .map(|m| m.as_str().trim_end_matches(['.', ',', ';', ')']).to_string())
}

/// Corpo de `tasks.details` montado a partir da ocorrência.
pub fn occurrence_details(occ: &IcsOccurrence, max_chars: usize) -> Option<String> {
    static TAGS: OnceLock<Regex> = OnceLock::new();
    static BLANKS: OnceLock<Regex> = OnceLock::new();
    static NEWLINES: OnceLock<Regex> = OnceLock::new();

    let mut lines: Vec<String> = Vec::new();
    if !occ.location.is_empty() && !meeting_re().is_match(&occ.location) {
        lines.push(format!("📍 {}", occ.location));
    }
    if let Some(link) = meeting_link(occ) {
        lines.push(format!("🔗 {link}"));
    }
    if !occ.organizer.is_empty() {
        lines.push(format!("👤 {}", occ.organizer));
    }

    let stripped = re(&TAGS, r"<[^>]+>").replace_all(&occ.description, " ");
    let spaced = re(&BLANKS, r"[ \t]+").replace_all(&stripped, " ");
    let body = re(&NEWLINES, r"\n{3,}").replace_all(&spaced, "\n\n").trim().to_string();
    if !body.is_empty() {
        if !lines.is_empty() {
            lines.push(String::new());
        }
        lines.push(if body.chars().count() > max_chars {
            format!("{}…", body.chars().take(max_chars).collect::<String>())
        } else {
            body
        });
    }

    let out = lines.join("\n").trim().to_string();
    (!out.is_empty()).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;

    const SP: Tz = chrono_tz::America::Sao_Paulo;

    fn window(from: &str, to: &str) -> (DateTime<Utc>, DateTime<Utc>) {
        let p = |s: &str| DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc);
        (p(from), p(to))
    }

    fn parse(ics: &str, from: &str, to: &str) -> ParseResult {
        let (a, b) = window(from, to);
        parse_ics(ics, &ParseOptions::new(SP, a, b))
    }

    fn cal(body: &str) -> String {
        format!("BEGIN:VCALENDAR\r\nVERSION:2.0\r\nX-WR-CALNAME:Agenda\\, Teste\r\n{body}END:VCALENDAR\r\n")
    }

    #[test]
    fn simple_event_with_tzid_and_calendar_name() {
        let ics = cal("BEGIN:VEVENT\r\nUID:a1\r\nSUMMARY:Reuni\\,ao\r\nDTSTART;TZID=America/Sao_Paulo:20261210T090000\r\nDTEND;TZID=America/Sao_Paulo:20261210T100000\r\nEND:VEVENT\r\n");
        let r = parse(&ics, "2026-12-01T00:00:00Z", "2027-01-01T00:00:00Z");
        assert_eq!(r.calendar_name.as_deref(), Some("Agenda, Teste"));
        assert_eq!(r.occurrences.len(), 1);
        let o = &r.occurrences[0];
        assert_eq!(o.key, "a1");
        assert_eq!(o.summary, "Reuni,ao");
        assert_eq!(o.start, Utc.with_ymd_and_hms(2026, 12, 10, 12, 0, 0).unwrap()); // 09h em UTC-3
        assert_eq!(o.duration_minutes, 60);
    }

    #[test]
    fn event_outside_window_is_dropped() {
        let ics = cal("BEGIN:VEVENT\r\nUID:a\r\nDTSTART:20300101T100000Z\r\nEND:VEVENT\r\n");
        assert!(parse(&ics, "2026-12-01T00:00:00Z", "2027-12-01T00:00:00Z").occurrences.is_empty());
    }

    #[test]
    fn all_day_event_is_midnight_local_and_24h() {
        let ics = cal("BEGIN:VEVENT\r\nUID:d\r\nDTSTART;VALUE=DATE:20261225\r\nEND:VEVENT\r\n");
        let o = &parse(&ics, "2026-12-01T00:00:00Z", "2027-01-01T00:00:00Z").occurrences[0];
        assert!(o.all_day);
        assert_eq!(o.duration_minutes, 1440);
        assert_eq!(o.start, Utc.with_ymd_and_hms(2026, 12, 25, 3, 0, 0).unwrap());
    }

    #[test]
    fn weekly_rule_with_exdate_and_override() {
        let ics = cal(
            "BEGIN:VEVENT\r\nUID:w\r\nSUMMARY:Semanal\r\nDTSTART:20261201T120000Z\r\nDURATION:PT30M\r\nRRULE:FREQ=WEEKLY;BYDAY=TU;COUNT=4\r\nEXDATE:20261208T120000Z\r\nEND:VEVENT\r\n\
             BEGIN:VEVENT\r\nUID:w\r\nSUMMARY:Remarcada\r\nRECURRENCE-ID:20261215T120000Z\r\nDTSTART:20261215T150000Z\r\nEND:VEVENT\r\n",
        );
        let r = parse(&ics, "2026-12-01T00:00:00Z", "2027-02-01T00:00:00Z");
        let got: Vec<_> = r.occurrences.iter().map(|o| (o.summary.as_str(), o.start.to_rfc3339())).collect();
        assert_eq!(
            got,
            vec![
                ("Semanal", "2026-12-01T12:00:00+00:00".to_string()),
                ("Remarcada", "2026-12-15T15:00:00+00:00".to_string()),
                ("Semanal", "2026-12-22T12:00:00+00:00".to_string()),
            ]
        );
        // A chave usa o horário ORIGINAL, não o remarcado.
        assert!(r.occurrences[1].key.starts_with("w#"));
        assert_eq!(r.occurrences[1].key, format!("w#{}", Utc.with_ymd_and_hms(2026, 12, 15, 12, 0, 0).unwrap().timestamp_millis()));
    }

    #[test]
    fn cancelled_event_is_skipped() {
        let ics = cal("BEGIN:VEVENT\r\nUID:c\r\nDTSTART:20261210T100000Z\r\nSTATUS:CANCELLED\r\nEND:VEVENT\r\n");
        assert!(parse(&ics, "2026-12-01T00:00:00Z", "2027-01-01T00:00:00Z").occurrences.is_empty());
    }

    #[test]
    fn monthly_last_friday_and_until() {
        let ics = cal("BEGIN:VEVENT\r\nUID:m\r\nDTSTART:20261225T100000Z\r\nRRULE:FREQ=MONTHLY;BYDAY=-1FR;UNTIL=20270301T000000Z\r\nEND:VEVENT\r\n");
        let days: Vec<String> = parse(&ics, "2026-12-01T00:00:00Z", "2027-12-01T00:00:00Z")
            .occurrences
            .iter()
            .map(|o| o.start.format("%Y-%m-%d").to_string())
            .collect();
        assert_eq!(days, vec!["2026-12-25", "2027-01-29", "2027-02-26"]);
    }

    #[test]
    fn daily_rule_keeps_local_hour_across_dst() {
        // Nova York muda para o horário de verão em 08/03/2026: 09h local = 14h UTC antes, 13h UTC depois.
        let ics = cal("BEGIN:VEVENT\r\nUID:ny\r\nDTSTART;TZID=America/New_York:20260306T090000\r\nRRULE:FREQ=DAILY;COUNT=4\r\nEND:VEVENT\r\n");
        let hours: Vec<u32> = parse(&ics, "2026-03-01T00:00:00Z", "2026-04-01T00:00:00Z")
            .occurrences
            .iter()
            .map(|o| o.start.hour())
            .collect();
        assert_eq!(hours, vec![14, 14, 13, 13]);
    }

    #[test]
    fn windows_timezone_names_are_mapped() {
        let ics = cal("BEGIN:VEVENT\r\nUID:o\r\nDTSTART;TZID=E. South America Standard Time:20261210T090000\r\nEND:VEVENT\r\n");
        let o = &parse(&ics, "2026-12-01T00:00:00Z", "2027-01-01T00:00:00Z").occurrences[0];
        assert_eq!(o.start.hour(), 12);
    }

    #[test]
    fn folded_lines_vtimezone_and_alarms_are_handled() {
        let ics = cal(
            "BEGIN:VTIMEZONE\r\nTZID:X\r\nBEGIN:STANDARD\r\nDTSTART:19700101T000000\r\nRRULE:FREQ=YEARLY\r\nEND:STANDARD\r\nEND:VTIMEZONE\r\n\
             BEGIN:VEVENT\r\nUID:f\r\nSUMMARY:Titulo muito\r\n  longo\r\nDTSTART:20261210T100000Z\r\nBEGIN:VALARM\r\nTRIGGER:-PT10M\r\nEND:VALARM\r\nEND:VEVENT\r\n",
        );
        let r = parse(&ics, "2026-12-01T00:00:00Z", "2027-01-01T00:00:00Z");
        assert_eq!(r.occurrences.len(), 1);
        assert_eq!(r.occurrences[0].summary, "Titulo muito longo");
    }

    #[test]
    fn garbage_does_not_panic() {
        let r = parse("isso não é um calendário\r\nBEGIN:VEVENT\r\nDTSTART:xx\r\n", "2026-12-01T00:00:00Z", "2027-01-01T00:00:00Z");
        assert!(r.occurrences.is_empty());
    }

    #[test]
    fn details_include_location_meeting_link_and_strip_html() {
        let occ = IcsOccurrence {
            uid: "u".into(),
            key: "u".into(),
            summary: "s".into(),
            start: Utc::now(),
            duration_minutes: 60,
            all_day: false,
            location: "Sala 3".into(),
            description: "<b>Pauta</b>   hoje https://meet.google.com/abc-defg-hij.".into(),
            url: String::new(),
            organizer: "Ana".into(),
            recurring: false,
        };
        let d = occurrence_details(&occ, 2000).unwrap();
        assert!(d.starts_with("📍 Sala 3\n🔗 https://meet.google.com/abc-defg-hij\n👤 Ana\n\n"));
        assert!(d.contains("Pauta hoje"));
        assert!(!d.contains("<b>"));
    }

    #[test]
    fn duration_parsing() {
        assert_eq!(parse_duration("PT1H30M"), Some(90));
        assert_eq!(parse_duration("P1W"), Some(10080));
        assert_eq!(parse_duration("-PT15M"), Some(-15));
        assert_eq!(parse_duration("lixo"), None);
    }
}
