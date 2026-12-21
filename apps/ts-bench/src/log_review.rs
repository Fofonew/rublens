//! Reviews the automatic reads of a Rublens log.
//!
//! The log keeps the text of each read, not the image: the identification is
//! run again on that text, with the current code. The item size seen on screen
//! is not logged, so a short name shared by items of different sizes counts as
//! doubtful here even when the application could tell them apart.

use anyhow::{Context, Result};
use std::collections::BTreeMap;
use std::path::Path;
use ts_core::Catalog;
use ts_scan::{Confidence, Identification, MatchPolicy, identify_lines, identify_short};

/// A doubtful icon name counts as settled when a sure read follows within
/// this time (seconds): the tooltip or the reference icons.
const SETTLED_WITHIN: f64 = 3.5;

struct Read {
    at: f64,
    target: String,
    text: String,
    ident: Option<Identification>,
}

impl Read {
    fn sure(&self) -> bool {
        self.ident.as_ref().is_some_and(|i| i.confidence == Confidence::High)
    }
}

pub fn run(catalog: &Catalog, file: &Path, all: bool) -> Result<()> {
    let log = std::fs::read_to_string(file).with_context(|| file.display().to_string())?;
    let policy = MatchPolicy::default();
    let mut reads = Vec::new();
    let mut settled_by_icon = Vec::new();
    for line in log.lines() {
        let Some(at) = seconds(line) else { continue };
        if line.contains("auto scan: icon →") {
            settled_by_icon.push(at);
            continue;
        }
        let Some((target, text)) = parse(line) else { continue };
        let ident = match target {
            "Cell" => identify_short(catalog, text, None, &policy),
            _ => {
                let lines: Vec<String> = text.split(" | ").map(str::to_owned).collect();
                identify_lines(catalog, &lines, false, &policy)
            }
        };
        reads.push(Read { at, target: target.into(), text: text.into(), ident });
    }

    let name = |i: &Identification| catalog.item(i.item_index).map(|it| it.display_name()).unwrap_or_default();
    let mut silent: BTreeMap<String, usize> = BTreeMap::new();
    let (mut shown, mut settled) = (0, 0);
    for (n, r) in reads.iter().enumerate() {
        let after = |t: f64| t >= r.at && t - r.at <= SETTLED_WITHIN;
        let verdict = if r.sure() {
            shown += 1;
            "card"
        } else if r.target == "Cell"
            && (settled_by_icon.iter().any(|&t| after(t)) || reads[n + 1..].iter().any(|o| after(o.at) && o.target != "Cell" && o.sure()))
        {
            settled += 1;
            "settled"
        } else {
            "NOTHING"
        };
        let detail = match &r.ident {
            Some(i) => format!("{} ({:.0} %{})", name(i), i.score * 100.0, i.doubt.map(|d| format!(", {d:?}")).unwrap_or_default()),
            None => "unknown".into(),
        };
        let line = format!("{:<8} {:<8} \"{}\" → {detail}", verdict, r.target, r.text);
        if all {
            println!("{line}");
        } else if verdict == "NOTHING" {
            *silent.entry(line).or_default() += 1;
        }
    }
    for (line, count) in &silent {
        println!("{count:>4}× {line}");
    }
    println!(
        "\n{} reads: {shown} with a card at once, {settled} settled later, {} with nothing",
        reads.len(),
        silent.values().sum::<usize>()
    );
    Ok(())
}

/// Target and text of an automatic read: `… auto scan: Cell "RUB" → Roubles`.
fn parse(line: &str) -> Option<(&str, &str)> {
    let (_, rest) = line.split_once("auto scan: ")?;
    let (target, rest) = rest.split_once(" \"")?;
    let (text, _) = rest.rsplit_once("\" → ")?;
    matches!(target, "Cell" | "Tooltip" | "Inspect").then_some((target, text))
}

/// Seconds since the start of the month of a log line's timestamp.
fn seconds(line: &str) -> Option<f64> {
    let stamp = line.split_whitespace().next()?.strip_suffix('Z')?;
    let (date, time) = stamp.split_once('T')?;
    let day: f64 = date.rsplit('-').next()?.parse().ok()?;
    let mut parts = time.split(':').map(|p| p.parse::<f64>());
    let (h, m, s) = (parts.next()?.ok()?, parts.next()?.ok()?, parts.next()?.ok()?);
    Some(((day * 24.0 + h) * 60.0 + m) * 60.0 + s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log_lines_give_the_target_and_the_text() {
        let line = "2026-12-21T13:12:05.452457Z  INFO auto scan: Cell \"ER. PL\"ATE\" → UZI PRO backplate";
        assert_eq!(parse(line), Some(("Cell", "ER. PL\"ATE")));
        assert_eq!(parse("2026-12-21T13:12:05Z  INFO auto scan: icon → AK (4 candidates)"), None);
        let t = seconds(line).unwrap();
        assert!((t - ((21.0 * 24.0 + 13.0) * 3600.0 + 12.0 * 60.0 + 5.452457)).abs() < 1e-6);
    }
}
