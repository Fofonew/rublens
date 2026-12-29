//! Writes the map list embedded in `ts-map` from the one of tarkov.dev
//! (`src/data/maps.json` in the-hideout/tarkov-dev, MIT license).

use anyhow::{Context, Result};
use serde_json::Value;
use std::io::Write;
use std::path::Path;
use ts_map::meta::{Extent, Floor, Label, MapMeta, TILE_SIZE};

pub fn write(source: &Path, out: &Path) -> Result<()> {
    let source: Value = serde_json::from_slice(&std::fs::read(source).with_context(|| source.display().to_string())?)?;
    let mut maps = Vec::new();
    for map in list(&source).iter().flat_map(|m| list(&m["maps"])).filter(|m| m["projection"] == "interactive") {
        maps.push(read(map).with_context(|| format!("map {}", map["key"]))?);
    }
    anyhow::ensure!(!maps.is_empty(), "no interactive map in this file");
    // One map per line: readable changes.
    let lines = maps.iter().map(serde_json::to_string).collect::<Result<Vec<_>, _>>()?;
    let mut file = std::fs::File::create(out)?;
    writeln!(file, "[\n{}\n]", lines.join(",\n"))?;
    println!("{} maps → {}", maps.len(), out.display());
    Ok(())
}

fn list(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], Vec::as_slice)
}

fn text(v: &Value) -> Option<String> {
    v.as_str().map(str::to_owned)
}

fn read(m: &Value) -> Result<MapMeta> {
    let svg = text(&m["svgPath"]);
    // The drawing when there is one, the tiles otherwise.
    let tiles = |v: &Value| if svg.is_none() { text(&v["tilePath"]) } else { None };
    let bounds = if svg.is_some() && m["svgBounds"].is_array() { &m["svgBounds"] } else { &m["bounds"] };
    // Some floors have tiles only: missing from the drawing.
    let floors = list(&m["layers"])
        .iter()
        .filter(|l| svg.is_none() || l["svgLayer"].is_string())
        .map(|l| {
            let extents = list(&l["extents"]).iter().map(|e| {
                // Corners, then a comment.
                let areas = list(&e["bounds"]).iter().map(|a| Ok(serde_json::from_value(Value::Array(vec![a[0].clone(), a[1].clone()]))?));
                Ok(Extent { height: serde_json::from_value(e["height"].clone())?, areas: areas.collect::<Result<_>>()? })
            });
            Ok(Floor {
                name: text(&l["name"]).context("floor without a name")?,
                svg: svg.as_ref().and_then(|_| text(&l["svgLayer"])),
                tiles: tiles(l),
                extents: extents.collect::<Result<_>>()?,
            })
        })
        .collect::<Result<Vec<Floor>>>()?;
    let number = |v: &Value, default: f32| v.as_f64().map_or(default, |v| v as f32);
    let labels = list(&m["labels"])
        .iter()
        .map(|l| {
            let heights = (l["top"].is_number() || l["bottom"].is_number()).then(|| [number(&l["bottom"], -1e4), number(&l["top"], 1e4)]);
            Ok(Label {
                position: serde_json::from_value(l["position"].clone())?,
                text: text(&l["text"]).context("label without a text")?,
                // Some are written as text.
                rotation: l["rotation"].as_str().and_then(|r| r.parse().ok()).unwrap_or_else(|| number(&l["rotation"], 0.0)),
                size: number(&l["size"], 100.0),
                heights,
            })
        })
        .collect::<Result<Vec<Label>>>()?;
    Ok(MapMeta {
        key: text(&m["key"]).context("no key")?,
        variants: list(&m["altMaps"]).iter().filter_map(text).collect(),
        rotation: number(&m["coordinateRotation"], 0.0),
        bounds: serde_json::from_value(bounds.clone())?,
        author: text(&m["author"]).unwrap_or_else(|| "tarkov.dev".into()),
        base: svg.as_ref().and_then(|_| text(&m["svgLayer"])),
        tiles: tiles(m),
        tile_transform: if svg.is_none() { Some(serde_json::from_value(m["transform"].clone())?) } else { None },
        tile_size: if svg.is_none() { number(&m["tileSize"], TILE_SIZE) } else { TILE_SIZE },
        svg,
        floors,
        labels,
    })
}
