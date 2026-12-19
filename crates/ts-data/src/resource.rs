//! Les ressources téléchargées et leur format de stockage local.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use ts_core::{FleaMarket, GameMode, Item, Locale, Trader};

/// Version du format des fichiers de cache / snapshot. À incrémenter à chaque
/// changement incompatible : les anciens fichiers sont alors ignorés.
pub const FORMAT_VERSION: u32 = 1;

/// Une ressource distante.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ResourceKey {
    /// Objets et prix (indépendants de la langue).
    Items(GameMode),
    Traders(GameMode),
    /// Traductions des noms d'objets.
    ItemNames(GameMode, Locale),
    /// Traductions des noms de marchands.
    TraderNames(GameMode, Locale),
}

impl ResourceKey {
    /// Les 4 ressources nécessaires pour un mode et une langue.
    pub fn set_for(mode: GameMode, locale: Locale) -> [ResourceKey; 4] {
        [ResourceKey::Items(mode), ResourceKey::Traders(mode), ResourceKey::ItemNames(mode, locale), ResourceKey::TraderNames(mode, locale)]
    }

    /// Chemin relatif à la racine de l'API (`regular/items_fr`).
    pub fn url_path(&self) -> String {
        match self {
            ResourceKey::Items(m) => format!("{}/items", m.api_path()),
            ResourceKey::Traders(m) => format!("{}/traders", m.api_path()),
            ResourceKey::ItemNames(m, l) => format!("{}/items_{}", m.api_path(), l.code()),
            ResourceKey::TraderNames(m, l) => format!("{}/traders_{}", m.api_path(), l.code()),
        }
    }

    /// Nom du fichier de cache / snapshot (`regular_items_fr.json.gz`).
    pub fn file_name(&self) -> String {
        format!("{}.json.gz", self.url_path().replace('/', "_"))
    }
}

impl std::fmt::Display for ResourceKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.url_path())
    }
}

/// Validateurs HTTP pour les requêtes conditionnelles.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Validators {
    pub etag: Option<String>,
    pub last_modified: Option<String>,
}

/// Une ressource stockée localement (cache disque ou snapshot).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CacheEntry<T> {
    pub format: u32,
    pub resource: String,
    pub validators: Validators,
    /// Date (Unix, s) du dernier téléchargement ou de la dernière revalidation.
    pub fetched_at: i64,
    pub payload: T,
}

/// Objets et paramètres du marché, sans les noms.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ItemsPayload {
    pub items: Vec<Item>,
    pub flea: FleaMarket,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TradersPayload {
    pub traders: Vec<Trader>,
}

/// Traductions filtrées : seules les clés utiles sont conservées
/// (`<id> Name`, `<id> ShortName`, `<id> Nickname`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct NamesPayload {
    pub names: HashMap<String, String>,
}

impl NamesPayload {
    pub fn get(&self, id: &str, suffix: &str) -> Option<&str> {
        // Évite l'allocation d'une clé à chaque recherche dans le cas courant.
        let mut key = String::with_capacity(id.len() + 1 + suffix.len());
        key.push_str(id);
        key.push(' ');
        key.push_str(suffix);
        self.names.get(&key).map(String::as_str)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_and_file_names() {
        let k = ResourceKey::ItemNames(GameMode::Pve, Locale::Fr);
        assert_eq!(k.url_path(), "pve/items_fr");
        assert_eq!(k.file_name(), "pve_items_fr.json.gz");
        assert_eq!(ResourceKey::Items(GameMode::Regular).file_name(), "regular_items.json.gz");
    }
}
