//! The catalog's `releases.toml`: which archive is which mod version (docs/engine.md, "Mod versions").

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde::Deserialize;

use crate::error::{Result, input, io};
use crate::kinds::Kind;
use crate::manifest::{FILE_NAME, Manifest};
use crate::paths;

pub const RELEASES: &str = "releases.toml";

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
    pub catalog: String,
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
    pub file: String,
    /// The `mod.toml` text to import with: that file with this release's `version`.
    pub manifest: String,
}

#[derive(Debug, Default)]
pub struct Catalog {
    pub releases: Vec<Release>,
}

/// Catalog folder → file name → text.
type Files = BTreeMap<String, BTreeMap<String, String>>;

impl Catalog {
    /// The catalog compiled into the binary.
    pub fn builtin() -> Catalog {
        let text = |(n, t): &(&str, &str)| (n.to_string(), t.to_string());
        let mods = BUILTIN
            .iter()
            .map(|(id, files)| (id.to_string(), files.iter().map(text).collect()));
        Catalog::new(mods.collect()).expect("the built-in catalog loads (tests/catalog.rs)")
    }

    /// Loads every `<dir>/<id>/` that has a `releases.toml`, with the `.toml` files beside it.
    pub fn load(dir: &Path) -> Result<Catalog> {
        let name = |p: &Path| {
            p.file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        };
        let mut mods = Files::new();
        for e in fs::read_dir(dir).map_err(io(dir))? {
            let d = e.map_err(io(dir))?.path();
            if !d.join(RELEASES).is_file() {
                continue;
            }
            let files = mods.entry(name(&d)).or_default();
            for f in fs::read_dir(&d).map_err(io(&d))? {
                let f = f.map_err(io(&d))?.path();
                if f.extension().is_some_and(|x| x == "toml") {
                    files.insert(name(&f), fs::read_to_string(&f).map_err(io(&f))?);
                }
            }
        }
        Catalog::new(mods)
    }

    fn new(mods: Files) -> Result<Catalog> {
        let mut all = Catalog::default();
        let mut owner = BTreeMap::new();
        for (id, files) in &mods {
            let fail = |why: String| input(format!("catalog/{id}/{RELEASES}: {why}"));
            let parsed: Releases =
                toml::from_str(&files[RELEASES]).map_err(|e| fail(e.to_string()))?;
            for e in parsed.release {
                let fail = |why: String| fail(format!("release {}: {why}", e.version));
                let file = e.manifest.unwrap_or_else(|| FILE_NAME.into());
                let text = files.get(&file);
                let text = text.ok_or_else(|| fail(format!("no manifest file {file}")))?;
                let mut m: Manifest =
                    toml::from_str(text).map_err(|e| fail(format!("{file}: {e}")))?;
                let name = m.name.get_or_insert_with(|| id.clone()).clone();
                if owner.entry(name.clone()).or_insert(id) != &id {
                    let other = owner[&name];
                    return Err(fail(format!("catalog/{other} is also named {name:?}")));
                }
                if all
                    .releases
                    .iter()
                    .any(|r| r.catalog == *id && r.name != name)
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
                        let (other, v) = (&r.catalog, &r.version);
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
                    catalog: id.clone(),
                    name,
                    version: e.version,
                    archive: e.archive,
                    sha256: e.sha256,
                    roots: e.root,
                    kind,
                    file,
                    manifest: toml::to_string(&m).expect("manifest serializes"),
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
}
