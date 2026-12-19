//! Raccourcis clavier, écrits sous une forme lisible dans la configuration
//! (`"F4"`, `"Ctrl+Shift+F9"`, `"Alt+Num5"`).
//!
//! Les touches sont stockées sous forme de code de touche virtuelle Windows
//! (VK) : c'est un simple nombre, ce module ne dépend donc d'aucune API système.

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;
use std::str::FromStr;

/// Modificateurs combinables.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Modifiers(u8);

impl Modifiers {
    pub const NONE: Modifiers = Modifiers(0);
    pub const CTRL: Modifiers = Modifiers(1);
    pub const ALT: Modifiers = Modifiers(2);
    pub const SHIFT: Modifiers = Modifiers(4);
    pub const WIN: Modifiers = Modifiers(8);

    pub const fn contains(self, other: Modifiers) -> bool {
        self.0 & other.0 == other.0 && other.0 != 0
    }

    pub const fn union(self, other: Modifiers) -> Modifiers {
        Modifiers(self.0 | other.0)
    }

    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }
}

/// Une touche, identifiée par son code de touche virtuelle Windows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Key(u16);

impl Key {
    pub const fn from_vk(vk: u16) -> Key {
        Key(vk)
    }

    pub const fn vk(self) -> u16 {
        self.0
    }

    /// Boutons de souris : non gérés par `RegisterHotKey` (ils passeront par
    /// Raw Input).
    pub const fn is_mouse_button(self) -> bool {
        matches!(self.0, 0x01..=0x06)
    }

    pub fn from_name(name: &str) -> Option<Key> {
        let n = name.trim();
        let upper = n.to_ascii_uppercase();
        // Lettres et chiffres.
        if upper.len() == 1 {
            let c = upper.as_bytes()[0];
            if c.is_ascii_uppercase() || c.is_ascii_digit() {
                return Some(Key(u16::from(c)));
            }
        }
        // F1 à F24.
        if let Some(num) = upper.strip_prefix('F').and_then(|r| r.parse::<u16>().ok())
            && (1..=24).contains(&num)
        {
            return Some(Key(0x6F + num));
        }
        // Pavé numérique Num0 à Num9.
        if let Some(num) = upper.strip_prefix("NUM").and_then(|r| r.parse::<u16>().ok())
            && num <= 9
        {
            return Some(Key(0x60 + num));
        }
        NAMED_KEYS.iter().find(|(names, _)| names.iter().any(|alias| alias.eq_ignore_ascii_case(n))).map(|&(_, vk)| Key(vk))
    }

    pub fn name(self) -> String {
        match self.0 {
            0x30..=0x39 | 0x41..=0x5A => char::from(self.0 as u8).to_string(),
            0x70..=0x87 => format!("F{}", self.0 - 0x6F),
            0x60..=0x69 => format!("Num{}", self.0 - 0x60),
            vk => {
                NAMED_KEYS.iter().find(|&&(_, v)| v == vk).map(|(names, _)| names[0].to_owned()).unwrap_or_else(|| format!("VK{vk:#04X}"))
            }
        }
    }
}

/// Touches nommées : (alias acceptés, le premier sert à l'affichage ; code VK).
const NAMED_KEYS: &[(&[&str], u16)] = &[
    (&["Backspace"], 0x08),
    (&["Tab"], 0x09),
    (&["Enter", "Return"], 0x0D),
    (&["Pause"], 0x13),
    (&["CapsLock"], 0x14),
    (&["Escape", "Esc"], 0x1B),
    (&["Space"], 0x20),
    (&["PageUp", "PgUp"], 0x21),
    (&["PageDown", "PgDn"], 0x22),
    (&["End"], 0x23),
    (&["Home"], 0x24),
    (&["Left"], 0x25),
    (&["Up"], 0x26),
    (&["Right"], 0x27),
    (&["Down"], 0x28),
    (&["PrintScreen", "PrtSc"], 0x2C),
    (&["Insert", "Ins"], 0x2D),
    (&["Delete", "Del"], 0x2E),
    (&["NumMultiply", "Num*"], 0x6A),
    (&["NumAdd", "Num+"], 0x6B),
    (&["NumSubtract", "Num-"], 0x6D),
    (&["NumDecimal", "Num."], 0x6E),
    (&["NumDivide", "Num/"], 0x6F),
    (&["ScrollLock"], 0x91),
    (&["Semicolon"], 0xBA),
    (&["Equals"], 0xBB),
    (&["Comma"], 0xBC),
    (&["Minus"], 0xBD),
    (&["Period"], 0xBE),
    (&["Slash"], 0xBF),
    (&["Backquote", "Grave"], 0xC0),
    (&["LeftBracket"], 0xDB),
    (&["Backslash"], 0xDC),
    (&["RightBracket"], 0xDD),
    (&["Quote"], 0xDE),
    (&["MouseLeft"], 0x01),
    (&["MouseRight"], 0x02),
    (&["MouseMiddle"], 0x04),
    (&["MouseX1", "XButton1"], 0x05),
    (&["MouseX2", "XButton2"], 0x06),
];

/// Un raccourci : modificateurs + touche.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Hotkey {
    pub modifiers: Modifiers,
    pub key: Key,
}

impl Hotkey {
    pub const fn new(modifiers: Modifiers, key: Key) -> Self {
        Hotkey { modifiers, key }
    }

    /// Analyse un raccourci écrit en dur dans le code (valeurs par défaut).
    ///
    /// # Panics
    /// Si le texte est invalide : c'est une erreur de programmation.
    pub fn must(s: &str) -> Hotkey {
        s.parse().unwrap_or_else(|e| panic!("raccourci par défaut invalide « {s} » : {e}"))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HotkeyParseError {
    Empty,
    UnknownKey(String),
    UnknownModifier(String),
    ModifierOnly,
}

impl fmt::Display for HotkeyParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            HotkeyParseError::Empty => f.write_str("raccourci vide"),
            HotkeyParseError::UnknownKey(k) => write!(f, "touche inconnue « {k} »"),
            HotkeyParseError::UnknownModifier(m) => write!(f, "modificateur inconnu « {m} » (Ctrl, Alt, Shift, Win)"),
            HotkeyParseError::ModifierOnly => f.write_str("un raccourci ne peut pas être composé uniquement de modificateurs"),
        }
    }
}

impl std::error::Error for HotkeyParseError {}

fn modifier_from_name(s: &str) -> Option<Modifiers> {
    match s.trim().to_ascii_lowercase().as_str() {
        "ctrl" | "control" | "ctl" => Some(Modifiers::CTRL),
        "alt" => Some(Modifiers::ALT),
        "shift" | "maj" => Some(Modifiers::SHIFT),
        "win" | "super" | "meta" => Some(Modifiers::WIN),
        _ => None,
    }
}

impl FromStr for Hotkey {
    type Err = HotkeyParseError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let s = s.trim();
        if s.is_empty() {
            return Err(HotkeyParseError::Empty);
        }
        // « Num+ » contient un « + » : on découpe sur les « + » non terminaux.
        let (mods_part, key_part) = match s.rfind('+') {
            Some(i) if i + 1 == s.len() => {
                // Se termine par « + » : la touche est « +… » (ex. « Ctrl+Num+ »).
                match s[..i].rfind('+') {
                    Some(j) => (&s[..j], &s[j + 1..]),
                    None => ("", s),
                }
            }
            Some(i) => (&s[..i], &s[i + 1..]),
            None => ("", s),
        };
        let mut modifiers = Modifiers::NONE;
        for part in mods_part.split('+').filter(|p| !p.trim().is_empty()) {
            let m = modifier_from_name(part).ok_or_else(|| HotkeyParseError::UnknownModifier(part.trim().to_owned()))?;
            modifiers = modifiers.union(m);
        }
        if modifier_from_name(key_part).is_some() {
            return Err(HotkeyParseError::ModifierOnly);
        }
        let key = Key::from_name(key_part).ok_or_else(|| HotkeyParseError::UnknownKey(key_part.trim().to_owned()))?;
        Ok(Hotkey { modifiers, key })
    }
}

impl fmt::Display for Hotkey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (m, name) in [(Modifiers::CTRL, "Ctrl"), (Modifiers::ALT, "Alt"), (Modifiers::SHIFT, "Shift"), (Modifiers::WIN, "Win")] {
            if self.modifiers.contains(m) {
                write!(f, "{name}+")?;
            }
        }
        f.write_str(&self.key.name())
    }
}

impl Serialize for Hotkey {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Hotkey {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        s.parse().map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_and_display() {
        for (input, expected) in [
            ("F4", "F4"),
            ("ctrl+shift+f9", "Ctrl+Shift+F9"),
            ("Alt + Num5", "Alt+Num5"),
            ("Shift+A", "Shift+A"),
            ("Ctrl+Num+", "Ctrl+NumAdd"),
            ("Win+PgUp", "Win+PageUp"),
            ("XButton1", "MouseX1"),
        ] {
            let hk: Hotkey = input.parse().unwrap_or_else(|e| panic!("{input}: {e}"));
            assert_eq!(hk.to_string(), expected, "{input}");
            // Aller-retour.
            assert_eq!(hk.to_string().parse::<Hotkey>().unwrap(), hk);
        }
    }

    #[test]
    fn vk_codes() {
        assert_eq!("F1".parse::<Hotkey>().unwrap().key.vk(), 0x70);
        assert_eq!("F24".parse::<Hotkey>().unwrap().key.vk(), 0x87);
        assert_eq!("A".parse::<Hotkey>().unwrap().key.vk(), 0x41);
        assert_eq!("7".parse::<Hotkey>().unwrap().key.vk(), 0x37);
        assert!("MouseX2".parse::<Hotkey>().unwrap().key.is_mouse_button());
    }

    #[test]
    fn errors() {
        assert_eq!("".parse::<Hotkey>(), Err(HotkeyParseError::Empty));
        assert_eq!("Ctrl+Shift".parse::<Hotkey>(), Err(HotkeyParseError::ModifierOnly));
        assert!(matches!("Hyper+F1".parse::<Hotkey>(), Err(HotkeyParseError::UnknownModifier(_))));
        assert!(matches!("F25".parse::<Hotkey>(), Err(HotkeyParseError::UnknownKey(_))));
    }
}
