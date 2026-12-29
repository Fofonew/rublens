//! Layers of the workspace: which crate may depend on which.
//!
//! Adding a dependency between crates is a design decision: it is made here
//! first, and explained in docs/DEVELOPMENT.md when it changes a layer.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// Allowed dependencies between the libraries. The applications may use any
/// library; nothing may use an application.
const ALLOWED: &[(&str, &[&str])] = &[
    // Domain: decisions only.
    ("ts-core", &[]),
    ("ts-config", &["ts-core"]),
    ("ts-data", &["ts-core"]),
    ("ts-update", &[]),
    ("ts-map", &["ts-core"]),
    ("ts-group", &[]),
    // System.
    ("ts-platform", &["ts-core"]),
    ("ts-input", &["ts-config"]),
    ("ts-capture", &["ts-platform"]),
    ("ts-overlay", &["ts-platform", "ts-capture"]),
    ("ts-ocr", &["ts-platform", "ts-capture"]),
    // Reading of the screen.
    ("ts-vision", &["ts-core", "ts-platform", "ts-capture"]),
    ("ts-scan", &["ts-core", "ts-platform", "ts-capture", "ts-vision", "ts-ocr"]),
];

/// Crates whose code must run without Windows, network or window library.
const PURE: &[&str] = &["ts-core", "ts-config"];
const SYSTEM: &[&str] = &["windows", "ureq", "eframe"];

/// Dependencies of each package of `folder`, all targets included, without
/// the ones of the tests.
fn packages(folder: &str) -> BTreeMap<String, BTreeSet<String>> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(folder);
    let mut found = BTreeMap::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let Ok(text) = std::fs::read_to_string(entry.unwrap().path().join("Cargo.toml")) else { continue };
        let manifest: toml::Table = toml::from_str(&text).unwrap();
        let name = manifest["package"]["name"].as_str().unwrap().to_owned();
        found.insert(name, dependencies(&manifest));
    }
    found
}

fn dependencies(manifest: &toml::Table) -> BTreeSet<String> {
    let targets = manifest.get("target").and_then(|t| t.as_table()).into_iter().flat_map(|t| t.values()).filter_map(|t| t.as_table());
    std::iter::once(manifest)
        .chain(targets)
        .flat_map(|t| ["dependencies", "build-dependencies"].into_iter().filter_map(|k| t.get(k)?.as_table()))
        .flat_map(|d| d.keys().cloned())
        .collect()
}

#[test]
fn libraries_respect_the_layers() {
    let apps = packages("apps");
    let crates = packages("crates");
    let allowed: BTreeMap<&str, &[&str]> = ALLOWED.iter().copied().collect();
    let mut errors = Vec::new();
    for (name, deps) in &crates {
        let Some(allowed) = allowed.get(name.as_str()) else {
            errors.push(format!("{name} has no layer: add it to ALLOWED"));
            continue;
        };
        for dep in deps {
            if apps.contains_key(dep) || (crates.contains_key(dep) && !allowed.contains(&dep.as_str())) {
                errors.push(format!("{name} must not depend on {dep}"));
            }
            if PURE.contains(&name.as_str()) && SYSTEM.contains(&dep.as_str()) {
                errors.push(format!("{name} must stay free of system code, not depend on {dep}"));
            }
        }
    }
    for (name, deps) in &apps {
        errors.extend(deps.iter().filter(|d| apps.contains_key(*d)).map(|d| format!("{name} must not depend on the application {d}")));
    }
    assert!(errors.is_empty(), "{}", errors.join("\n"));
    assert_eq!(crates.len(), ALLOWED.len(), "ALLOWED names a crate that no longer exists");
}
