//! Petites fonctions de temps, sans dépendance externe.

use std::time::{SystemTime, UNIX_EPOCH};

/// Heure actuelle en secondes Unix.
pub fn now_unix() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// Heure actuelle en millisecondes Unix.
pub fn now_unix_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// Parse un horodatage ISO-8601 UTC tel que renvoyé par l'API
/// (`2026-12-19T08:28:04.000Z`, `2026-12-19T08:28:04Z`). Les fractions de
/// seconde sont ignorées. Renvoie `None` si le format n'est pas reconnu.
pub fn parse_iso8601_utc(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    if b.len() < 19 || b[4] != b'-' || b[7] != b'-' || (b[10] != b'T' && b[10] != b' ') {
        return None;
    }
    let num = |r: std::ops::Range<usize>| -> Option<i64> { s.get(r)?.parse::<i64>().ok() };
    let (y, mo, d) = (num(0..4)?, num(5..7)?, num(8..10)?);
    let (h, mi, se) = (num(11..13)?, num(14..16)?, num(17..19)?);
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || se > 60 {
        return None;
    }
    let rest = &s[19..];
    let rest = rest.strip_prefix('.').map_or(rest, |r| r.trim_start_matches(|c: char| c.is_ascii_digit()));
    if !(rest.is_empty() || rest == "Z" || rest == "+00:00") {
        return None;
    }
    Some(days_from_civil(y, mo, d) * 86_400 + h * 3_600 + mi * 60 + se)
}

/// Algorithme de Howard Hinnant : jours depuis 1970-01-01.
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_api_timestamps() {
        assert_eq!(parse_iso8601_utc("1970-01-01T00:00:00.000Z"), Some(0));
        assert_eq!(parse_iso8601_utc("2026-12-19T08:28:04.000Z"), Some(1_797_668_884));
        assert_eq!(parse_iso8601_utc("2026-12-19T08:28:04Z"), Some(1_797_668_884));
        assert_eq!(parse_iso8601_utc("2000-02-29T12:00:00Z"), Some(951_825_600));
    }

    #[test]
    fn rejects_garbage() {
        assert_eq!(parse_iso8601_utc(""), None);
        assert_eq!(parse_iso8601_utc("2026-13-01T00:00:00Z"), None);
        assert_eq!(parse_iso8601_utc("2026-12-19T08:28:04+02:00"), None);
        assert_eq!(parse_iso8601_utc("hello world, not a date"), None);
    }
}
