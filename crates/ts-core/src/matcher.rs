//! Index de recherche floue sur les noms d'objets.
//!
//! Le vocabulaire est fermé (~5 500 objets × 2 champs). Plutôt que de calculer
//! une distance d'édition contre tout le catalogue à chaque scan, comme le fait
//! RatScanner (~11 000 Levenshtein par scan), on procède en deux temps :
//!
//! 1. **présélection** par trigrammes : un index inversé donne en quelques
//!    microsecondes les entrées qui partagent le plus de trigrammes avec la
//!    requête (coefficient de Dice) ;
//! 2. **reclassement** des meilleurs candidats seulement (`candidate_pool`, 48
//!    par défaut) par distance de Levenshtein normalisée.
//!
//! Les noms tronqués par l'interface (« Fusil d'assaut Colt... ») sont gérés en
//! mode préfixe.

use crate::text::{has_ellipsis, normalize};
use std::collections::HashMap;

/// Champ de l'objet qui a été apparié.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NameField {
    Name,
    ShortName,
}

/// Restreint la recherche à certains champs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FieldFilter {
    #[default]
    Any,
    /// Infobulle et titre d'inspection : nom complet.
    NameOnly,
    /// Texte imprimé sur les icônes de l'inventaire : nom court.
    ShortNameOnly,
}

impl FieldFilter {
    fn accepts(self, field: NameField) -> bool {
        match self {
            FieldFilter::Any => true,
            FieldFilter::NameOnly => field == NameField::Name,
            FieldFilter::ShortNameOnly => field == NameField::ShortName,
        }
    }
}

#[derive(Debug, Clone)]
pub struct SearchOptions {
    pub fields: FieldFilter,
    /// Nombre maximum de résultats (dédoublonnés par objet).
    pub limit: usize,
    /// Nombre de candidats reclassés par distance d'édition.
    pub candidate_pool: usize,
    /// Score minimum (0 à 1) pour qu'un résultat soit renvoyé.
    pub min_score: f32,
}

impl Default for SearchOptions {
    fn default() -> Self {
        SearchOptions { fields: FieldFilter::Any, limit: 5, candidate_pool: 48, min_score: 0.0 }
    }
}

/// Un résultat de recherche.
#[derive(Debug, Clone, PartialEq)]
pub struct Match {
    /// Indice de l'objet dans le catalogue.
    pub item_index: usize,
    pub field: NameField,
    /// Score de 0 à 1 (1 = identique après normalisation).
    pub score: f32,
}

struct Entry {
    item: u32,
    field: NameField,
    chars: Box<[char]>,
    gram_count: u16,
}

/// Index inversé de trigrammes sur les noms normalisés.
pub struct NameIndex {
    entries: Vec<Entry>,
    postings: HashMap<u64, Vec<u32>>,
    exact: HashMap<String, Vec<u32>>,
}

impl std::fmt::Debug for NameIndex {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NameIndex").field("entries", &self.entries.len()).field("trigrams", &self.postings.len()).finish()
    }
}

const BOS: char = '\u{2}';
const EOS: char = '\u{3}';
const SIM_WEIGHT: f32 = 0.75;
const DICE_WEIGHT: f32 = 0.25;

impl NameIndex {
    /// Construit l'index à partir de triplets (indice de l'objet, champ, texte brut).
    pub fn build<'a, I>(names: I) -> Self
    where
        I: IntoIterator<Item = (usize, NameField, &'a str)>,
    {
        let mut entries = Vec::new();
        let mut postings: HashMap<u64, Vec<u32>> = HashMap::new();
        let mut exact: HashMap<String, Vec<u32>> = HashMap::new();
        let mut grams = Vec::new();

        for (item, field, raw) in names {
            let normalized = normalize(raw);
            if normalized.is_empty() {
                continue;
            }
            let chars: Box<[char]> = normalized.chars().collect();
            trigrams_into(&chars, true, &mut grams);
            let id = entries.len() as u32;
            for &g in &grams {
                postings.entry(g).or_default().push(id);
            }
            exact.entry(normalized).or_default().push(id);
            entries.push(Entry { item: item as u32, field, chars, gram_count: grams.len().min(u16::MAX as usize) as u16 });
        }
        postings.shrink_to_fit();
        NameIndex { entries, postings, exact }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Recherche les objets dont le nom ressemble le plus à `query`.
    pub fn search(&self, query: &str, opts: &SearchOptions) -> Vec<Match> {
        let prefix_mode = has_ellipsis(query);
        let q = normalize(query);
        if q.is_empty() || self.entries.is_empty() || opts.limit == 0 {
            return Vec::new();
        }
        let qchars: Vec<char> = q.chars().collect();
        let mut qgrams = Vec::new();
        // En mode préfixe, la fin du texte n'est pas la fin réelle du nom.
        trigrams_into(&qchars, !prefix_mode, &mut qgrams);

        // 1. Présélection par trigrammes partagés.
        let mut shared = vec![0u16; self.entries.len()];
        let mut touched: Vec<u32> = Vec::new();
        for g in &qgrams {
            if let Some(list) = self.postings.get(g) {
                for &e in list {
                    let slot = &mut shared[e as usize];
                    if *slot == 0 {
                        touched.push(e);
                    }
                    *slot = slot.saturating_add(1);
                }
            }
        }

        let qn = qgrams.len().max(1) as f32;
        let mut candidates: Vec<(u32, f32)> = touched
            .into_iter()
            .filter(|&e| opts.fields.accepts(self.entries[e as usize].field))
            .map(|e| {
                let s = shared[e as usize] as f32;
                let dice = if prefix_mode { s / qn } else { 2.0 * s / (qn + self.entries[e as usize].gram_count as f32) };
                (e, dice)
            })
            .collect();

        // Les correspondances exactes passent toujours la présélection.
        if !prefix_mode && let Some(ids) = self.exact.get(&q) {
            for &e in ids {
                if opts.fields.accepts(self.entries[e as usize].field) && !candidates.iter().any(|c| c.0 == e) {
                    candidates.push((e, 1.0));
                }
            }
        }

        let pool = opts.candidate_pool.max(opts.limit);
        if candidates.len() > pool {
            candidates.select_nth_unstable_by(pool - 1, |a, b| b.1.total_cmp(&a.1));
            candidates.truncate(pool);
        }

        // 2. Reclassement par distance d'édition.
        let mut lev = Levenshtein::default();
        let mut best_per_item: HashMap<u32, Match> = HashMap::new();
        for (e, dice) in candidates {
            let entry = &self.entries[e as usize];
            let target: &[char] = if prefix_mode { &entry.chars[..entry.chars.len().min(qchars.len())] } else { &entry.chars };
            let max_len = qchars.len().max(target.len()).max(1);
            let sim = 1.0 - lev.distance(&qchars, target) as f32 / max_len as f32;
            let score = if sim >= 1.0 && !prefix_mode { 1.0 } else { (SIM_WEIGHT * sim + DICE_WEIGHT * dice.min(1.0)).min(0.999) };
            let m = Match { item_index: entry.item as usize, field: entry.field, score };
            best_per_item
                .entry(entry.item)
                .and_modify(|cur| {
                    if m.score > cur.score {
                        *cur = m.clone();
                    }
                })
                .or_insert(m);
        }

        let mut results: Vec<Match> = best_per_item.into_values().filter(|m| m.score >= opts.min_score).collect();
        results.sort_by(|a, b| {
            b.score
                .total_cmp(&a.score)
                .then_with(|| field_rank(a.field).cmp(&field_rank(b.field)))
                .then_with(|| a.item_index.cmp(&b.item_index))
        });
        results.truncate(opts.limit);
        results
    }
}

fn field_rank(f: NameField) -> u8 {
    match f {
        NameField::Name => 0,
        NameField::ShortName => 1,
    }
}

/// Remplit `out` avec les trigrammes uniques (triés) de `chars`, encadrés par
/// des marqueurs de début/fin.
fn trigrams_into(chars: &[char], with_end: bool, out: &mut Vec<u64>) {
    out.clear();
    let mut padded = Vec::with_capacity(chars.len() + 2);
    padded.push(BOS);
    padded.extend_from_slice(chars);
    if with_end {
        padded.push(EOS);
    }
    if padded.len() < 3 {
        padded.push(EOS);
    }
    for w in padded.windows(3) {
        out.push(((w[0] as u64) << 42) | ((w[1] as u64) << 21) | (w[2] as u64));
    }
    out.sort_unstable();
    out.dedup();
}

/// Levenshtein sur des `char`, avec tampons réutilisés entre les appels.
#[derive(Default)]
struct Levenshtein {
    prev: Vec<usize>,
    cur: Vec<usize>,
}

impl Levenshtein {
    fn distance(&mut self, a: &[char], b: &[char]) -> usize {
        if a.is_empty() {
            return b.len();
        }
        if b.is_empty() {
            return a.len();
        }
        self.prev.clear();
        self.prev.extend(0..=b.len());
        self.cur.clear();
        self.cur.resize(b.len() + 1, 0);
        for (i, ca) in a.iter().enumerate() {
            self.cur[0] = i + 1;
            for (j, cb) in b.iter().enumerate() {
                let cost = usize::from(ca != cb);
                self.cur[j + 1] = (self.prev[j + 1] + 1).min(self.cur[j] + 1).min(self.prev[j] + cost);
            }
            std::mem::swap(&mut self.prev, &mut self.cur);
        }
        self.prev[b.len()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn index() -> (Vec<(&'static str, &'static str)>, NameIndex) {
        let items = vec![
            ("Fusil d'assaut Colt M4A1 5,56 x 45 mm", "M4A1"),
            ("Boite de munitions 5,56 x 45 mm M855 (50 cartouches)", "M855"),
            ("Clé de la sortie de secours de l'usine", "Usine"),
            ("Pistolet Makarov PM 9 x 18 mm PM", "PM"),
            ("Grenade à main RGD-5", "RGD-5"),
            ("Fusil d'assaut Kalachnikov AK-74M 5,45x39", "AK-74M"),
            ("Bouteille d'eau (0,6 L)", "Eau"),
        ];
        let idx =
            NameIndex::build(items.iter().enumerate().flat_map(|(i, (n, s))| [(i, NameField::Name, *n), (i, NameField::ShortName, *s)]));
        (items, idx)
    }

    fn top(idx: &NameIndex, q: &str) -> Option<Match> {
        idx.search(q, &SearchOptions::default()).into_iter().next()
    }

    #[test]
    fn exact_match_scores_one() {
        let (_, idx) = index();
        let m = top(&idx, "Grenade à main RGD-5").unwrap();
        assert_eq!(m.item_index, 4);
        assert_eq!(m.score, 1.0);
    }

    #[test]
    fn tolerates_ocr_noise() {
        let (_, idx) = index();
        // Erreurs typiques d'OCR : l/I, 0/O, accents perdus, espaces.
        assert_eq!(top(&idx, "Fusil d'assaut C0lt M4Al 5.56x45mm").unwrap().item_index, 0);
        assert_eq!(top(&idx, "Cle de la sortie de secour de l usine").unwrap().item_index, 2);
        assert_eq!(top(&idx, "Pistolet Makarov PM 9x18mm PM").unwrap().item_index, 3);
    }

    #[test]
    fn handles_truncated_names() {
        let (_, idx) = index();
        let m = top(&idx, "Fusil d'assaut Kalachnikov...").unwrap();
        assert_eq!(m.item_index, 5);
        assert!(m.score > 0.8, "score {}", m.score);
    }

    #[test]
    fn short_name_filter() {
        let (_, idx) = index();
        let opts = SearchOptions { fields: FieldFilter::ShortNameOnly, ..Default::default() };
        let m = idx.search("AK-74M", &opts);
        assert_eq!(m[0].item_index, 5);
        assert_eq!(m[0].field, NameField::ShortName);
    }

    #[test]
    fn results_are_deduplicated_per_item() {
        let (_, idx) = index();
        let res = idx.search("M4A1", &SearchOptions { limit: 10, ..Default::default() });
        let mut seen = std::collections::HashSet::new();
        assert!(res.iter().all(|m| seen.insert(m.item_index)));
        assert_eq!(res[0].item_index, 0);
    }

    #[test]
    fn empty_and_garbage_queries() {
        let (_, idx) = index();
        assert!(idx.search("", &SearchOptions::default()).is_empty());
        assert!(idx.search("   ...  ", &SearchOptions::default()).is_empty());
        assert!(idx.search("zzzzqqqq", &SearchOptions::default()).is_empty());
    }

    #[test]
    fn levenshtein_basics() {
        let mut l = Levenshtein::default();
        let c = |s: &str| s.chars().collect::<Vec<_>>();
        assert_eq!(l.distance(&c("kitten"), &c("sitting")), 3);
        assert_eq!(l.distance(&c(""), &c("abc")), 3);
        assert_eq!(l.distance(&c("abc"), &c("abc")), 0);
    }
}
