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
    let mut found = catalog.search(text, &opts).into_iter();
    let best = found.next()?;
    let best_name = normalized_name(catalog, best.item_index);

    // Exact homonyms (same displayed name) are not a reading ambiguity: only
    // different names are kept as alternatives.
    let alternatives: Vec<Match> =
        found.filter(|m| normalized_name(catalog, m.item_index) != best_name).take(policy.alternatives).collect();

    let doubt = if best.score < policy.confident_score {
        Some(Doubt::LowScore)
    } else if alternatives.first().is_some_and(|m| best.score - m.score < policy.min_margin) {
        Some(Doubt::Ambiguous)
    } else if clipped && (best.score < policy.confident_score + 0.1 || is_fragment(text, &best_name)) {
        // Title at the edge of the image: doubtful only if the read is
        // imperfect or clearly shorter than the name found.
        Some(Doubt::Clipped)
    } else {
        None
    };
    let confidence = if doubt.is_none() { Confidence::High } else { Confidence::Low };
    Some(Identification { item_index: best.item_index, score: best.score, confidence, doubt, alternatives })
}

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
    let folded = fold_digits(&normalize(text));
    for (i, item) in catalog.items().iter().enumerate() {
        if sure || item.short_name.is_empty() {
            continue;
        }
        let score = similarity(&folded, &fold_digits(&normalize(&item.short_name))) * FOLDED_WEIGHT;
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

    let doubt = if best.score < policy.confident_score {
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

/// Maps the characters that the OCR confuses in the game font to a single
/// representative (applied to both sides of the comparison).
fn fold_digits(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            'o' | 'q' | 'a' | 'ø' => '0',
            'i' | 'l' | '|' | '!' => '1',
            's' => '5',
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
    if n == 0 {
        return 0.0;
    }
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0; b.len() + 1];
    for (i, ca) in a.iter().enumerate() {
        cur[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            cur[j + 1] = (prev[j] + usize::from(ca != cb)).min(prev[j + 1] + 1).min(cur[j] + 1);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    1.0 - prev[b.len()] as f32 / n as f32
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
            ammo: None,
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
}
