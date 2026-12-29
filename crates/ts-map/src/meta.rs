//! The maps: bounds, rotation, floors and place names.
//!
//! `data/maps.json` is an extract of the map list of tarkov.dev (MIT), written
//! by `ts-bench maps`. The images are not included: their license (CC BY-NC-SA
//! 4.0) is not the one of this program, so they are downloaded when a map
//! opens, and their author is named on the map.

use crate::{Projection, Vec3};
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

const DATA: &str = include_str!("../data/maps.json");
/// Tiles are 256 pixels wide; at zoom 0 the whole map is one tile.
pub const TILE_SIZE: f32 = 256.0;

/// Part of a map where a floor applies: a range of heights, everywhere or in
/// some buildings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Extent {
    pub height: [f32; 2],
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub areas: Vec<[[f32; 2]; 2]>,
}

impl Extent {
    fn contains(&self, p: Vec3) -> bool {
        let within = |a: f32, b: f32, v: f32| v >= a.min(b) && v <= a.max(b);
        p.y >= self.height[0]
            && p.y < self.height[1]
            && (self.areas.is_empty() || self.areas.iter().any(|[a, b]| within(a[0], b[0], p.x) && within(a[1], b[1], p.z)))
    }
}

/// A floor above or below the main one.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Floor {
    /// English name, as tarkov.dev writes it.
    pub name: String,
    /// Group of the SVG image.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub svg: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tiles: Option<String>,
    pub extents: Vec<Extent>,
}

impl Floor {
    pub fn contains(&self, p: Vec3) -> bool {
        self.extents.iter().any(|e| e.contains(p))
    }
}

/// A place name written on the map.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Label {
    pub position: [f32; 2],
    pub text: String,
    #[serde(default)]
    pub rotation: f32,
    /// 100 is the usual size.
    pub size: f32,
    /// Heights the name is about; everywhere when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heights: Option<[f32; 2]>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MapMeta {
    /// Name used by the tarkov.dev addresses (`customs`).
    pub key: String,
    /// Other versions of the same place (`night-factory`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub variants: Vec<String>,
    pub rotation: f32,
    /// Area covered by the image: two opposite `[x, z]` corners.
    pub bounds: [[f32; 2]; 2],
    pub author: String,
    /// Address of the SVG image.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub svg: Option<String>,
    /// Main group of the SVG image.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
    /// Address of the tiles (`{z}/{x}/{y}`), for maps without an SVG image.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tiles: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tile_transform: Option<[f32; 4]>,
    /// Side of the only tile of the zoom level 0, in map units.
    #[serde(default = "tile_size", skip_serializing_if = "is_usual_size")]
    pub tile_size: f32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub floors: Vec<Floor>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub labels: Vec<Label>,
}

fn tile_size() -> f32 {
    TILE_SIZE
}

fn is_usual_size(size: &f32) -> bool {
    *size == TILE_SIZE
}

impl MapMeta {
    /// Projection onto the image, of size `size` for an SVG image.
    pub fn projection(&self, size: [f32; 2]) -> Projection {
        match self.tile_transform.filter(|_| self.svg.is_none()) {
            Some(t) => Projection::tiles(t, self.rotation),
            None => Projection::fit(self.bounds, self.rotation, size),
        }
    }

    /// Floor of a position; `None` is the main one.
    pub fn floor_at(&self, p: Vec3) -> Option<usize> {
        // A floor limited to some buildings is more precise than a height.
        let precise = |f: &Floor| f.extents.iter().any(|e| !e.areas.is_empty() && e.contains(p));
        self.floors.iter().position(precise).or_else(|| self.floors.iter().position(|f| f.contains(p)))
    }
}

/// All the maps that have an image.
pub fn all() -> &'static [MapMeta] {
    static MAPS: OnceLock<Vec<MapMeta>> = OnceLock::new();
    MAPS.get_or_init(|| serde_json::from_str(DATA).expect("built-in map list"))
}

/// Map of a tarkov.dev name, one of its variants included.
pub fn by_key(key: &str) -> Option<&'static MapMeta> {
    all().iter().find(|m| m.key == key || m.variants.iter().any(|v| v == key))
}

/// Name of a map in the logs of the game → name on tarkov.dev. Both the
/// location (`bigmap`) and the scene (`customs_preset`) are accepted.
pub fn key_of_game_name(name: &str) -> Option<&'static str> {
    const NAMES: &[(&str, &str)] = &[
        ("bigmap", "customs"),
        ("customs_preset", "customs"),
        ("factory4_day", "factory"),
        ("factory_day_preset", "factory"),
        ("factory4_night", "night-factory"),
        ("factory_night_preset", "night-factory"),
        ("interchange", "interchange"),
        ("shopping_mall", "interchange"),
        ("laboratory", "the-lab"),
        ("laboratory_preset", "the-lab"),
        ("laboratory_dark", "the-lab-dark"),
        ("labyrinth", "the-labyrinth"),
        ("labyrinth_preset", "the-labyrinth"),
        ("lighthouse", "lighthouse"),
        ("lighthouse_preset", "lighthouse"),
        ("rezervbase", "reserve"),
        ("rezerv_base_preset", "reserve"),
        ("sandbox", "ground-zero"),
        ("sandbox_preset", "ground-zero"),
        ("sandbox_start", "ground-zero"),
        ("sandbox_start_preset", "ground-zero"),
        ("sandbox_high", "ground-zero-21"),
        ("sandbox_high_preset", "ground-zero-21"),
        ("shoreline", "shoreline"),
        ("shoreline_preset", "shoreline"),
        ("tarkovstreets", "streets-of-tarkov"),
        ("city_preset", "streets-of-tarkov"),
        ("terminal", "terminal"),
        ("terminal_preset", "terminal"),
        ("woods", "woods"),
        ("woods_preset", "woods"),
        ("icebreaker", "icebreaker"),
        ("icebreaker_preset", "icebreaker"),
    ];
    let name = name.to_ascii_lowercase();
    NAMES.iter().find(|(n, _)| *n == name).map(|(_, k)| *k)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_map_of_the_logs_has_an_image_and_a_floor_plan() {
        for name in ["bigmap", "Shoreline", "factory4_day", "factory4_night", "Interchange", "Sandbox", "Sandbox_high", "Woods"] {
            let key = key_of_game_name(name).unwrap_or_else(|| panic!("{name} unknown"));
            assert!(by_key(key).is_some_and(|m| m.svg.is_some()), "{name}");
        }
        for name in ["TarkovStreets", "RezervBase", "Lighthouse", "laboratory", "Terminal", "Labyrinth", "Icebreaker"] {
            assert!(key_of_game_name(name).and_then(by_key).is_some(), "{name}");
        }
        assert_eq!(key_of_game_name("SomethingNew"), None);
    }

    #[test]
    fn every_map_can_be_drawn() {
        for m in all() {
            assert!(m.svg.is_some() && m.base.is_some() || m.tiles.is_some() && m.tile_transform.is_some(), "{}: no image", m.key);
            for url in m.svg.iter().chain(&m.tiles).chain(m.floors.iter().flat_map(|f| f.tiles.iter())) {
                assert!(url.starts_with("https://assets.tarkov.dev/") || url.starts_with("https://maps.tarkov.dev/"), "{url}");
            }
        }
    }

    #[test]
    fn a_height_gives_the_floor() {
        let factory = by_key("factory").unwrap();
        let name = |y: f32| factory.floor_at(Vec3::new(20.0, y, 0.0)).map(|i| factory.floors[i].name.as_str());
        assert_eq!(name(1.0), None, "main floor");
        assert_eq!(name(-3.0), Some("Tunnels"));
        let woods = by_key("woods").unwrap();
        assert_eq!(woods.floor_at(Vec3::new(0.0, 40.0, 0.0)), None, "one floor");
    }
}
