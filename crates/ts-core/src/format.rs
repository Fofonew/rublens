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

/// Short amount for a small label: `9 450`, `28.1k`, `253k`, `1.25M`.
/// `decimal` is the decimal separator of the language.
pub fn compact(v: u64, decimal: char) -> String {
    let short = |unit: u64, decimals: usize, suffix: char| {
        let text = format!("{:.decimals$}", v as f64 / unit as f64);
        let text = if decimals > 0 { text.trim_end_matches('0').trim_end_matches('.') } else { &text };
        format!("{}{suffix}", text.replace('.', &decimal.to_string()))
    };
    match v {
        0..10_000 => group_thousands(v),
        10_000..99_950 => short(1000, 1, 'k'),
        99_950..999_500 => short(1000, 0, 'k'),
        999_500..99_950_000 => short(1_000_000, 2, 'M'),
        _ => short(1_000_000, 0, 'M'),
    }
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
    fn short_amounts() {
        let c = |v| compact(v, '.');
        assert_eq!([c(594), c(9_450), c(10_000), c(28_140)], ["594", "9\u{202F}450", "10k", "28.1k"]);
        assert_eq!([c(99_949), c(99_950), c(252_960), c(999_499)], ["99.9k", "100k", "253k", "999k"]);
        assert_eq!([c(999_500), c(1_250_000), c(12_000_000), c(150_000_000)], ["1M", "1.25M", "12M", "150M"]);
        assert_eq!(compact(28_140, ','), "28,1k");
    }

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
