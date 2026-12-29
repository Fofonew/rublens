//! Settles a doubtful short-name read with the item icons.
//!
//! The text gives the candidates (all items sharing the short name, plus the
//! closest other names); the icon comparison picks one only when it clearly
//! wins. Otherwise the read stays doubtful and the caller waits for the
//! tooltip. Pure logic: the caller supplies the similarity of each candidate.

use crate::identify::{Confidence, Identification};
use ts_core::text::normalize;
use ts_core::{Catalog, ItemFlags, Match, NameField};

/// Thresholds of the icon decision.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct IconPolicy {
    /// Minimum similarity of the chosen icon (-1 to 1).
    pub min_similarity: f32,
    /// Minimum lead over the next candidate.
    pub min_margin: f32,
    /// Most candidates compared for one read.
    pub max_candidates: usize,
}

impl Default for IconPolicy {
    /// Measured on 25 real stash captures: the right icon scores 0.48 to 0.96
    /// and leads the next candidate by 0.1 to 0.5.
    fn default() -> Self {
        IconPolicy { min_similarity: 0.55, min_margin: 0.12, max_candidates: 40 }
    }
}

/// Items worth comparing for a short-name read: the text's best match, every
/// item sharing its short name with a fitting size, then the other text
/// candidates. No duplicates. Empty when more than `policy.max_candidates`
/// share the name: the right one could be among those left out, and one that
/// looks like it would pass for sure.
pub fn icon_candidates(catalog: &Catalog, ident: &Identification, cells: Option<(u32, u32)>, policy: &IconPolicy) -> Vec<usize> {
    let fits = |index: usize| {
        let Some((w, h)) = cells else { return true };
        catalog.item(index).is_some_and(|i| {
            let (iw, ih) = (u32::from(i.width.max(1)), u32::from(i.height.max(1)));
            (iw, ih) == (w, h) || (ih, iw) == (w, h)
        })
    };
    let mut out = vec![ident.item_index];
    if let Some(best) = catalog.item(ident.item_index) {
        let short = normalize(&best.short_name);
        if !short.is_empty() {
            let siblings = catalog
                .items()
                .iter()
                .enumerate()
                .filter(|(i, it)| *i != ident.item_index && normalize(&it.short_name) == short && fits(*i))
                .map(|(i, _)| i);
            out.extend(siblings);
        }
    }
    out.extend(ident.alternatives.iter().map(|m| m.item_index));
    let mut seen = std::collections::HashSet::new();
    out.retain(|i| seen.insert(*i));
    if out.len() > policy.max_candidates {
        out.clear();
    }
    out
}

/// Is the doubt between keys that differ by their number only ("Dorm 204",
/// "Dorm 220")? Their icons are alike: they cannot settle it.
pub fn only_the_number_tells(catalog: &Catalog, ident: &Identification) -> bool {
    let words = |index: usize| {
        let item = catalog.item(index).filter(|i| i.flags.contains(ItemFlags::KEYS))?;
        Some(normalize(&item.short_name).replace(|c: char| c.is_ascii_digit(), ""))
    };
    let Some(best) = words(ident.item_index) else { return false };
    let number = |index: usize| catalog.item(index).map(|i| normalize(&i.short_name));
    ident.alternatives.iter().any(|m| words(m.item_index).as_ref() == Some(&best) && number(m.item_index) != number(ident.item_index))
}

/// Picks the candidate whose icon clearly matches. `scores` gives, for each
/// candidate of [`icon_candidates`], its similarity, or `None` when its
/// reference icon is unavailable. `None` (still doubtful) unless every
/// candidate was compared and the best one wins by the margin.
pub fn resolve_with_icons(ident: &Identification, scores: &[(usize, Option<f32>)], policy: &IconPolicy) -> Option<Identification> {
    // A candidate we could not compare might be the right one.
    let mut known: Vec<(usize, f32)> = scores.iter().map(|&(i, s)| s.map(|s| (i, s))).collect::<Option<Vec<_>>>()?;
    known.sort_by(|a, b| b.1.total_cmp(&a.1));
    let &(best, score) = known.first()?;
    let runner_up = known.get(1).map_or(0.0, |r| r.1.max(0.0));
    if score < policy.min_similarity || score - runner_up < policy.min_margin {
        return None;
    }
    let alternatives = known[1..]
        .iter()
        .map(|&(i, s)| Match { item_index: i, field: NameField::ShortName, score: s.max(0.0) })
        .take(ident.alternatives.len().max(3))
        .collect();
    Some(Identification { item_index: best, score: ident.score, confidence: Confidence::High, doubt: None, alternatives })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::identify::Doubt;
    use ts_core::{DataOrigin, FleaMarket, GameMode, Item, Locale};

    #[test]
    fn a_cut_number_on_a_key_is_not_guessed() {
        let key = |id: &str, short: &str| Item { flags: ItemFlags::KEYS, ..item(id, short, 1, 1) };
        let items = vec![key("a", "Dorm 220"), key("b", "Dorm 204"), key("c", "Dorm 203"), key("d", "Machinery"), item("e", "M855", 1, 1)];
        let c = Catalog::new(GameMode::Regular, Locale::En, DataOrigin::Network, 0, items, vec![], FleaMarket::default());
        let read = |text: &str| crate::identify_short(&c, text, Some((1, 1)), &crate::MatchPolicy::default()).unwrap();
        let cut = read("Dorm 20");
        assert_eq!(cut.confidence, Confidence::Low);
        assert!(only_the_number_tells(&c, &cut));
        assert_eq!((read("Dorm 204").item_index, read("Dorm 204").confidence), (1, Confidence::High));
        assert!(!only_the_number_tells(&c, &read("Machin")));
    }

    fn item(id: &str, short: &str, w: u8, h: u8) -> Item {
        Item {
            id: id.into(),
            name: id.into(),
            short_name: short.into(),
            normalized_name: id.into(),
            width: w,
            height: h,
            base_price: 1000,
            flags: ItemFlags::empty(),
            last_low_price: Some(5000),
            avg24h_price: None,
            low24h_price: None,
            high24h_price: None,
            change_last48h_percent: None,
            last_offer_count: None,
            updated: None,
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
            item("aseptic", "Bandage", 1, 1),
            item("army", "Bandage", 1, 1),
            item("big-bandage-box", "Bandage", 2, 2),
            item("ifak", "IFAK", 1, 1),
        ];
        Catalog::new(GameMode::Regular, Locale::En, DataOrigin::Network, 0, items, vec![], FleaMarket::default())
    }

    fn doubtful(best: usize, alternatives: &[usize]) -> Identification {
        Identification {
            item_index: best,
            score: 1.0,
            confidence: Confidence::Low,
            doubt: Some(Doubt::Ambiguous),
            alternatives: alternatives.iter().map(|&i| Match { item_index: i, field: NameField::ShortName, score: 1.0 }).collect(),
        }
    }

    #[test]
    fn candidates_are_the_namesakes_that_fit_then_the_alternatives() {
        let c = catalog();
        let ident = doubtful(0, &[3]);
        assert_eq!(icon_candidates(&c, &ident, Some((1, 1)), &IconPolicy::default()), vec![0, 1, 3]);
        // Size unknown: every namesake.
        assert_eq!(icon_candidates(&c, &ident, None, &IconPolicy::default()), vec![0, 1, 2, 3]);
    }

    /// 26 rounds and packs are named "FMJ": with twelve compared, the pack
    /// under the cursor was left out and never settled.
    #[test]
    fn every_namesake_is_compared_or_none() {
        let named = |n: usize| {
            let items = (0..n).map(|i| item(&format!("fmj{i}"), "FMJ", 1, 1)).collect();
            Catalog::new(GameMode::Regular, Locale::En, DataOrigin::Network, 0, items, vec![], FleaMarket::default())
        };
        let count = |n| icon_candidates(&named(n), &doubtful(0, &[]), Some((1, 1)), &IconPolicy::default()).len();
        assert_eq!(count(26), 26);
        assert_eq!(count(82), 0, "the right one could be among those left out");
        assert!(resolve_with_icons(&doubtful(0, &[]), &[], &IconPolicy::default()).is_none());
    }

    #[test]
    fn a_clear_icon_settles_a_shared_name() {
        let policy = IconPolicy::default();
        let r = resolve_with_icons(&doubtful(0, &[1]), &[(0, Some(0.40)), (1, Some(0.91))], &policy).unwrap();
        assert_eq!(r.item_index, 1);
        assert_eq!(r.confidence, Confidence::High);
        assert_eq!(r.alternatives[0].item_index, 0);
    }

    #[test]
    fn close_or_weak_icons_stay_doubtful() {
        let policy = IconPolicy::default();
        // Too close to call.
        assert!(resolve_with_icons(&doubtful(0, &[1]), &[(0, Some(0.80)), (1, Some(0.75))], &policy).is_none());
        // Best icon too unlike the capture (outdated reference).
        assert!(resolve_with_icons(&doubtful(0, &[1]), &[(0, Some(0.40)), (1, Some(0.10))], &policy).is_none());
    }

    #[test]
    fn a_missing_reference_blocks_the_decision() {
        let policy = IconPolicy::default();
        assert!(resolve_with_icons(&doubtful(0, &[1]), &[(0, Some(0.95)), (1, None)], &policy).is_none());
    }

    #[test]
    fn a_single_candidate_needs_a_good_match() {
        let policy = IconPolicy::default();
        assert!(resolve_with_icons(&doubtful(3, &[]), &[(3, Some(0.62))], &policy).is_some());
        assert!(resolve_with_icons(&doubtful(3, &[]), &[(3, Some(0.30))], &policy).is_none());
    }
}
