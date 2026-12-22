//! Lists the catalog folders that have a `releases.toml`; shared by `build.rs` and `Catalog::load`.

use std::path::{Path, PathBuf};
use std::{fs, io};

pub const RELEASES: &str = "releases.toml";

/// A catalog folder's name and its `.toml` files (name, path), sorted.
pub type Folder = (String, Vec<(String, PathBuf)>);

/// The entries of `dir`, sorted; an unreadable folder or a symbolic link is an error.
fn entries(dir: &Path) -> io::Result<Vec<(String, PathBuf)>> {
    let at = |e: io::Error| io::Error::new(e.kind(), format!("{}: {e}", dir.display()));
    let mut out = Vec::new();
    for e in fs::read_dir(dir).map_err(at)? {
        let path = e.map_err(at)?.path();
        if fs::symlink_metadata(&path).map_err(at)?.is_symlink() {
            let why = format!("{}: the catalog takes no symbolic links", path.display());
            return Err(io::Error::other(why));
        }
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        out.push((name.into_owned(), path));
    }
    out.sort();
    Ok(out)
}

/// Every `<dir>/<id>/` with a `releases.toml` (in any letter case), sorted.
pub fn release_folders(dir: &Path) -> io::Result<Vec<Folder>> {
    let mut out = Vec::new();
    for (id, path) in entries(dir)? {
        if !path.is_dir() {
            continue;
        }
        let mut files = entries(&path)?;
        files.retain(|(name, _)| name.ends_with(".toml"));
        if files.iter().any(|f| f.0.eq_ignore_ascii_case(RELEASES)) {
            out.push((id, files));
        }
    }
    Ok(out)
}
