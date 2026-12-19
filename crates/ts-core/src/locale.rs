//! Languages supported by tarkov.dev (and therefore by the game).

use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

/// Writing system: it decides which OCR engine / model to use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Script {
    Latin,
    Cyrillic,
    /// Chinese, Japanese, Korean.
    Cjk,
}

/// The 16 languages of the `LanguageCode` enum in the tarkov.dev API.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Locale {
    Cs,
    De,
    #[default]
    En,
    Es,
    Fr,
    Hu,
    It,
    Ja,
    Ko,
    Pl,
    Pt,
    Ro,
    Ru,
    Sk,
    Tr,
    Zh,
}

impl Locale {
    pub const ALL: [Locale; 16] = [
        Locale::Cs,
        Locale::De,
        Locale::En,
        Locale::Es,
        Locale::Fr,
        Locale::Hu,
        Locale::It,
        Locale::Ja,
        Locale::Ko,
        Locale::Pl,
        Locale::Pt,
        Locale::Ro,
        Locale::Ru,
        Locale::Sk,
        Locale::Tr,
        Locale::Zh,
    ];

    /// Two-letter code used by the API (`items_fr`, `lang: fr`, ...).
    pub const fn code(self) -> &'static str {
        match self {
            Locale::Cs => "cs",
            Locale::De => "de",
            Locale::En => "en",
            Locale::Es => "es",
            Locale::Fr => "fr",
            Locale::Hu => "hu",
            Locale::It => "it",
            Locale::Ja => "ja",
            Locale::Ko => "ko",
            Locale::Pl => "pl",
            Locale::Pt => "pt",
            Locale::Ro => "ro",
            Locale::Ru => "ru",
            Locale::Sk => "sk",
            Locale::Tr => "tr",
            Locale::Zh => "zh",
        }
    }

    /// Name of the language in that language (for the settings menus).
    pub const fn native_name(self) -> &'static str {
        match self {
            Locale::Cs => "Čeština",
            Locale::De => "Deutsch",
            Locale::En => "English",
            Locale::Es => "Español",
            Locale::Fr => "Français",
            Locale::Hu => "Magyar",
            Locale::It => "Italiano",
            Locale::Ja => "日本語",
            Locale::Ko => "한국어",
            Locale::Pl => "Polski",
            Locale::Pt => "Português",
            Locale::Ro => "Română",
            Locale::Ru => "Русский",
            Locale::Sk => "Slovenčina",
            Locale::Tr => "Türkçe",
            Locale::Zh => "中文",
        }
    }

    pub const fn script(self) -> Script {
        match self {
            Locale::Ru => Script::Cyrillic,
            Locale::Ja | Locale::Ko | Locale::Zh => Script::Cjk,
            _ => Script::Latin,
        }
    }

    /// Accepts `fr`, `FR`, `fr-FR`, `fr_CA`, `zh-Hans-CN`, ...
    pub fn from_tag(tag: &str) -> Option<Locale> {
        let primary = tag.trim().split(['-', '_']).next().unwrap_or_default().to_ascii_lowercase();
        Locale::ALL.into_iter().find(|l| l.code() == primary)
    }
}

impl fmt::Display for Locale {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownLocale(pub String);

impl fmt::Display for UnknownLocale {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "unknown language: \"{}\"", self.0)
    }
}

impl std::error::Error for UnknownLocale {}

impl FromStr for Locale {
    type Err = UnknownLocale;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Locale::from_tag(s).ok_or_else(|| UnknownLocale(s.to_owned()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_bcp47_tags() {
        assert_eq!(Locale::from_tag("fr-FR"), Some(Locale::Fr));
        assert_eq!(Locale::from_tag("zh-Hans-CN"), Some(Locale::Zh));
        assert_eq!(Locale::from_tag("RU"), Some(Locale::Ru));
        assert_eq!(Locale::from_tag("pt_BR"), Some(Locale::Pt));
        assert_eq!(Locale::from_tag("xx"), None);
        assert_eq!(Locale::from_tag(""), None);
    }

    #[test]
    fn codes_round_trip() {
        for l in Locale::ALL {
            assert_eq!(l.code().parse::<Locale>().unwrap(), l);
        }
    }

    #[test]
    fn scripts() {
        assert_eq!(Locale::Ru.script(), Script::Cyrillic);
        assert_eq!(Locale::Ja.script(), Script::Cjk);
        assert_eq!(Locale::Fr.script(), Script::Latin);
    }
}
