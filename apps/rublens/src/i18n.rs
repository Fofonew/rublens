//! Interface texts, from the built-in `locales/<code>.toml` files.
//!
//! Each file is parsed once, on first use, and kept for the life of the
//! process (a few kilobytes), like constant data. A key missing from a
//! language falls back to English.

use std::collections::HashMap;
use std::sync::OnceLock;
use ts_core::Locale;

include!(concat!(env!("OUT_DIR"), "/locales.rs"));

/// The texts of one language, by key (`section.name`).
pub struct Texts {
    code: &'static str,
    map: HashMap<String, String>,
}

impl Texts {
    fn parse(code: &'static str, source: &str) -> Result<Texts, String> {
        let table: toml::Table = toml::from_str(source).map_err(|e| e.to_string())?;
        let mut map = HashMap::new();
        flatten("", &table, &mut map);
        Ok(Texts { code, map })
    }

    /// Text for `key`, in English if this language lacks it.
    pub fn get(&'static self, key: &str) -> &'static str {
        if let Some(v) = self.map.get(key) {
            return v;
        }
        match by_code("en").filter(|en| en.code != self.code).and_then(|en| en.map.get(key)) {
            Some(v) => v,
            None => {
                tracing::warn!("missing interface text: {key}");
                ""
            }
        }
    }

    /// Text for `key` in this very language, if it has one.
    pub fn find(&self, key: &str) -> Option<&str> {
        self.map.get(key).map(String::as_str)
    }

    pub fn code(&self) -> &'static str {
        self.code
    }

    #[cfg(test)]
    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.map.keys().map(String::as_str)
    }
}

fn flatten(prefix: &str, table: &toml::Table, out: &mut HashMap<String, String>) {
    for (k, v) in table {
        let key = if prefix.is_empty() { k.clone() } else { format!("{prefix}.{k}") };
        match v {
            toml::Value::Table(t) => flatten(&key, t, out),
            toml::Value::String(s) => {
                out.insert(key, s.clone());
            }
            other => {
                out.insert(key, other.to_string());
            }
        }
    }
}

fn tables() -> &'static HashMap<&'static str, &'static Texts> {
    static TABLES: OnceLock<HashMap<&'static str, &'static Texts>> = OnceLock::new();
    TABLES.get_or_init(|| {
        BUILTIN
            .iter()
            .filter_map(|&(code, source)| match Texts::parse(code, source) {
                Ok(t) => Some((code, &*Box::leak(Box::new(t)))),
                Err(e) => {
                    tracing::error!("locales/{code}.toml: {e}");
                    None
                }
            })
            .collect()
    })
}

fn by_code(code: &str) -> Option<&'static Texts> {
    tables().get(code).copied()
}

/// Texts of `locale`, English when there is no file for it.
pub fn texts(locale: Locale) -> &'static Texts {
    by_code(locale.code()).or_else(|| by_code("en")).expect("built-in English texts")
}

/// Languages with a built-in file.
pub fn available() -> Vec<Locale> {
    Locale::ALL.into_iter().filter(|l| by_code(l.code()).is_some()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_language_has_every_english_key() {
        let en = texts(Locale::En);
        assert_eq!(en.code(), "en");
        assert!(available().contains(&Locale::Fr));
        for &(code, _) in BUILTIN {
            let t = by_code(code).unwrap_or_else(|| panic!("locales/{code}.toml does not parse"));
            let missing: Vec<_> = en.keys().filter(|k| !t.map.contains_key(*k)).collect();
            assert!(missing.is_empty(), "locales/{code}.toml lacks {missing:?}");
        }
    }

    /// `t("x")` and `get("section.x")` in the code, tests left out.
    fn used_keys(dir: &std::path::Path, out: &mut Vec<String>) {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                used_keys(&path, out);
                continue;
            }
            // Git may write the line ends of Windows.
            let source = std::fs::read_to_string(&path).unwrap().replace("\r\n", "\n");
            let code = source.split("#[cfg(test)]\nmod tests").next().unwrap();
            for call in ["t(\"", "get(\""] {
                for (i, _) in code.match_indices(call) {
                    let word = code[..i].chars().next_back().is_some_and(|c| c.is_alphanumeric() || c == '_');
                    let key = code[i + call.len()..].split('"').next().unwrap();
                    if !word && (call == "t(\"" || key.contains('.')) {
                        out.push(key.to_owned());
                    }
                }
            }
        }
    }

    #[test]
    fn every_text_used_exists() {
        let mut used = Vec::new();
        used_keys(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut used);
        assert!(used.len() > 200, "{} found", used.len());
        // The windows look in their own section: its name is not in the call.
        let known: Vec<&str> = texts(Locale::En).keys().collect();
        let exists =
            |key: &str| known.iter().any(|k| k.strip_suffix(key).is_some_and(|section| section.is_empty() || section.ends_with('.')));
        used.retain(|key| !exists(key));
        assert!(used.is_empty(), "no text for {used:?}");
    }

    #[test]
    fn missing_texts_fall_back_to_english() {
        // No file for Japanese: English.
        assert_eq!(texts(Locale::Ja).code(), "en");
        assert_eq!(texts(Locale::Fr).get("card.sell"), "Vendre");
        assert_eq!(texts(Locale::En).get("card.sell"), "Sell");
    }
}
