//! Embeds the `.toml` files of every `catalog/<id>/` that has a `releases.toml` (docs/engine.md).

use std::path::{Path, PathBuf};
use std::{env, fs};

fn sorted(dir: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(dir).into_iter().flatten().flatten();
    let mut paths: Vec<PathBuf> = entries.map(|e| e.path()).collect();
    paths.sort();
    paths
}

fn main() {
    let root = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let catalog = root.join("../../catalog");
    println!("cargo:rerun-if-changed={}", catalog.display());
    let name = |p: &Path| p.file_name().unwrap().to_string_lossy().into_owned();
    let mut out = String::from("static BUILTIN: &[(&str, &[(&str, &str)])] = &[\n");
    for dir in sorted(&catalog) {
        if !dir.join("releases.toml").is_file() {
            continue;
        }
        out += &format!("    ({:?}, &[\n", name(&dir));
        for file in sorted(&dir) {
            if file.extension().is_some_and(|x| x == "toml") {
                out += &format!("        ({:?}, include_str!({file:?})),\n", name(&file));
            }
        }
        out += "    ]),\n";
    }
    out += "];\n";
    let dest = PathBuf::from(env::var("OUT_DIR").unwrap()).join("catalog.rs");
    fs::write(dest, out).unwrap();
}
