//! Embeds the `.toml` files of every `catalog/<id>/` that has a `releases.toml` (docs/engine.md).

use std::path::PathBuf;
use std::{env, fs};

#[path = "src/catalog/files.rs"]
mod files;

fn main() {
    let root = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let catalog = root.join("../../catalog");
    println!("cargo:rerun-if-changed={}", catalog.display());
    let folders = files::release_folders(&catalog).unwrap_or_else(|e| panic!("catalog: {e}"));
    let mut out = String::from("static BUILTIN: &[(&str, &[(&str, &str)])] = &[\n");
    for (id, files) in folders {
        out += &format!("    ({id:?}, &[\n");
        for (name, path) in files {
            out += &format!("        ({name:?}, include_str!({path:?})),\n");
        }
        out += "    ]),\n";
    }
    out += "];\n";
    let dest = PathBuf::from(env::var("OUT_DIR").unwrap()).join("catalog.rs");
    fs::write(dest, out).unwrap();
}
