//! The catalog's `releases.toml`: which archive is which mod version (docs/engine.md, "Mod versions").

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde::Deserialize;

use crate::error::{Result, input, io};
use crate::kinds::Kind;
use crate::manifest::{FILE_NAME, Manifest};
use crate::paths;

mod files;

pub use files::RELEASES;

/// Loads a catalog when an import first needs it.
pub type Loader<'a> = &'a dyn Fn() -> Result<Catalog>;

include!(concat!(env!("OUT_DIR"), "/catalog.rs"));

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Releases {
    release: Vec<Entry>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    version: String,
    archive: String,
    sha256: Option<String>,
    #[serde(default)]
    root: Vec<String>,
    #[serde(rename = "type")]
    kind: Option<String>,
    manifest: Option<String>,
}

/// One downloadable archive of a catalog mod.
#[derive(Debug, Clone)]
pub struct Release {
    /// The catalog folder.
    pub folder: String,
    /// The `name` of the mod's manifests: every release of one catalog mod has the same.
    pub name: String,
    pub version: String,
    /// The archive's file name, for humans.
    pub archive: String,
    /// Lowercase hex; a release without one is never recognised.
    pub sha256: Option<String>,
    /// `--root` values; empty means detection.
    pub roots: Vec<String>,
    pub kind: Option<Kind>,
    /// The manifest file in the catalog folder.
    pub manifest_file: String,
    /// The `mod.toml` text to import with: that file with this release's `version`.
    pub manifest_toml: String,
}

#[derive(Debug, Default)]
pub struct Catalog {
    pub releases: Vec<Release>,
}

/// Catalog folder → file name → text.
type Files = BTreeMap<String, BTreeMap<String, String>>;

impl Catalog {
    /// The catalog compiled into the binary.
    pub fn builtin() -> Result<Catalog> {
        let text = |(n, t): &(&str, &str)| (n.to_string(), t.to_string());
        let mods = BUILTIN
            .iter()
            .map(|(id, files)| (id.to_string(), files.iter().map(text).collect()));
        Catalog::new(mods.collect())
    }

    /// Loads every `<dir>/<id>/` that has a `releases.toml`, with the `.toml` files beside it.
    pub fn load(dir: &Path) -> Result<Catalog> {
        let mut mods = Files::new();
        for (id, files) in files::release_folders(dir).map_err(|e| input(e.to_string()))? {
            let texts = mods.entry(id).or_default();
            for (name, path) in files {
                texts.insert(name, fs::read_to_string(&path).map_err(io(&path))?);
            }
        }
        Catalog::new(mods)
    }

    fn new(mods: Files) -> Result<Catalog> {
        let mut all = Catalog::default();
        let mut owner = BTreeMap::new();
        for (id, files) in &mods {
            let fail = |why: String| input(format!("catalog/{id}/{RELEASES}: {why}"));
            let text = files.get(RELEASES);
            let text = text.ok_or_else(|| fail("the file name must be lowercase".into()))?;
            let parsed: Releases = toml::from_str(text).map_err(|e| fail(e.to_string()))?;
            plain("the folder name", id).map_err(fail)?;
            for e in parsed.release {
                let fail = |why: String| fail(format!("release {:?}: {why}", e.version));
                plain("version", &e.version).map_err(fail)?;
                plain("archive", &e.archive).map_err(fail)?;
                let file = e.manifest.unwrap_or_else(|| FILE_NAME.into());
                let text = files.get(&file);
                let text = text.ok_or_else(|| fail(format!("no manifest file {file}")))?;
                let mut m: Manifest =
                    toml::from_str(text).map_err(|e| fail(format!("{file}: {e}")))?;
                let name = m.name.get_or_insert_with(|| id.clone()).clone();
                plain("name", &name).map_err(fail)?;
                if owner.entry(name.clone()).or_insert(id) != &id {
                    let other = owner[&name];
                    return Err(fail(format!("catalog/{other} is also named {name:?}")));
                }
                if all
                    .releases
                    .iter()
                    .any(|r| r.folder == *id && r.name != name)
                {
                    return Err(fail(format!("{file}: every manifest needs the same name")));
                }
                m.version = Some(e.version.clone());
                if let Some(h) = &e.sha256 {
                    let hex = |b| matches!(b, b'0'..=b'9' | b'a'..=b'f');
                    if h.len() != 64 || !h.bytes().all(hex) {
                        return Err(fail(format!("sha256 {h:?}: not 64 lowercase hex digits")));
                    }
                    if let Some(r) = all.recognise(h) {
                        let (other, v) = (&r.folder, &r.version);
                        return Err(fail(format!("sha256 also in catalog/{other} {v}")));
                    }
                }
                let kind = e.kind.as_deref().map(str::parse::<Kind>).transpose();
                let kind = kind.map_err(|e| fail(e.to_string()))?;
                if kind.is_some() && e.root.len() > 1 {
                    return Err(fail("type takes a single root".into()));
                }
                for r in &e.root {
                    paths::normalize(r).map_err(|e| fail(e.to_string()))?;
                }
                all.releases.push(Release {
                    folder: id.clone(),
                    name,
                    version: e.version,
                    archive: e.archive,
                    sha256: e.sha256,
                    roots: e.root,
                    kind,
                    manifest_file: file,
                    manifest_toml: toml::to_string(&m).expect("manifest serializes"),
                });
            }
        }
        Ok(all)
    }

    /// The release whose archive has this SHA-256 (lowercase hex).
    pub fn recognise(&self, sha256: &str) -> Option<&Release> {
        let known = |r: &&Release| r.sha256.as_deref() == Some(sha256);
        self.releases.iter().find(known)
    }

    /// Whether a catalog mod has this manifest `name`.
    pub fn names(&self, name: &str) -> bool {
        self.releases.iter().any(|r| r.name == name)
    }
}

/// Refuses control characters: these texts reach a terminal.
fn plain(what: &str, text: &str) -> Result<(), String> {
    match text.chars().any(char::is_control) {
        true => Err(format!("{what} {text:?} has a control character")),
        false => Ok(()),
    }
}
