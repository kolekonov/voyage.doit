use anyhow::{bail, Result};
use chrono::{Datelike, Duration, NaiveDate, NaiveTime};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DueStatus {
    Overdue,
    Today,
    Future,
    None,
}

pub fn classify_due_date(due_date: Option<&str>, today: NaiveDate) -> DueStatus {
    let Some(parsed) = due_date.and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok()) else {
        return DueStatus::None;
    };
    if parsed < today {
        DueStatus::Overdue
    } else if parsed == today {
        DueStatus::Today
    } else {
        DueStatus::Future
    }
}

pub fn parse_due_input(
    raw: &str,
    existing_date: Option<&str>,
    today: NaiveDate,
) -> Result<(Option<String>, Option<String>)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok((Some(today.format("%Y-%m-%d").to_string()), None));
    }

    let lower = trimmed.to_lowercase();
    if lower == "-" || lower == "clear" || lower == "none" {
        return Ok((None, None));
    }
    if lower == "tod" || lower == "today" {
        return Ok((Some(today.format("%Y-%m-%d").to_string()), None));
    }
    if lower == "tom" || lower == "tomorrow" {
        let tomorrow = today + Duration::days(1);
        return Ok((Some(tomorrow.format("%Y-%m-%d").to_string()), None));
    }

    if let Some(days_str) = lower.strip_prefix('+').and_then(|s| s.strip_suffix('d')) {
        if !days_str.is_empty() && days_str.bytes().all(|b| b.is_ascii_digit()) {
            if let Ok(days) = days_str.parse::<i64>() {
                let target = today + Duration::days(days);
                return Ok((Some(target.format("%Y-%m-%d").to_string()), None));
            }
        }
        bail!("Invalid date format");
    }

    let parts: Vec<&str> = trimmed.split_whitespace().collect();
    match parts.as_slice() {
        [single] => {
            if single.bytes().all(|b| b.is_ascii_digit()) {
                if let Ok(day) = single.parse::<u32>() {
                    if let Some(date) = NaiveDate::from_ymd_opt(today.year(), today.month(), day) {
                        return Ok((Some(date.format("%Y-%m-%d").to_string()), None));
                    }
                }
                bail!("Invalid date format");
            }
            if let Ok(date) = NaiveDate::parse_from_str(single, "%Y-%m-%d") {
                return Ok((Some(date.format("%Y-%m-%d").to_string()), None));
            }
            if let Ok(time) = NaiveTime::parse_from_str(single, "%H:%M") {
                let date_str = existing_date
                    .and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok())
                    .unwrap_or(today)
                    .format("%Y-%m-%d")
                    .to_string();
                return Ok((Some(date_str), Some(time.format("%H:%M").to_string())));
            }
            bail!("Invalid date format");
        }
        [date_part, time_part] => {
            let Ok(date) = NaiveDate::parse_from_str(date_part, "%Y-%m-%d") else {
                bail!("Invalid date format");
            };
            let Ok(time) = NaiveTime::parse_from_str(time_part, "%H:%M") else {
                bail!("Invalid date format");
            };
            Ok((
                Some(date.format("%Y-%m-%d").to_string()),
                Some(time.format("%H:%M").to_string()),
            ))
        }
        _ => bail!("Invalid date format"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    #[test]
    fn parse_due_input_supports_all_formats() {
        let today = d(2026, 12, 9);

        assert_eq!(
            parse_due_input("", None, today).unwrap(),
            (Some("2026-12-09".into()), None)
        );
        assert_eq!(
            parse_due_input("   ", None, today).unwrap(),
            (Some("2026-12-09".into()), None)
        );
        assert_eq!(parse_due_input("-", None, today).unwrap(), (None, None));
        assert_eq!(parse_due_input("clear", None, today).unwrap(), (None, None));

        assert_eq!(
            parse_due_input("7", None, today).unwrap(),
            (Some("2026-12-07".into()), None)
        );
        assert_eq!(
            parse_due_input("12", None, today).unwrap(),
            (Some("2026-12-12".into()), None)
        );
        assert!(parse_due_input("0", None, today).is_err());
        assert!(parse_due_input("32", None, today).is_err());

        assert_eq!(
            parse_due_input("tod", None, today).unwrap(),
            (Some("2026-12-09".into()), None)
        );
        assert_eq!(
            parse_due_input("Today", None, today).unwrap(),
            (Some("2026-12-09".into()), None)
        );

        assert_eq!(
            parse_due_input("tom", None, today).unwrap(),
            (Some("2026-12-10".into()), None)
        );
        assert_eq!(
            parse_due_input("tomorrow", None, today).unwrap(),
            (Some("2026-12-10".into()), None)
        );

        assert_eq!(
            parse_due_input("+3d", None, today).unwrap(),
            (Some("2026-12-12".into()), None)
        );

        assert_eq!(
            parse_due_input("2026-12-15", None, today).unwrap(),
            (Some("2026-12-15".into()), None)
        );
        assert_eq!(
            parse_due_input("2026-12-15 14:30", None, today).unwrap(),
            (Some("2026-12-15".into()), Some("14:30".into()))
        );

        assert_eq!(
            parse_due_input("18:00", Some("2026-12-20"), today).unwrap(),
            (Some("2026-12-20".into()), Some("18:00".into()))
        );
        assert_eq!(
            parse_due_input("18:00", None, today).unwrap(),
            (Some("2026-12-09".into()), Some("18:00".into()))
        );

        assert!(parse_due_input("not-a-date", None, today).is_err());
        assert!(parse_due_input("2026-99-99", None, today).is_err());
        assert!(parse_due_input("25:00", None, today).is_err());
        assert!(parse_due_input("+-1d", None, today).is_err());
    }

    #[test]
    fn classify_due_date_identifies_status() {
        let today = d(2026, 12, 9);
        assert_eq!(classify_due_date(None, today), DueStatus::None);
        assert_eq!(
            classify_due_date(Some("2026-12-08"), today),
            DueStatus::Overdue
        );
        assert_eq!(
            classify_due_date(Some("2026-12-09"), today),
            DueStatus::Today
        );
        assert_eq!(
            classify_due_date(Some("2026-12-10"), today),
            DueStatus::Future
        );
    }
}
