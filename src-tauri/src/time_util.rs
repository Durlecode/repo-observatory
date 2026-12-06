use std::time::{SystemTime, UNIX_EPOCH};

use chrono::{DateTime, SecondsFormat, Utc};

pub fn format_millis(millis: i64) -> Option<String> {
    DateTime::<Utc>::from_timestamp_millis(millis)
        .map(|date| date.to_rfc3339_opts(SecondsFormat::Millis, true))
}

pub fn now_iso() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true)
}

pub fn parse_iso(value: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(value)
        .ok()
        .map(|date| date.with_timezone(&Utc))
}

pub fn normalize_iso(value: &str) -> Option<String> {
    parse_iso(value).map(|date| date.to_rfc3339_opts(SecondsFormat::Millis, true))
}

pub fn system_time_millis(value: SystemTime) -> Option<i64> {
    let duration = value.duration_since(UNIX_EPOCH).ok()?;
    i64::try_from(duration.as_millis()).ok()
}

pub fn now_millis() -> i64 {
    system_time_millis(SystemTime::now()).unwrap_or(0)
}

pub fn iso_from_system_time(value: SystemTime) -> Option<String> {
    system_time_millis(value).and_then(format_millis)
}
