//! `mod.toml` and mod packages (schema: docs/mod-toml.md).
//!
//! A package is a folder `<mods>/<id>/` holding `mod.toml` and the payload; the folder name is
//! the mod id and `from` paths are relative to the folder. [`Package::new`] validates the
//! manifest against the target and resolves every put to concrete tree paths; loading it from
//! disk is `workspace::index`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::base::{FileHash, TreeManifest};
use crate::codec::map_teams;
use crate::error::{Error, Result};
use crate::paths;
use crate::target::Target;

pub const FILE_NAME: &str = "mod.toml";
/// Payload index of an imported mod: path → BLAKE3 + size, written once at import.
pub const INDEX: &str = "index.json";

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub name: Option<String>,
    pub version: Option<String>,
    /// SHA-256 of the only game exe this mod works with; on any other exe it is skipped.
    pub exe: Option<String>,
    /// `sider.ini` `cpk.root` values (`.\livecpk\Name`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cpk_root: Vec<String>,
    /// `sider.ini` `lua.module` values (`Name.lua`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lua_module: Vec<String>,
    /// `map_teams.txt` rows (`teamId, slot, name, folder # comment`), at most one per team.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub map_teams: Vec<String>,
    /// Kit server map rows (`teamId, "folder under @kits"`), at most one per team.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kit_map: Vec<String>,
    /// Stock game files (`@root/path`, files of the base snapshot) removed from the game while
    /// the mod is on; each is kept in `originals/` and comes back when the mod is off.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hide: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub put: Vec<Put>,
}

/// Copies a payload file, or a folder when `from` ends in `/`, to `@root/path`. A `to` ending
/// in `/` is a folder that receives the file (or the folder's contents).
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Put {
    pub from: String,
    pub to: String,
}

/// A file a package puts into the tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PutFile {
    pub hash: FileHash,
    /// Package-relative source path.
    pub source: String,
}

#[derive(Debug, Clone)]
pub struct Package {
    pub id: String,
    pub dir: PathBuf,
    pub manifest: Manifest,
    /// Package-relative payload files from the index, used to link whole folders.
    pub payload: TreeManifest,
    /// Tree path → file. Later puts overlay earlier ones.
    pub puts: BTreeMap<String, PutFile>,
    /// Tree paths the mod hides (build checks they are base files).
    pub hides: BTreeSet<String>,
}

impl Package {
    /// Validates `manifest` against the target and resolves its puts over the payload `files`
    /// (package-relative). The error is the reason only; the caller names the mod.
    pub fn new(
        id: String,
        dir: PathBuf,
        mut manifest: Manifest,
        files: &TreeManifest,
        target: &Target,
    ) -> Result<Self, String> {
        let puts = resolve_puts(&manifest.put, files, target).map_err(|e| e.to_string())?;
        if let Some(p) = puts
            .keys()
            .find(|p| target.is_doc(p) || target.is_user_path(p))
        {
            return Err(format!(
                "put on {p}: managed document or user file (use cpk_root / lua_module / map_teams)"
            ));
        }
        let below = |p: &&String| {
            let inside = |d: &&String| p.len() > d.len() && p.as_bytes()[d.len()] == b'/';
            let docs = target.docs();
            docs.iter()
                .any(|d| inside(d) && p[..d.len()].eq_ignore_ascii_case(d))
        };
        if let Some(p) = puts.keys().find(below) {
            return Err(format!("put on {p}: a managed document is no folder"));
        }
        let mut hides = BTreeSet::new();
        for h in &manifest.hide {
            let p = target.resolve(h).map_err(|e| e.to_string())?;
            if h.ends_with('/') || p.is_empty() {
                return Err(format!("hide {h:?}: name a file, not a folder"));
            }
            if target.is_doc(&p) || target.is_user_path(&p) {
                return Err(format!("hide {p}: managed document or user file"));
            }
            if puts.contains_key(&p) {
                return Err(format!("hide {p}: the mod also puts it"));
            }
            // fl-modman reads both to tell the game version; any case (Windows, Wine).
            if [&target.exe, &target.version_file]
                .iter()
                .any(|f| p.eq_ignore_ascii_case(f))
            {
                return Err(format!(
                    "hide {p}: the game exe or version file (fl-modman reads it to tell the game version)"
                ));
            }
            hides.insert(p);
        }
        for v in manifest.cpk_root.iter().chain(&manifest.lua_module) {
            if v.contains(['"', '\r', '\n']) || v.trim().is_empty() {
                return Err(format!("{v:?} is not a valid sider.ini value"));
            }
        }
        if let Some(v) = manifest.cpk_root.iter().find(|v| !v.starts_with(".\\")) {
            return Err(format!(
                "cpk_root {v:?} must be relative (.\\…); absolute and Z:\\ paths break under Wine"
            ));
        }
        let mut teams = Vec::new();
        for row in &manifest.map_teams {
            match map_teams::parse_row(row) {
                Some(f) if !row.contains(['\r', '\n']) => {
                    let key = map_teams::normalize_key(&f[0]);
                    if teams.contains(&key) {
                        return Err(format!("team {key} has two map_teams rows"));
                    }
                    teams.push(key);
                }
                _ => return Err(format!("map_teams row {row:?} needs >= 4 fields")),
            }
        }
        let mut kits = Vec::new();
        for row in &manifest.kit_map {
            let fields = map_teams::parse_kit_row(row).filter(|_| !row.contains(['\r', '\n']));
            let Some([id, path]) = fields.as_deref() else {
                return Err(format!("kit_map row {row:?} must be teamId, \"folder\""));
            };
            let key = map_teams::normalize_key(id);
            let escapes = path
                .split(['\\', '/'])
                .any(|p| p == ".." || p.contains(':'));
            if escapes || path.starts_with(['\\', '/']) {
                return Err(format!(
                    "kit_map row {row:?}: the folder must be inside the kit folder"
                ));
            }
            if kits.contains(&key) {
                return Err(format!("team {key} has two kit_map rows"));
            }
            kits.push(key);
        }
        if let Some(exe) = &mut manifest.exe {
            *exe = exe.to_ascii_lowercase();
        }
        Ok(Package {
            id,
            dir,
            manifest,
            payload: files.clone(),
            puts,
            hides,
        })
    }
}

fn resolve_puts(
    ops: &[Put],
    files: &TreeManifest,
    target: &Target,
) -> Result<BTreeMap<String, PutFile>> {
    let mut out = BTreeMap::new();
    for op in ops {
        let folder = op.from.ends_with('/') || op.from.ends_with('\\');
        let into_dir = op.to.ends_with('/');
        let from = paths::normalize(&op.from)?;
        let to = target.resolve(&op.to)?;
        let sources: Vec<(&String, String)> = if folder {
            if !into_dir {
                return Err(Error::Input(format!(
                    "put {:?}: a folder needs `to` ending in '/'",
                    op.from
                )));
            }
            files
                .keys()
                .filter(|k| k.len() > from.len() && paths::is_within(k, &from))
                .map(|k| (k, paths::join(&to, k[from.len()..].trim_start_matches('/'))))
                .collect()
        } else {
            let name = from.rsplit('/').next().unwrap_or(&from);
            let dest = if into_dir {
                paths::join(&to, name)
            } else {
                to.clone()
            };
            files
                .get_key_value(&from)
                .map(|(k, _)| (k, dest))
                .into_iter()
                .collect()
        };
        if sources.is_empty() {
            return Err(Error::Input(format!(
                "from {:?} matches no file in the package",
                op.from
            )));
        }
        for (src, dest) in sources {
            let pf = PutFile {
                hash: files[src].clone(),
                source: src.clone(),
            };
            out.insert(dest, pf);
        }
    }
    Ok(out)
}

/// Normalizes a `sider.ini` value for comparison: Windows paths, case-insensitive, either
/// separator.
pub fn ini_key(value: &str) -> String {
    value.trim().replace('/', "\\").to_ascii_lowercase()
}

/// On a case-insensitive filesystem `A.dll` and `a.dll` are one file: every put (and hide) takes
/// the spelling the base uses, else the first package (by id) that puts it, so build, plan and
/// apply see one path, the base file is kept before it is replaced and put back after.
pub fn fold_case(pkgs: &mut BTreeMap<String, Package>, base: &TreeManifest) {
    let mut seen: BTreeMap<String, String> = base
        .keys()
        .map(|k| (k.to_ascii_lowercase(), k.clone()))
        .collect();
    for p in pkgs.values_mut() {
        p.puts = std::mem::take(&mut p.puts)
            .into_iter()
            .map(|(k, f)| (seen.entry(k.to_ascii_lowercase()).or_insert(k).clone(), f))
            .collect();
        p.hides = std::mem::take(&mut p.hides)
            .into_iter()
            .map(|k| seen.entry(k.to_ascii_lowercase()).or_insert(k).clone())
            .collect();
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    fn fixture(id: &str) -> Package {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/mods")
            .join(id);
        Package::load(&dir, &Target::fl27()).unwrap()
    }

    #[test]
    fn folder_and_file_puts_resolve() {
        let p = fixture("mariano-closs-v5");
        assert!(
            p.puts
                .contains_key("SiderAddons/livecpk/Mariano Closs V5/eng/sound/acb/00_TEAM.acb")
        );
        assert_eq!(p.puts.len(), 7);
        let cam = fixture("camera-epl");
        assert_eq!(cam.puts.len(), 8);
        assert!(
            cam.puts
                .contains_key("SiderAddons/modules/BroadCastCam.ini")
        );
        assert_eq!(ini_key(r".\LiveCpk/X"), r".\livecpk\x");
    }
}
