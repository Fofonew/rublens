//! - Builds in every interface language found in `locales/`: adding a
//!   language is adding a file there.
//! - Gives the executable its icon and its description (Start menu, Task
//!   Manager, file properties). The icon comes from `ts-bench icon`.

use std::fmt::Write;

const ICON: &str = "assets/rublens.ico";

fn main() {
    locales();
    if std::env::var("CARGO_CFG_WINDOWS").is_ok() {
        println!("cargo:rerun-if-changed={ICON}");
        winresource::WindowsResource::new()
            .set_icon(ICON)
            .set("ProductName", "Rublens")
            .set("FileDescription", "Rublens")
            .set("OriginalFilename", "rublens.exe")
            .set("LegalCopyright", "MIT license")
            .compile()
            .expect("executable resources");
    }
}

fn locales() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("locales");
    println!("cargo:rerun-if-changed={}", dir.display());
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .expect("locales folder")
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "toml"))
        .collect();
    files.sort();
    let mut out = String::from("/// Built-in interface languages: (code, TOML source).\npub const BUILTIN: &[(&str, &str)] = &[\n");
    for f in &files {
        println!("cargo:rerun-if-changed={}", f.display());
        let code = f.file_stem().and_then(|s| s.to_str()).expect("file name");
        writeln!(out, "    ({code:?}, include_str!({:?})),", f.display().to_string()).unwrap();
    }
    out.push_str("];\n");
    let dest = std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("locales.rs");
    std::fs::write(dest, out).unwrap();
}
