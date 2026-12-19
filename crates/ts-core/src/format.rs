//! Formatting of amounts and durations for display.

/// `88888` → `88 888 ₽` (narrow no-break space as the thousands separator).
pub fn rub(v: u64) -> String {
    let mut out = group_thousands(v);
    out.push_str(" ₽");
    out
}

/// `1234567` → `1 234 567`.
pub fn group_thousands(v: u64) -> String {
    let s = v.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3 + 2);
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push('\u{202F}');
        }
        out.push(c);
    }
    out
}

/// Amount in a currency: `12 345 ₽`, `$1 234`, `€987`.
pub fn money(v: u64, currency: &str) -> String {
    match currency {
        "RUB" => rub(v),
        "USD" => format!("${}", group_thousands(v)),
        "EUR" => format!("€{}", group_thousands(v)),
        other => format!("{} {other}", group_thousands(v)),
    }
}

/// Time elapsed since a Unix timestamp, in readable form. `day` is the
/// language's abbreviation for days ("d", "j").
pub fn ago(unix: i64, day: &str) -> String {
    ago_at(unix, crate::time::now_unix(), day)
}

/// Like [`ago`], with an explicit reference time (tests).
pub fn ago_at(unix: i64, now: i64, day: &str) -> String {
    let d = (now - unix).max(0);
    match d {
        0..60 => format!("{d} s"),
        60..3600 => format!("{} min", d / 60),
        3600..86_400 => format!("{} h {:02} min", d / 3600, (d % 3600) / 60),
        _ => format!("{} {day}", d / 86_400),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rubles() {
        assert_eq!(rub(0), "0 ₽");
        assert_eq!(rub(999), "999 ₽");
        assert_eq!(rub(88_888), "88\u{202F}888 ₽");
        assert_eq!(rub(1_234_567), "1\u{202F}234\u{202F}567 ₽");
    }

    #[test]
    fn currencies_and_durations() {
        assert_eq!(money(1234, "USD"), "$1\u{202F}234");
        assert_eq!(money(5, "EUR"), "€5");
        assert_eq!(ago_at(100, 130, "d"), "30 s");
        assert_eq!(ago_at(0, 3 * 3600 + 5 * 60, "d"), "3 h 05 min");
        assert_eq!(ago_at(0, 3 * 86_400, "d"), "3 d");
        assert_eq!(ago_at(0, 3 * 86_400, "j"), "3 j");
    }
}
