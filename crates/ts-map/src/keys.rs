//! Which maps a key opens something on, from the same data as the markers.

use crate::{MapError, meta};
use serde::Deserialize;
use std::collections::HashMap;

/// Maps by key item.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KeyMaps {
    /// Item identifier → maps, by name on tarkov.dev, without the variants.
    by_item: HashMap<String, Vec<String>>,
    /// Name of each map in the language of the texts.
    names: HashMap<String, String>,
}

#[derive(Deserialize)]
struct File {
    data: Data,
}

#[derive(Deserialize)]
struct Data {
    maps: HashMap<String, RawMap>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct RawMap {
    name: String,
    normalized_name: String,
    locks: Vec<RawLock>,
    padlocks: Vec<RawLock>,
    /// Asked for at the entrance of the map.
    access_keys: Vec<String>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RawLock {
    key: Option<String>,
}

impl KeyMaps {
    /// Reads the `maps` file; `texts` translates the names of the maps.
    pub fn read(json: &[u8], texts: &HashMap<String, String>) -> Result<KeyMaps, MapError> {
        let mut found = KeyMaps::default();
        for map in serde_json::from_slice::<File>(json)?.data.maps.into_values() {
            let known = meta::by_key(&map.normalized_name).map(|m| m.key.as_str());
            let key = known.unwrap_or(&map.normalized_name).to_owned();
            // The day and night variants share the name of the main one.
            if key == map.normalized_name
                && let Some(name) = texts.get(&map.name)
            {
                found.names.insert(key.clone(), name.clone());
            }
            let doors = map.locks.into_iter().chain(map.padlocks).filter_map(|l| l.key);
            for item in doors.chain(map.access_keys) {
                let maps = found.by_item.entry(item).or_default();
                if !maps.contains(&key) {
                    maps.push(key.clone());
                }
            }
        }
        found.by_item.values_mut().for_each(|maps| maps.sort());
        Ok(found)
    }

    /// Maps where the item opens something. Empty: not known.
    pub fn maps(&self, item: &str) -> &[String] {
        self.by_item.get(item).map_or(&[], Vec::as_slice)
    }

    /// Name of a map to show.
    pub fn name<'a>(&'a self, map: &'a str) -> &'a str {
        self.names.get(map).map_or(map, String::as_str)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_knows_its_maps_once_each() {
        let json = br#"{"data":{"maps":{
            "a":{"name":"a Name","normalizedName":"factory","locks":[{"key":"K"},{"key":"K"},{"lockType":"door"}]},
            "b":{"name":"b Name","normalizedName":"night-factory","locks":[{"key":"K"}]},
            "c":{"name":"c Name","normalizedName":"customs","padlocks":[{"key":"K"}]},
            "d":{"name":"d Name","normalizedName":"the-lab","accessKeys":["CARD"]}}}}"#;
        let texts = [("a Name", "Usine"), ("b Name", "Usine de nuit"), ("c Name", "Douanes")].map(|(k, v)| (k.to_owned(), v.to_owned()));
        let keys = KeyMaps::read(json, &texts.into()).unwrap();
        assert_eq!(keys.maps("K"), ["customs", "factory"]);
        assert_eq!(keys.maps("CARD"), ["the-lab"]);
        assert!(keys.maps("other").is_empty());
        assert_eq!((keys.name("factory"), keys.name("the-lab")), ("Usine", "the-lab"));
    }
}
