//! Embarque les fichiers du snapshot (`snapshot/*.json.gz`) dans le binaire.
//!
//! Si le dossier est vide ou absent, le crate compile quand même : le snapshot
//! est simplement vide (l'application démarre alors sur le cache disque ou se
//! télécharge les données au premier lancement). Les fichiers se génèrent avec
//! `cargo run -p ts-bench --release -- snapshot`.

use std::path::PathBuf;

fn main() {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let dir = manifest.join("snapshot");
    println!("cargo:rerun-if-changed={}", dir.display());

    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .map(|rd| {
            rd.filter_map(Result::ok).map(|e| e.path()).filter(|p| p.is_file() && p.to_string_lossy().ends_with(".json.gz")).collect()
        })
        .unwrap_or_default();
    files.sort();

    let mut out =
        String::from("/// Fichiers du snapshot embarqué : (nom, contenu gzip).\npub static SNAPSHOT_FILES: &[(&str, &[u8])] = &[\n");
    for f in &files {
        println!("cargo:rerun-if-changed={}", f.display());
        let name = f.file_name().unwrap().to_string_lossy();
        out.push_str(&format!("    ({:?}, include_bytes!({:?})),\n", name, f.display().to_string()));
    }
    out.push_str("];\n");

    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    std::fs::write(out_dir.join("snapshot_files.rs"), out).unwrap();
}
