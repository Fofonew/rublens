//! Raid maps, without a window or the network.
//!
//! - [`meta`]: which maps exist, how a game position lands on them, their
//!   floors and place names (built in);
//! - [`geo`]: from game coordinates to map coordinates;
//! - [`mesh`]: an SVG map turned into colored triangles, once, so that moving
//!   and zooming only change a matrix on the graphics card;
//! - [`extracts`]: what each extract asks for;
//! - [`keys`]: the maps a key is for;
//! - [`markers`]: extracts, spawns, locked doors... sorted into layers.

pub mod extracts;
pub mod geo;
pub mod keys;
pub mod markers;
pub mod mesh;
pub mod meta;

pub use extracts::Rule;
pub use geo::{Projection, Vec3};
pub use keys::KeyMaps;
pub use markers::{Layer, MapData, Marker, Shape};

pub use mesh::{Mesh, Vertex};
pub use meta::{Floor, MapMeta};

#[derive(Debug, thiserror::Error)]
pub enum MapError {
    #[error("unreadable map image: {0}")]
    Svg(String),
    #[error("unreadable map data: {0}")]
    Data(#[from] serde_json::Error),
}
