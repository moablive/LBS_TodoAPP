//! Feed .ics exportado: as tarefas agendadas do usuário para Google/Outlook/Apple.

use chrono::{Duration, NaiveDateTime, Utc};
use sqlx::PgPool;

/// Recorrência simplificada do TodoAPP → RRULE (RFC 5545), para o outro lado
/// repetir o evento nativamente em vez de receber só a primeira ocorrência.
fn rrule(recurrence: &str) -> Option<&'static str> {
    Some(match recurrence {
        "daily" => "FREQ=DAILY",
        "weekdays" => "FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR",
        "weekly" => "FREQ=WEEKLY",
        "monthly" => "FREQ=MONTHLY",
        "yearly" => "FREQ=YEARLY",
        _ => return None,
    })
}

fn escape(text: &str) -> String {
    text.replace('\\', "\\\\").replace(';', "\\;").replace(',', "\\,").replace("\r\n", "\\n").replace('\n', "\\n")
}

/// Dobra a linha em 75 octetos sem partir um caractere UTF-8 ao meio.
fn fold(line: &str) -> String {
    let mut out = String::with_capacity(line.len() + line.len() / 70 * 3);
    let mut octets = 0usize;
    for ch in line.chars() {
        let width = ch.len_utf8();
        if octets + width > 75 {
            out.push_str("\r\n ");
            octets = 1;
        }
        out.push(ch);
        octets += width;
    }
    out
}

fn duration(minutes: i32) -> String {
    let (h, m) = (minutes / 60, minutes % 60);
    match (h, m) {
        (0, m) => format!("PT{m}M"),
        (h, 0) => format!("PT{h}H"),
        (h, m) => format!("PT{h}H{m}M"),
    }
}

type TaskRow = (String, String, Option<String>, NaiveDateTime, Option<i32>, Option<String>, Option<NaiveDateTime>);

struct Row {
    id: String,
    description: String,
    details: Option<String>,
    scheduled_at: NaiveDateTime,
    duration_minutes: Option<i32>,
    recurrence: Option<String>,
    completed: bool,
}

/// Uma tarefa recorrente nunca é cortada pelo filtro de 30 dias: a série pode ter
/// ocorrências futuras mesmo que a primeira data seja antiga.
pub async fn generate_user_ics_feed(db: &PgPool, user_id: &str) -> Result<String, sqlx::Error> {
    let since = (Utc::now() - Duration::days(30)).naive_utc();
    let rows: Vec<TaskRow> =
        sqlx::query_as(
            "SELECT id, description, details, scheduled_at, duration_minutes, recurrence, completed_at \
             FROM tasks WHERE user_id = $1 AND scheduled_at IS NOT NULL \
               AND (recurrence IS NOT NULL OR scheduled_at >= $2) \
             ORDER BY scheduled_at",
        )
        .bind(user_id)
        .bind(since)
        .fetch_all(db)
        .await?;

    let rows = rows.into_iter().map(|(id, description, details, scheduled_at, duration_minutes, recurrence, done)| Row {
        id,
        description,
        details,
        scheduled_at,
        duration_minutes,
        recurrence,
        completed: done.is_some(),
    });
    Ok(render(rows, Utc::now().naive_utc()))
}

fn render(rows: impl Iterator<Item = Row>, now: NaiveDateTime) -> String {
    let stamp = now.format("%Y%m%dT%H%M%SZ").to_string();
    let mut lines: Vec<String> = vec![
        "BEGIN:VCALENDAR".into(),
        "VERSION:2.0".into(),
        "PRODID:-//TodoAPP//Calendar Export//PT-BR".into(),
    ];
    for t in rows {
        lines.push("BEGIN:VEVENT".into());
        lines.push(format!("UID:{}", t.id));
        lines.push(format!("DTSTAMP:{stamp}"));
        lines.push(format!("DTSTART:{}", t.scheduled_at.format("%Y%m%dT%H%M%SZ")));
        lines.push(format!("DURATION:{}", duration(t.duration_minutes.filter(|d| *d > 0).unwrap_or(60))));
        lines.push(format!("SUMMARY:{}", escape(&t.description)));
        if let Some(d) = t.details.as_deref().filter(|d| !d.is_empty()) {
            lines.push(format!("DESCRIPTION:{}", escape(d)));
        }
        lines.push(format!("STATUS:{}", if t.completed { "CONFIRMED" } else { "TENTATIVE" }));
        if let Some(rule) = t.recurrence.as_deref().and_then(rrule) {
            lines.push(format!("RRULE:{rule}"));
        }
        lines.push("END:VEVENT".into());
    }
    lines.push("END:VCALENDAR".into());

    let mut out = lines.iter().map(|l| fold(l)).collect::<Vec<_>>().join("\r\n");
    out.push_str("\r\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;

    fn dt(h: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, 12, 2).unwrap().and_hms_opt(h, 30, 0).unwrap()
    }

    #[test]
    fn renders_event_with_recurrence_and_escaping() {
        let rows = vec![Row {
            id: "abc12345".into(),
            description: "Reunião; com, vírgula".into(),
            details: Some("linha1\nlinha2".into()),
            scheduled_at: dt(9),
            duration_minutes: Some(90),
            recurrence: Some("weekdays".into()),
            completed: false,
        }];
        let ics = render(rows.into_iter(), dt(12));
        assert!(ics.starts_with("BEGIN:VCALENDAR\r\nVERSION:2.0\r\n"));
        assert!(ics.contains("UID:abc12345\r\n"));
        assert!(ics.contains("DTSTART:20261202T093000Z\r\n"));
        assert!(ics.contains("DURATION:PT1H30M\r\n"));
        assert!(ics.contains("SUMMARY:Reunião\\; com\\, vírgula\r\n"));
        assert!(ics.contains("DESCRIPTION:linha1\\nlinha2\r\n"));
        assert!(ics.contains("RRULE:FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR\r\n"));
        assert!(ics.contains("STATUS:TENTATIVE\r\n"));
        assert!(ics.ends_with("END:VEVENT\r\nEND:VCALENDAR\r\n"));
    }

    #[test]
    fn empty_feed_is_a_valid_calendar() {
        let ics = render(std::iter::empty(), dt(12));
        assert_eq!(ics, "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//TodoAPP//Calendar Export//PT-BR\r\nEND:VCALENDAR\r\n");
    }

    #[test]
    fn long_lines_fold_at_75_octets_on_char_boundaries() {
        let folded = fold(&format!("SUMMARY:{}", "ã".repeat(60)));
        for part in folded.split("\r\n") {
            assert!(part.len() <= 76, "{}", part.len());
        }
        assert_eq!(folded.replace("\r\n ", ""), format!("SUMMARY:{}", "ã".repeat(60)));
    }

    #[test]
    fn duration_formats() {
        assert_eq!(duration(60), "PT1H");
        assert_eq!(duration(45), "PT45M");
        assert_eq!(duration(125), "PT2H5M");
    }
}
