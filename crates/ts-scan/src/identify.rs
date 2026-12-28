//! Read text → catalogue item.
//!
//! The vocabulary is closed: a perfect OCR is not needed, only a fuzzy match
//! followed by a confidence policy. In case of doubt (low score, two different
//! names too close, cut title), the result is marked uncertain and the other
//! candidates are kept.

use ts_core::matcher::FieldFilter;
use ts_core::text::normalize;
use ts_core::{Catalog, Match, SearchOptions};

/// Decision thresholds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MatchPolicy {
    /// Below this, no item is offered.
    pub min_score: f32,
    /// From this score, with enough lead over the next one, the result is
    /// sure.
    pub confident_score: f32,
    /// Minimum lead over the first candidate with another name.
    pub min_margin: f32,
    /// Number of other candidates kept for display.
    pub alternatives: usize,
}

impl Default for MatchPolicy {
    /// Measured on 34 real regions: good reads score ≥ 0.86, the only error
    /// (cut title) 0.54.
    fn default() -> Self {
        MatchPolicy { min_score: 0.5, confident_score: 0.8, min_margin: 0.05, alternatives: 3 }
    }
}

/// Confidence level of an identification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Confidence {
    High,
    Low,
}

/// Reason for a doubt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Doubt {
    /// Score below [`MatchPolicy::confident_score`].
    LowScore,
    /// Another item, with a different name, has an almost equal score.
    Ambiguous,
    /// The text touches the edge of the capture: the name may be truncated.
    Clipped,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Identification {
    pub item_index: usize,
    pub score: f32,
    pub confidence: Confidence,
    pub doubt: Option<Doubt>,
    /// Other candidates (names different from the first one), from most to
    /// least likely.
    pub alternatives: Vec<Match>,
}

impl Identification {
    /// The round is known: the read is sure, or it only hesitates between ammo
    /// packs of the same round ("(30 pcs)" or "(120 pcs)").
    pub fn sure_round(&self, catalog: &Catalog) -> bool {
        let round = |index: usize| catalog.item(index).and_then(|i| i.pack_of.as_deref());
        self.confidence == Confidence::High
            || (!self.alternatives.is_empty()
                && round(self.item_index).is_some_and(|r| self.alternatives.iter().all(|m| round(m.item_index) == Some(r))))
    }
}

/// Identifies the item whose full name was read, on one or several lines.
///
/// The game adds lines under the name (price, "The trader cannot buy this
/// item.") and wraps long names. So the whole text is tried first, then
/// without its last lines, and a shorter one wins only when it is clearly
/// better, or better and sure when the longer one is doubtful. A plate in its slot is announced as "FR. PLATE: name - 132/55": the
/// name alone is tried too.
pub fn identify_lines(catalog: &Catalog, lines: &[String], clipped: bool, policy: &MatchPolicy) -> Option<Identification> {
    let mut best: Option<Identification> = None;
    for n in (1..=lines.len()).rev() {
        let whole = lines[..n].join(" ");
        for text in std::iter::once(whole.as_str()).chain(slot_item(&whole)) {
            let Some(found) = identify(catalog, text, clipped, policy) else { continue };
            let better = |b: &Identification| {
                let settles = found.confidence == Confidence::High && b.confidence == Confidence::Low;
                found.score > b.score + if settles { 0.0 } else { policy.min_margin }
            };
            if best.as_ref().is_none_or(better) {
                best = Some(found);
            }
        }
    }
    best
}

/// The name in "FR. PLATE: name - 132/55" (slot, name, durability).
fn slot_item(text: &str) -> Option<&str> {
    let (_, rest) = text.split_once(": ")?;
    let is_durability = |s: &str| s.contains('/') && s.chars().all(|c| c.is_ascii_digit() || matches!(c, '/' | '.' | ',' | ' '));
    Some(match rest.rsplit_once(" - ") {
        Some((name, end)) if is_durability(end) => name,
        _ => rest,
    })
}

/// Identifies the item whose full name was read.
pub fn identify(catalog: &Catalog, text: &str, clipped: bool, policy: &MatchPolicy) -> Option<Identification> {
    if text.trim().is_empty() {
        return None;
    }
    let opts = SearchOptions {
        fields: FieldFilter::NameOnly,
        limit: policy.alternatives + 4,
        min_score: policy.min_score,
        ..SearchOptions::default()
    };
    let found = catalog.search(text, &opts);
    let first = found.first().map(|_| decide(catalog, text, clipped, policy, found.clone()));
    if first.as_ref().is_some_and(|i| i.confidence == Confidence::High) {
        return first;
    }
    // In doubt: compare again without what the OCR confuses in the game font.
    pack_without_count(catalog, text, clipped)
        .or_else(|| closest_name(catalog, text, clipped, policy))
        .or_else(|| shortened_name(catalog, text, clipped))
        .or_else(|| round_without_caliber(catalog, text, clipped))
        .or(first)
}

/// Decision on the results of a search, best first (at least one).
fn decide(catalog: &Catalog, text: &str, clipped: bool, policy: &MatchPolicy, found: Vec<Match>) -> Identification {
    let mut found = found.into_iter();
    let best = found.next().expect("at least one result");
    let best_name = normalized_name(catalog, best.item_index);

    // Exact homonyms (same displayed name) are not a reading ambiguity: only
    // different names are kept as alternatives.
    let alternatives: Vec<Match> =
        found.filter(|m| normalized_name(catalog, m.item_index) != best_name).take(policy.alternatives).collect();

    let doubt = if best.score < policy.confident_score {
        Some(Doubt::LowScore)
    } else if best.score < 1.0 && alternatives.first().is_some_and(|m| best.score - m.score < policy.min_margin) {
        // A perfect read is never ambiguous, however close the next name is.
        Some(Doubt::Ambiguous)
    } else if clipped && (best.score < policy.confident_score + 0.1 || is_fragment(text, &best_name)) {
        // Title at the edge of the image: doubtful only if the read is
        // imperfect or clearly shorter than the name found.
        Some(Doubt::Clipped)
    } else {
        None
    };
    let confidence = if doubt.is_none() { Confidence::High } else { Confidence::Low };
    Identification { item_index: best.item_index, score: best.score, confidence, doubt, alternatives }
}

/// Ammo pack whose number of rounds was not read, or read as letters: "PS gs ammo
/// pack pcs)" for "PS gs ammo pack (30 pcs)", "(IDC pcs)" for "(100 pcs)". The
/// rest of the name must be there. Sure when the count is one of the sizes once
/// its look-alikes are merged, or when the round comes in one size of pack;
/// otherwise the other sizes, and only them, are the alternatives.
fn pack_without_count(catalog: &Catalog, text: &str, clipped: bool) -> Option<Identification> {
    // A name may have its own parentheses: "MK 255 Mod 0 (RRLP) ammo pack".
    let end = text.rsplit_once('(');
    let count = end.and_then(|(_, end)| pack_count(end));
    let stuck_count = count.is_none() && end.is_some_and(|(_, end)| end.starts_with(|c: char| c.is_ascii_digit()));
    if clipped || stuck_count {
        return None;
    }
    let text = match end {
        Some((name, _)) if count.is_some() => name.trim(),
        _ => text.trim(),
    };
    // What is left of "(30 pcs)", if anything: one word without a digit.
    let without_end = text.rsplit_once(' ').filter(|(_, end)| !end.contains(|c: char| c.is_ascii_digit())).map(|(start, _)| start);
    let read: Vec<String> = std::iter::once(text).chain(without_end).map(folded_name).collect();
    let mut packs: Vec<usize> = Vec::new();
    for (i, item) in catalog.items().iter().enumerate().filter(|(_, item)| item.pack_of.is_some()) {
        let Some((name, _)) = item.name.rsplit_once('(') else { continue };
        if read.contains(&folded_name(name)) {
            packs.push(i);
        }
    }
    let round = |i: usize| catalog.item(i).and_then(|item| item.pack_of.as_deref());
    // The size that was read first, if it exists.
    let size = |i: usize| catalog.item(i).and_then(|item| pack_count(item.name.rsplit_once('(')?.1));
    let is_read = |i: usize| count.is_some() && size(i) == count;
    packs.sort_by_key(|&i| !is_read(i));
    let &best = packs.first()?;
    if packs.iter().any(|&i| round(i) != round(best)) {
        return None;
    }
    let score = FOLDED_WEIGHT * read[0].chars().count() as f32 / folded_name(&catalog.item(best)?.name).chars().count() as f32;
    let mut names = vec![normalized_name(catalog, best)];
    let mut alternatives = Vec::new();
    for &i in &packs[1..] {
        let name = normalized_name(catalog, i);
        if !is_read(best) && !names.contains(&name) {
            names.push(name);
            alternatives.push(Match { item_index: i, field: ts_core::matcher::NameField::Name, score });
        }
    }
    let (confidence, doubt) = if alternatives.is_empty() { (Confidence::High, None) } else { (Confidence::Low, Some(Doubt::Ambiguous)) };
    Some(Identification { item_index: best, score, confidence, doubt, alternatives })
}

/// The count at the start of "100 pcs)", the letters that look like digits in the
/// game font replaced: "IDC" → "100". `None` when the first word is not a count.
fn pack_count(end: &str) -> Option<String> {
    let (word, _) = end.trim_start().split_once(' ')?;
    let is_count = word.chars().count() <= 4 && word.chars().all(char::is_alphanumeric);
    is_count.then(|| fold_digits(&word.to_lowercase()).replace('c', "0"))
}

/// Most characters a sure read may have wrong, as a share of the name.
const MAX_WRONG: f32 = 0.12;

/// The item whose name is the closest to the read text once look-alike
/// characters are merged ("KMZ IP59" → "KMZ 1P59", "762x51" → "7.62x51"), when
/// no other name is nearly as close. When some are, the closest one still comes
/// first, as a doubt: "R cps gzh" is an "LPS" before it is a "PS".
///
/// Names are counted in wrong characters, not in score: in a long name, the
/// digit that tells two magazines apart weighs almost nothing in a score.
/// About 5,500 names are compared, so this only runs on doubtful reads.
fn closest_name(catalog: &Catalog, text: &str, clipped: bool, policy: &MatchPolicy) -> Option<Identification> {
    let read: Vec<char> = folded_name(text).chars().collect();
    if read.is_empty() || clipped {
        return None;
    }
    let limit = (read.len() as f32 * MAX_WRONG) as usize * WRONG;
    // Another name counts as nearly as close up to one more wrong character.
    let near = |wrong: usize| if wrong == 0 { 0 } else { wrong + WRONG };
    let mut names: Vec<(usize, usize)> = Vec::new();
    for (i, item) in catalog.items().iter().enumerate() {
        let name: Vec<char> = folded_name(&item.name).chars().collect();
        if name.len().abs_diff(read.len()) * WRONG <= limit + WRONG {
            let wrong = misread_distance(&read, &name);
            if wrong <= limit + WRONG {
                names.push((wrong, i));
            }
        }
    }
    names.sort_unstable();
    let &(wrong, best) = names.first().filter(|n| n.0 <= limit)?;
    let best_name = normalized_name(catalog, best);
    let score = |wrong: usize| FOLDED_WEIGHT * (1.0 - wrong as f32 / (WRONG * read.len()) as f32);
    let others: Vec<(usize, usize)> = names[1..].iter().copied().filter(|&(_, i)| normalized_name(catalog, i) != best_name).collect();
    let rivals = others.iter().take_while(|o| o.0 <= near(wrong)).count();
    if others.first().is_some_and(|o| o.0 == wrong) || rivals > policy.alternatives {
        return None;
    }
    let (confidence, doubt) = if rivals == 0 { (Confidence::High, None) } else { (Confidence::Low, Some(Doubt::Ambiguous)) };
    let alternatives = others
        .iter()
        .take(if rivals == 0 { policy.alternatives } else { rivals })
        .map(|&(w, i)| Match { item_index: i, field: ts_core::matcher::NameField::Name, score: score(w) })
        .collect();
    Some(Identification { item_index: best, score: score(wrong), confidence, doubt, alternatives })
}

/// The only round whose name ends with the text read, its caliber lost: "Blackout
/// AP" for ".300 Blackout AP". The price on the next line is not part of it.
fn round_without_caliber(catalog: &Catalog, text: &str, clipped: bool) -> Option<Identification> {
    if clipped || text.split_whitespace().count() < 2 {
        return None;
    }
    let read = folded_name(text);
    let mut found: Option<usize> = None;
    for (i, item) in catalog.items().iter().enumerate().filter(|(_, item)| item.ammo.is_some()) {
        if item.name.split_once(' ').is_some_and(|(_, end)| folded_name(end) == read) {
            if found.is_some_and(|other| normalized_name(catalog, other) != normalized_name(catalog, i)) {
                return None;
            }
            found = Some(i);
        }
    }
    let item_index = found?;
    Some(Identification { item_index, score: FOLDED_WEIGHT, confidence: Confidence::High, doubt: None, alternatives: Vec::new() })
}

/// Fewest words of a shortened name: two common words ("Weapon parts") say
/// too little.
const SHORTENED_WORDS: usize = 4;

/// The only item whose name has all the words read, in the same order: the
/// game sometimes writes a shorter name than the data ("RPD 7.62x39 Buben box"
/// for "RPD 7.62x39 Buben 100-round box").
fn shortened_name(catalog: &Catalog, text: &str, clipped: bool) -> Option<Identification> {
    let words = |s: &str| -> Vec<String> { s.split_whitespace().map(folded).filter(|w| !w.is_empty()).collect() };
    let read = words(text);
    if clipped || read.len() < SHORTENED_WORDS {
        return None;
    }
    let length = |words: &[String]| words.iter().map(|w| w.chars().count()).sum::<usize>() as f32;
    let mut found: Option<(usize, f32)> = None;
    for (i, item) in catalog.items().iter().enumerate() {
        let name = words(&item.name);
        let mut rest = name.iter();
        if !read.iter().all(|w| rest.any(|n| n == w)) {
            continue;
        }
        match found {
            Some((other, _)) if normalized_name(catalog, other) != normalized_name(catalog, i) => return None,
            Some(_) => {}
            None => found = Some((i, length(&read) / length(&name))),
        }
    }
    let (item_index, share) = found?;
    Some(Identification { item_index, score: FOLDED_WEIGHT * share, confidence: Confidence::High, doubt: None, alternatives: Vec::new() })
}

/// A short name of at least this many characters, read at least this well, is
/// sure when no other name comes close: "PlexigBss" can only be "Plexiglass".
const CLEAR_LENGTH: usize = 6;
const CLEAR_SCORE: f32 = 0.7;

/// Ranking bonus for a candidate whose size matches the item seen.
const SIZE_BONUS: f32 = 0.1;

/// Identifies the item whose **short name** (printed on its icon) was read.
///
/// Short names are brief and sometimes shared: `cells`, the item size seen in
/// the grid (in cells, either way round), breaks ties between candidates. Two
/// different items with the same short name and the same size stay ambiguous
/// (low confidence).
pub fn identify_short(catalog: &Catalog, text: &str, cells: Option<(u32, u32)>, policy: &MatchPolicy) -> Option<Identification> {
    if text.trim().is_empty() {
        return None;
    }
    let opts = SearchOptions { fields: FieldFilter::ShortNameOnly, limit: 16, min_score: policy.min_score, ..SearchOptions::default() };
    let fits = |m: &Match| {
        let Some((w, h)) = cells else { return false };
        catalog.item(m.item_index).is_some_and(|i| {
            let (iw, ih) = (u32::from(i.width.max(1)), u32::from(i.height.max(1)));
            (iw, ih) == (w, h) || (ih, iw) == (w, h)
        })
    };
    let rank = |m: &Match| m.score + if fits(m) { SIZE_BONUS } else { 0.0 };
    let mut found = catalog.search(text, &opts);
    // Second pass, immune to the game font's confusions (slashed zero read
    // as "O" or "a", "1" read as "I"…): "DVL-IO" → "DVL-10".
    // Only if the raw read is not already sure (~2 ms over 5,500 items).
    let sure = found.first().is_some_and(|m| m.score >= policy.confident_score);
    let read = folded(text);
    for (i, item) in catalog.items().iter().enumerate() {
        if sure || item.short_name.is_empty() {
            continue;
        }
        let score = similarity(&read, &folded(&item.short_name)) * FOLDED_WEIGHT;
        if score < policy.min_score {
            continue;
        }
        match found.iter_mut().find(|m| m.item_index == i) {
            Some(m) => m.score = m.score.max(score),
            None => found.push(Match { item_index: i, field: ts_core::matcher::NameField::ShortName, score }),
        }
    }
    found.sort_by(|a, b| rank(b).total_cmp(&rank(a)));
    let mut found = found.into_iter();
    let best = found.next()?;
    let best_name = normalized_name(catalog, best.item_index);
    let alternatives: Vec<Match> =
        found.filter(|m| normalized_name(catalog, m.item_index) != best_name).take(policy.alternatives).collect();
    // The other names are all below `min_score`.
    let clear = alternatives.is_empty() && fits(&best) && best.score >= CLEAR_SCORE && read.chars().count() >= CLEAR_LENGTH;

    let doubt = if best.score < policy.confident_score && !clear {
        Some(Doubt::LowScore)
    } else if alternatives.first().is_some_and(|m| rank(&best) - rank(m) < policy.min_margin) {
        Some(Doubt::Ambiguous)
    } else {
        None
    };
    let confidence = if doubt.is_none() { Confidence::High } else { Confidence::Low };
    Some(Identification { item_index: best.item_index, score: best.score, confidence, doubt, alternatives })
}

/// Weight of a match found by merging look-alike letters and digits: a bit
/// below an exact read.
const FOLDED_WEIGHT: f32 = 0.96;

/// Normalized text with look-alike characters merged. A stroke read as a
/// punctuation mark is an "l" or an "i" ("T-P\\ug" → "T-Plug"): it is put back
/// before the normalization drops it.
///
/// An "a" of the game font is sometimes read as "ë" ("Grand" → "Grënd"), and a
/// slashed "O" as "Û".
///
/// Quotes stuck to a name are read as letters, and a wide "U" as two strokes:
/// "UBEY" with its quotes comes out as l'IJBEY'l.
///
/// An "m" is sometimes read as "rn", and a 9 as a "g": "9x39mm PAB-9" comes out
/// as "gx39rnm PAB-g".
fn folded(s: &str) -> String {
    let s = s.replace("l'", " ").replace("'l", " ").replace(['|', '!', '\\'], "l").replace('ë', "a").replace(['û', 'Û'], "o");
    fold_digits(&normalize(&s).replace("ij", "u").replace("rn", "m"))
}

/// Same for a full name, where an 8 read as an "e" or a "B" is merged too:
/// "7.62x51mm M80" comes out as "7.62x51mrn Mea". No two full names become equal
/// this way; some short names would ("M855" and "MBSS").
pub(crate) fn folded_name(s: &str) -> String {
    folded(s).replace(['b', 'e'], "8")
}

/// Maps the characters that the OCR confuses in the game font to a single
/// representative (applied to both sides of the comparison).
fn fold_digits(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            'o' | 'q' | 'a' | 'd' | 'ø' => '0',
            'i' | 'l' => '1',
            's' => '5',
            'g' => '9',
            ' ' => ' ',
            c => c,
        })
        .filter(|c| *c != ' ')
        .collect()
}

/// Similarity from 0 to 1 (1 − edit distance / longest length).
fn similarity(a: &str, b: &str) -> f32 {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let n = a.len().max(b.len());
    if n == 0 { 0.0 } else { 1.0 - edit_distance(&a, &b) as f32 / n as f32 }
}

/// Number of characters to change, add or remove to go from `a` to `b`.
pub(crate) fn edit_distance(a: &[char], b: &[char]) -> usize {
    weighted_distance(a, b, 1, |_, _| 1)
}

/// Weight of a wrong character in [`misread_distance`].
const WRONG: usize = 2;

/// Same between two folded names, in units of [`WRONG`]: characters that the OCR
/// is known to confuse count for half. An 8 or a 4 is sometimes read as an "a"
/// ("M80" → "Maa", "x54" → "xsa"), and an "L" as a "c" ("LPS" → "cps"). They are not merged: that would
/// make some names equal.
fn misread_distance(read: &[char], name: &[char]) -> usize {
    weighted_distance(read, name, WRONG, |r, n| if matches!((r, n), ('0', '8' | '4') | ('c', '1')) { WRONG / 2 } else { WRONG })
}

/// `gap`: cost of a character added or removed; `change`: of one replaced.
fn weighted_distance(a: &[char], b: &[char], gap: usize, change: impl Fn(char, char) -> usize) -> usize {
    let mut prev: Vec<usize> = (0..=b.len()).map(|j| j * gap).collect();
    let mut cur = vec![0; b.len() + 1];
    for (i, ca) in a.iter().enumerate() {
        cur[0] = (i + 1) * gap;
        for (j, cb) in b.iter().enumerate() {
            let changed = if ca == cb { 0 } else { change(*ca, *cb) };
            cur[j + 1] = (prev[j] + changed).min(prev[j + 1] + gap).min(cur[j] + gap);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

/// The read text covers only part of the name (less than 85% of the characters).
fn is_fragment(text: &str, name: &str) -> bool {
    let read = normalize(text).chars().count() as f32;
    let full = name.chars().count() as f32;
    read < 0.85 * full
}

fn normalized_name(catalog: &Catalog, index: usize) -> String {
    catalog.item(index).map(|i| normalize(&i.name)).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use ts_core::{DataOrigin, FleaMarket, GameMode, Item, ItemFlags, Locale};

    fn item(id: &str, name: &str) -> Item {
        Item {
            id: id.into(),
            name: name.into(),
            short_name: name.split_whitespace().next().unwrap_or_default().into(),
            normalized_name: name.to_lowercase().replace(' ', "-"),
            width: 1,
            height: 1,
            base_price: 1000,
            flags: ItemFlags::empty(),
            last_low_price: Some(5000),
            avg24h_price: Some(5200),
            low24h_price: None,
            high24h_price: None,
            change_last48h_percent: None,
            last_offer_count: None,
            updated: Some(100),
            min_level_for_flea: None,
            sell_to_trader: vec![],
            grid_image_link: None,
            icon_link: None,
            background_color: None,
            wiki_page: None,
            ammo: None,
            pack_of: None,
            default_preset: None,
        }
    }

    fn catalog() -> Catalog {
        let items = vec![
            item("salewa", "Salewa first aid kit"),
            item("grizzly", "Grizzly medical kit"),
            item("m1", "PMAG 30 5.56x45 STANAG 30-round magazine"),
            item("m2", "PMAG 40 5.56x45 STANAG 40-round magazine"),
            item("twin1", "Mechanical key"),
            item("twin2", "Mechanical key"),
        ];
        Catalog::new(GameMode::Regular, Locale::En, DataOrigin::Network, 0, items, vec![], FleaMarket::default())
    }

    #[test]
    fn exact_read_is_confident() {
        let c = catalog();
        let id = identify(&c, "Salewa first aid kit", false, &MatchPolicy::default()).unwrap();
        assert_eq!(c.item(id.item_index).unwrap().id, "salewa");
        assert_eq!(id.confidence, Confidence::High);
    }

    #[test]
    fn noisy_read_still_finds_the_item() {
        let c = catalog();
        let id = identify(&c, "Sa1ewa flrst ald kit", false, &MatchPolicy::default()).unwrap();
        assert_eq!(c.item(id.item_index).unwrap().id, "salewa");
    }

    #[test]
    fn near_identical_names_are_ambiguous_when_the_digit_is_lost() {
        let c = catalog();
        let id = identify(&c, "PMAG 5.56x45 STANAG -round magazine", false, &MatchPolicy::default()).unwrap();
        assert_eq!(id.confidence, Confidence::Low);
        assert!(!id.alternatives.is_empty());
    }

    fn named(names: &[&str]) -> Catalog {
        let items = names.iter().map(|n| item(n, n)).collect();
        Catalog::new(GameMode::Regular, Locale::En, DataOrigin::Network, 0, items, vec![], FleaMarket::default())
    }

    fn sure_name(c: &Catalog, lines: &[&str]) -> Option<String> {
        let lines: Vec<String> = lines.iter().map(|l| (*l).to_owned()).collect();
        identify_lines(c, &lines, false, &MatchPolicy::default())
            .filter(|i| i.confidence == Confidence::High)
            .map(|i| c.item(i.item_index).unwrap().name.clone())
    }

    #[test]
    fn a_misread_round_is_the_closest_one() {
        let round = |name: &str| Item {
            ammo: Some(ts_core::ammo::AmmoStats {
                caliber: String::new(),
                projectiles: 1,
                damage: 50,
                penetration: 40,
                armor_damage: 0,
                fragmentation: 0.0,
                speed: 0,
                offers: vec![],
            }),
            ..item(name, name)
        };
        let names = [
            "7.62x51mm M80",
            "7.62x51mm M61",
            "7.62x51mm M62 Tracer",
            "7.62x54mm R PS gzh",
            "7.62x54mm R LPS gzh",
            ".300 Blackout AP",
            ".300 Blackout CBJ",
            "9x18mm PM PSO gzh",
            "9x19mm PM PSO gzh",
        ];
        let mut items: Vec<Item> = names.iter().map(|n| round(n)).collect();
        items.push(item("pack", ".300 Blackout AP ammo pack (50 pcs)"));
        let c = Catalog::new(GameMode::Regular, Locale::En, DataOrigin::Network, 0, items, vec![], FleaMarket::default());
        let read = |lines: &[&str]| {
            let lines: Vec<String> = lines.iter().map(|l| (*l).to_owned()).collect();
            identify_lines(&c, &lines, false, &MatchPolicy::default()).unwrap()
        };
        // Reads taken from a real log.
        for (lines, index) in [(vec!["7.62x51mm Maa"], 0), (vec!["Blackout AP", "P 15 225"], 5)] {
            let id = read(&lines);
            assert_eq!((id.item_index, id.confidence), (index, Confidence::High), "{lines:?}");
        }
        // One letter away from both: the likely one first, the other one told.
        for text in ["7.62x54mm R cps gzh", "7.62xsamm R cps gzh"] {
            let id = read(&[text, "P2 450"]);
            assert_eq!((id.item_index, id.confidence), (4, Confidence::Low), "{text}");
            assert!(id.score >= MatchPolicy::default().confident_score, "{text}: the card shows");
            assert_eq!(id.alternatives.iter().map(|m| m.item_index).collect::<Vec<_>>(), [3], "{text}");
        }
        // The price does not make a sure name doubtful.
        let guns = ["IWI UZI 9x19 submachine gun", "IWI UZI 9x19 submachine gun SD"];
        let guns = Catalog::new(
            GameMode::Regular,
            Locale::En,
            DataOrigin::Network,
            0,
            guns.iter().map(|n| item(n, n)).collect(),
            vec![],
            FleaMarket::default(),
        );
        let uzi = ["TWI IJZI 9x19 submachine gun".to_owned(), "p 59".to_owned()];
        let uzi = identify_lines(&guns, &uzi, false, &MatchPolicy::default()).unwrap();
        assert_eq!((uzi.item_index, uzi.confidence), (0, Confidence::High));
        // The caliber is lost and two rounds end the same way.
        assert_eq!(read(&["PM PSO gzh"]).confidence, Confidence::Low);
    }

    #[test]
    fn a_pack_whose_count_is_lost_is_still_the_right_round() {
        let pack = |name: &str, round: &str| Item { pack_of: Some(round.into()), ..item(name, name) };
        let items = vec![
            pack("5.45x39mm PS gs ammo pack (120 pcs)", "ps"),
            pack("5.45x39mm PS gs ammo pack (30 pcs)", "ps"),
            pack("5.45x39mm PRS gs ammo pack (30 pcs)", "prs"),
            pack("5.45x39mm BS gs ammo pack (30 pcs)", "bs"),
            pack("7.62x39mm SP ammo pack (20 pcs)", "sp"),
            pack("7.62x39mm HP ammo pack (20 pcs)", "hp"),
        ];
        let c = Catalog::new(GameMode::Regular, Locale::En, DataOrigin::Network, 0, items, vec![], FleaMarket::default());
        let read = |text: &str| identify_lines(&c, &[text.to_owned()], false, &MatchPolicy::default()).unwrap();
        // Reads taken from a real log. Two sizes: the round is sure, not the pack.
        let ps = read("5.45x3gmm PS gs ammo pack pcs)");
        assert_eq!(c.item(ps.item_index).unwrap().pack_of.as_deref(), Some("ps"));
        assert_eq!((ps.confidence, ps.alternatives.len()), (Confidence::Low, 1));
        assert!(ps.score >= MatchPolicy::default().confident_score && ps.sure_round(&c));
        // One size: nothing to hesitate about.
        let sp = read("7.62x39mm SP ammo pack pcs)");
        assert_eq!((sp.item_index, sp.confidence), (4, Confidence::High));
        // A count read as letters is still a count.
        for (text, index) in [("5.45x39mm PS gs ammo pack (I2D pcs)", 0), ("5.45x39mm PS gs ammo pack (3C pcs)", 1)] {
            let pack = read(text);
            assert_eq!((pack.item_index, pack.confidence), (index, Confidence::High), "{text}");
        }
        // A size that does not exist: the round is sure, not the pack.
        let wrong = read("5.45x39mm PS gs ammo pack (77 pcs)");
        assert!(wrong.confidence == Confidence::Low && wrong.sure_round(&c));
        // The round itself is misread: nothing is assumed.
        assert!(!read("5.45x39mm P gs ammo pack pcs)").sure_round(&c));
        assert_eq!(read("5.45x39mm PS gs ammo pack (30 pcs)").confidence, Confidence::High);
    }

    #[test]
    fn a_nine_read_as_a_g_and_an_m_as_two_letters() {
        let c = named(&["9x39mm SP-5 gs", "9x39mm SP-6 gs", "9x39mm PAB-9 gs", "9x39mm SPP gs", "9x39mm BP gs"]);
        // Reads taken from a real log.
        assert_eq!(sure_name(&c, &["gx39rnm PAB-g gs"]).as_deref(), Some("9x39mm PAB-9 gs"));
        assert_eq!(sure_name(&c, &["gx39rnm sp-6 gs"]).as_deref(), Some("9x39mm SP-6 gs"));
    }

    #[test]
    fn an_eight_read_as_a_letter() {
        let c = named(&["7.62x51mm M80", "7.62x51mm M80A1", "7.62x51mm M61", "7.62x51mm M62 Tracer", "7.62x51mm M993"]);
        // Read taken from a real log.
        assert_eq!(sure_name(&c, &["7.62x51mrn Mea"]).as_deref(), Some("7.62x51mm M80"));
        assert_eq!(sure_name(&c, &["7.62x51mm MBO"]).as_deref(), Some("7.62x51mm M80"));
    }

    #[test]
    fn twin_names_are_told_apart_by_the_character_that_differs() {
        let c = named(&[
            "KMZ 1P59 3-10x riflescope",
            "KMZ 1P69 3-10x riflescope",
            "Degtyarev RPD 7.62x39 machine gun",
            "Degtyarev RPDN 7.62x39 machine gun",
            "AR-15 5.56x45 Colt STANAG 30-round magazine",
            "AR-15 5.56x45 Colt STANAG 20-round magazine",
            "Awl",
        ]);
        // Reads taken from a real log, all refused before.
        for (read, name) in [
            ("KMZ IP59 3-10x riflescope", "KMZ 1P59 3-10x riflescope"),
            ("AWI", "Awl"),
            ("Degtyarev RPDN 762x39 machine gun", "Degtyarev RPDN 7.62x39 machine gun"),
            ("AR-15 5.56x45 Colt STANAG 30-round magazine", "AR-15 5.56x45 Colt STANAG 30-round magazine"),
        ] {
            assert_eq!(sure_name(&c, &[read]).as_deref(), Some(name), "{read}");
        }
        // The character that tells them apart was misread: still doubtful.
        assert_eq!(sure_name(&c, &["KMZ 1P?9 3-10x riflescope"]), None);
        assert_eq!(sure_name(&c, &["KMZ 1P89 3-10x riflescope"]), None);
    }

    #[test]
    fn quotes_read_as_letters() {
        let mask = |id: &str, short: &str| Item { short_name: short.into(), ..item(id, &format!("Welding mask {short}")) };
        let items = vec![mask("ubey", "\"UBEY\""), mask("zabey", "\"ZABEY\"")];
        let c = Catalog::new(GameMode::Regular, Locale::En, DataOrigin::Network, 0, items, vec![], FleaMarket::default());
        let id = identify_short(&c, "l'IJBEY'l", Some((1, 1)), &MatchPolicy::default()).unwrap();
        assert_eq!((c.item(id.item_index).unwrap().id.as_str(), id.confidence), ("ubey", Confidence::High));
    }

    #[test]
    fn lines_added_under_the_name_are_ignored() {
        let c = named(&["Weapon case", "Aseptic bandage", "Granit Br4 ballistic plate", "Granit Br5 ballistic plate"]);
        assert_eq!(sure_name(&c, &["Weapon case", "The trader cannot buy this item."]).as_deref(), Some("Weapon case"));
        assert_eq!(sure_name(&c, &["Aseptic bandage", "p 594"]).as_deref(), Some("Aseptic bandage"));
        assert_eq!(
            sure_name(&c, &["BK. PLATE: Granit Br4 ballistic plate - 132/55", "You can't modify ballistic plates."]).as_deref(),
            Some("Granit Br4 ballistic plate")
        );
        assert_eq!(sure_name(&c, &["Item found in raid"]), None);
    }

    #[test]
    fn a_name_the_game_shortens_is_found() {
        let c = named(&["RPD 7.62x39 Buben 100-round box", "RPD 7.62x39 520mm barrel", "Colt M4A1 rifle (Tan)", "Colt M4A1 rifle (Black)"]);
        assert_eq!(sure_name(&c, &["RPD 762x39 Buben box"]).as_deref(), Some("RPD 7.62x39 Buben 100-round box"));
        assert_eq!(sure_name(&c, &["RPD 7.62x39 box"]), None, "too few words");
        let c = named(&["Colt M4A1 5.56 assault rifle (Tan)", "Colt M4A1 5.56 assault rifle (Black)"]);
        assert_eq!(sure_name(&c, &["Colt M4A1 assault rifle"]), None, "two items fit");
    }

    #[test]
    fn a_wrapped_name_is_read_whole() {
        let c = named(&["Peltor ComTac VI headset", "Peltor ComTac VI headset (Coyote Brown)"]);
        let lines = ["Peltor ComTac VI headset (Coyote", "Brown)"];
        assert_eq!(sure_name(&c, &lines).as_deref(), Some("Peltor ComTac VI headset (Coyote Brown)"));
        assert_eq!(sure_name(&c, &["Peltor ComTac VI headset", "p 21 500"]).as_deref(), Some("Peltor ComTac VI headset"));
    }

    #[test]
    fn exact_homonyms_are_not_alternatives() {
        let c = catalog();
        let id = identify(&c, "Mechanical key", false, &MatchPolicy::default()).unwrap();
        assert!(id.alternatives.iter().all(|m| c.item(m.item_index).unwrap().name != "Mechanical key"));
        assert_eq!(id.confidence, Confidence::High);
    }

    #[test]
    fn complete_read_at_the_edge_stays_confident() {
        let c = catalog();
        let id = identify(&c, "PMAG 30 5.56x45 STANAG 30-round magazlne", true, &MatchPolicy::default()).unwrap();
        assert_eq!(c.item(id.item_index).unwrap().id, "m1");
        assert_eq!(id.confidence, Confidence::High);
    }

    fn short_catalog() -> Catalog {
        let mut salt = item("salt", "Salt");
        salt.short_name = "Salt".into();
        let mut pistol = item("aps", "Stechkin APS 9x18PM machine pistol");
        pistol.short_name = "APS".into();
        (pistol.width, pistol.height) = (2, 1);
        let mut mag = item("apsmag", "APS 9x18PM 20-round magazine");
        mag.short_name = "APS".into();
        (mag.width, mag.height) = (1, 1);
        let mut sight = item("rhd", "Vortex Razor HD Gen.2 1-6x24 30mm riflescope");
        sight.short_name = "Razor HD Gen.2".into();
        (sight.width, sight.height) = (2, 1);
        Catalog::new(GameMode::Regular, Locale::En, DataOrigin::Network, 0, vec![salt, pistol, mag, sight], vec![], FleaMarket::default())
    }

    #[test]
    fn short_names_are_split_by_size() {
        let c = short_catalog();
        let p = MatchPolicy::default();
        let id = identify_short(&c, "APS", Some((1, 2)), &p).unwrap();
        assert_eq!(c.item(id.item_index).unwrap().id, "aps");
        assert_eq!(id.confidence, Confidence::High);
        let id = identify_short(&c, "APS", Some((1, 1)), &p).unwrap();
        assert_eq!(c.item(id.item_index).unwrap().id, "apsmag");
        // Unknown size: two possible items.
        assert_eq!(identify_short(&c, "APS", None, &p).unwrap().confidence, Confidence::Low);
        let id = identify_short(&c, "Razor HD Gen.2", Some((2, 1)), &p).unwrap();
        assert_eq!(c.item(id.item_index).unwrap().id, "rhd");
        assert_eq!(c.item(identify_short(&c, "Sa1t", Some((1, 1)), &p).unwrap().item_index).unwrap().id, "salt");
    }

    #[test]
    fn digit_letter_confusions_are_forgiven() {
        let mut dvl = item("dvl", "DVL-10 7.62x51 10-round magazine");
        dvl.short_name = "DVL-10".into();
        let mut t5 = item("t5", "Lobaev Arms T-5000M .308 sniper rifle");
        t5.short_name = "T-5000M".into();
        let c = Catalog::new(GameMode::Regular, Locale::En, DataOrigin::Network, 0, vec![dvl, t5], vec![], FleaMarket::default());
        let p = MatchPolicy::default();
        for (read, id) in [("DVL-IO", "dvl"), ("T-saaaM", "t5")] {
            let got = identify_short(&c, read, None, &p).unwrap();
            assert_eq!(c.item(got.item_index).unwrap().id, id, "{read}");
            assert_eq!(got.confidence, Confidence::High, "{read}");
        }
        let mut plug = item("plug", "T-Shaped plug");
        plug.short_name = "T-Plug".into();
        let c = Catalog::new(GameMode::Regular, Locale::En, DataOrigin::Network, 0, vec![plug], vec![], FleaMarket::default());
        assert_eq!(identify_short(&c, "T-P\\ug", None, &p).unwrap().confidence, Confidence::High);
        assert!((similarity("abc", "abd") - 2.0 / 3.0).abs() < 1e-6);
    }

    #[test]
    fn clipped_partial_read_is_flagged() {
        let c = catalog();
        let id = identify(&c, "first aid kit", true, &MatchPolicy::default());
        if let Some(id) = id {
            assert_eq!(id.confidence, Confidence::Low);
        }
        assert!(identify(&c, "   ", false, &MatchPolicy::default()).is_none());
    }

    #[test]
    fn a_long_short_name_like_no_other_is_sure_despite_a_bad_letter() {
        let policy = MatchPolicy::default();
        let c = named(&["Plexiglass", "Grand", "AFGlass", "Hexagon", "Hexogen"]);
        let sure = |text: &str, cells| {
            identify_short(&c, text, Some(cells), &policy)
                .filter(|i| i.confidence == Confidence::High)
                .map(|i| c.item(i.item_index).unwrap().name.clone())
        };
        // Real reads, on a light background.
        assert_eq!(sure("PlexigBss", (1, 1)).as_deref(), Some("Plexiglass"));
        assert_eq!(sure("NGrënd", (1, 1)).as_deref(), Some("Grand"));
        // Another size, or another name that is close: still doubtful.
        assert_eq!(sure("PlexigBss", (2, 1)), None);
        assert_eq!(sure("Hexxgxn", (1, 1)), None);
    }
}
