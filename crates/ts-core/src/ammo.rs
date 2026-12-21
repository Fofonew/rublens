//! Ammunition statistics (ammo chart).

use crate::model::Item;
use serde::{Deserialize, Serialize};

/// Ballistic statistics of a round (bullets and buckshot).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AmmoStats {
    /// Game identifier (`Caliber556x45NATO`): stable, used in the settings.
    pub caliber: String,
    /// Projectiles per shot (buckshot); the damage is per projectile.
    pub projectiles: u32,
    pub damage: u32,
    pub penetration: u32,
    /// Armor durability damage (%).
    pub armor_damage: u32,
    /// Fragmentation chance (0 to 1).
    pub fragmentation: f32,
    /// Muzzle velocity (m/s).
    pub speed: u32,
}

/// Highest armor class of the game.
pub const MAX_ARMOR_CLASS: u32 = 6;
/// Penetration points per armor class (community rule of thumb).
pub const PENETRATION_PER_CLASS: u32 = 10;

impl AmmoStats {
    /// Highest armor class the round goes through reliably, by the rule of
    /// thumb of 10 penetration points per class; `None` below class 1.
    pub fn armor_class(&self) -> Option<u32> {
        Some((self.penetration / PENETRATION_PER_CLASS).min(MAX_ARMOR_CLASS)).filter(|&c| c > 0)
    }
}

/// Rounds worth comparing: flares and toys (no penetration) are left out.
pub fn rounds(items: &[Item]) -> impl Iterator<Item = (&Item, &AmmoStats)> {
    items.iter().filter_map(|i| i.ammo.as_ref().map(|a| (i, a))).filter(|(_, a)| a.penetration > 0 && a.damage > 0)
}

/// Usual names of the calibers, by game identifier (without `Caliber`).
const CALIBERS: &[(&str, &str)] = &[
    ("1143x23ACP", ".45 ACP"),
    ("127x33", ".50 AE"),
    ("127x55", "12.7x55"),
    ("127x99", ".50 BMG"),
    ("12g", "12/70"),
    ("20g", "20/70"),
    ("366TKM", ".366 TKM"),
    ("46x30", "4.6x30"),
    ("545x39", "5.45x39"),
    ("556x45NATO", "5.56x45"),
    ("57x28", "5.7x28"),
    ("58x42", "5.8x42"),
    ("68x51", "6.8x51"),
    ("762x25TT", "7.62x25 TT"),
    ("762x35", ".300 Blackout"),
    ("762x39", "7.62x39"),
    ("762x51", "7.62x51"),
    ("762x54R", "7.62x54R"),
    ("784x49", ".308 ME"),
    ("86x70", ".338 LM"),
    ("93x64", "9.3x64"),
    ("9x18PM", "9x18 PM"),
    ("9x19PARA", "9x19"),
    ("9x33R", ".357 Magnum"),
];

/// Readable caliber name; an unknown caliber (new patch) shows its game
/// identifier without the prefix.
pub fn caliber_label(code: &str) -> &str {
    let short = code.strip_prefix("Caliber").unwrap_or(code);
    CALIBERS.iter().find(|(k, _)| *k == short).map_or(short, |(_, v)| v)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stats(penetration: u32) -> AmmoStats {
        AmmoStats {
            caliber: "Caliber556x45NATO".into(),
            projectiles: 1,
            damage: 50,
            penetration,
            armor_damage: 40,
            fragmentation: 0.2,
            speed: 900,
        }
    }

    #[test]
    fn armor_class_follows_the_penetration() {
        assert_eq!(stats(7).armor_class(), None);
        assert_eq!(stats(31).armor_class(), Some(3));
        assert_eq!(stats(40).armor_class(), Some(4));
        assert_eq!(stats(115).armor_class(), Some(MAX_ARMOR_CLASS));
    }

    #[test]
    fn unknown_calibers_keep_a_readable_name() {
        assert_eq!(caliber_label("Caliber556x45NATO"), "5.56x45");
        assert_eq!(caliber_label("Caliber999x1NEW"), "999x1NEW");
        assert_eq!(caliber_label("odd"), "odd");
    }
}
