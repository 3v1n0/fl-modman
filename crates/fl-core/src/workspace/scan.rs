//! Reading the game tree (strictly read-only): the base snapshot (size and mtime of every file,
//! no content read), and the cached hashes that apply, drift and `check` use. `hashes.json`
//! keeps path → size, mtime, BLAKE3.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use super::Workspace;
use crate::adapters::fs::{
    b3_file, file_stat, mtime_ns, read_json, sha256_file, walk_files, write_atomic,
};
use crate::base::{
    FileHash, SCHEMA, Snapshot, TreeManifest, manifest_id, parse_version_file, same_mtime,
};
use crate::codec::DocText;
use crate::error::{Error, Result, input, io};
use crate::hash;
use crate::target::Target;

/// Path → (size, mtime in ns, BLAKE3): a file is rehashed only when its size or mtime moved.
pub type HashCache = BTreeMap<String, (u64, u64, String)>;

/// Hashes the file `rel` of `size` and `mtime` (ns; from the listing or [`file_stat`], which
/// agree) unless `cache` holds it with the same size and mtime, and records it in `fresh`.
fn hash_cached(
    rel: &str,
    path: &Path,
    (size, mtime): (u64, u64),
    cache: &HashCache,
    fresh: &mut HashCache,
) -> Result<FileHash> {
    let b3 = match cache.get(rel) {
        Some((s, t, h)) if *s == size && same_mtime(*t, mtime) && mtime != 0 => h.clone(),
        _ => b3_file(path)?.0,
    };
    fresh.insert(rel.into(), (size, mtime, b3.clone()));
    Ok(FileHash {
        b3,
        size,
        mtime: None,
    })
}

/// Lists every file under `root` outside the user paths (read-only). With a `cache` each file
/// is hashed (reusing it); without one only its size and mtime are recorded and no content is
/// read (a file without an mtime is hashed). Returns the files and the cache entries made.
pub fn scan_files(
    root: &Path,
    target: &Target,
    cache: Option<&HashCache>,
    skipped: &mut Vec<String>,
) -> Result<(TreeManifest, HashCache)> {
    let (mut files, mut fresh, none) = (TreeManifest::new(), HashCache::new(), HashCache::new());
    let mut visit = |rel: &str, path: &Path, m: &fs::Metadata| {
        if target.is_user_path(rel) {
            return Ok(());
        }
        let h = match (cache, mtime_ns(m)) {
            (None, t) if t != 0 => FileHash {
                size: m.len(),
                mtime: Some(t),
                ..Default::default()
            },
            (cache, t) => {
                let cache = cache.unwrap_or(&none);
                hash_cached(rel, path, (m.len(), t), cache, &mut fresh)?
            }
        };
        files.insert(rel.into(), h);
        Ok(())
    };
    walk_files(root, "", &mut visit, skipped)?;
    Ok((files, fresh))
}

/// Like [`scan_files`] with a cache, for the given `paths` only, without listing folders: a
/// path that is missing or not a regular file is absent from the result. A path whose unhashed
/// `lazy` record still has the same size and mtime gets that record, unread.
pub fn scan_paths<'a>(
    root: &Path,
    paths: impl IntoIterator<Item = &'a str>,
    cache: &HashCache,
    lazy: &TreeManifest,
) -> Result<(TreeManifest, HashCache)> {
    let (mut files, mut fresh) = (TreeManifest::new(), HashCache::new());
    for rel in paths {
        let path = root.join(rel);
        if let Some(stat) = file_stat(&path).map_err(io(&path))? {
            let h = match lazy.get(rel) {
                Some(h) if h.same_stat(stat.0, stat.1) => h.clone(),
                _ => hash_cached(rel, &path, stat, cache, &mut fresh)?,
            };
            files.insert(rel.into(), h);
        }
    }
    Ok((files, fresh))
}

/// The unhashed entries of `files`.
pub(super) fn lazy(files: &TreeManifest) -> TreeManifest {
    let unhashed = files.iter().filter(|(_, h)| !h.known());
    unhashed.map(|(p, h)| (p.clone(), h.clone())).collect()
}

/// `<ws_dir>/hashes.json`, or an empty cache.
pub(super) fn load_cache(ws_dir: &Path) -> HashCache {
    read_json(&ws_dir.join("hashes.json"))
        .ok()
        .flatten()
        .unwrap_or_default()
}

/// Replaces `hashes.json` with `fresh` (the entries of the last scan) if it differs from `old`.
pub(super) fn save_cache(ws_dir: &Path, old: &HashCache, fresh: &HashCache) -> Result<()> {
    if fresh != old {
        let json = serde_json::to_vec(fresh).expect("cache serializes");
        write_atomic(&ws_dir.join("hashes.json"), &json)?;
    }
    Ok(())
}

impl Workspace {
    /// Compares the game with the expected tree (the base plus the last complete generation):
    /// files fl-modman placed are rehashed, the rest is compared by size and mtime (hashed when
    /// those moved and the hash is known). `full` hashes every file and records in the base the
    /// hashes it lacked. Returns the number of files checked, one line per mismatch on a file
    /// fl-modman placed or hid or the exe, and one line per other changed base file (the game or
    /// the user changed it; information only, as apply leaves it). A hidden file is expected
    /// absent.
    pub fn check_game(&self, full: bool) -> Result<(usize, Vec<String>, Vec<String>)> {
        let mut base = self.base()?;
        let last = self.last()?.unwrap_or_default();
        let placed = &last.files;
        let mut expected = last.expected(&base.files);
        expected.retain(|p, _| !self.t.drift_ignored(p));
        let mut cache = match full {
            true => HashCache::new(),
            false => load_cache(&self.dir),
        };
        cache.retain(|p, _| !placed.contains_key(p));
        let (game, paths) = (&self.state.game, expected.keys().map(String::as_str));
        let cur = scan_paths(game, paths, &cache, &lazy(&expected))?.0;
        let lines = expected.iter().filter_map(|(p, want)| match cur.get(p) {
            None => Some((p, format!("{p}: missing"))),
            Some(c) if c.b3 != want.b3 => Some((p, format!("{p}: content changed"))),
            Some(_) => None,
        });
        let managed = |p: &str| placed.contains_key(p) || p == self.t.exe;
        let (bad, info): (Vec<_>, Vec<_>) = lines.partition(|(p, _)| managed(p));
        let mut bad: Vec<String> = bad.into_iter().map(|l| l.1).collect();
        // A hidden file is expected absent; one that is back is a mismatch.
        let back = last
            .hidden
            .iter()
            .filter(|p| fs::symlink_metadata(game.join(p)).is_ok());
        bad.extend(back.map(|p| format!("{p}: hidden by a mod but present")));
        let info = info.into_iter().map(|l| l.1).collect();
        if full {
            let unread = cur
                .iter()
                .filter(|(_, h)| !h.known())
                .map(|(p, _)| p.as_str());
            let read = scan_paths(game, unread, &cache, &TreeManifest::new())?.0;
            for (p, h) in &read {
                if let Some(b) = base.files.get_mut(p) {
                    b.b3 = h.b3.clone();
                }
            }
            if !read.is_empty() {
                self.write_base(&base)?;
            }
        }
        Ok((expected.len(), bad, info))
    }
}

impl Snapshot {
    /// Scans `root` read-only: hashes every file outside the user paths and reads the
    /// managed documents and the identity files. (Init records sizes and mtimes instead.)
    pub fn scan(root: &Path, target: &Target) -> Result<Self> {
        let mut skipped = Vec::new();
        let files = scan_files(root, target, Some(&HashCache::new()), &mut skipped)?.0;
        Self::from_files(root, target, files, skipped)
    }

    /// The snapshot of `root` given its hashed `files`.
    pub fn from_files(
        root: &Path,
        t: &Target,
        files: TreeManifest,
        skipped: Vec<String>,
    ) -> Result<Self> {
        let (schema, target) = (SCHEMA, t.id.clone());
        let mut s = Snapshot {
            schema,
            target,
            files,
            skipped,
            ..Default::default()
        };
        s.refresh(root, t, |_| true)?;
        Ok(s)
    }

    /// Re-reads from `root` the documents and identity files for which `only` holds (as
    /// listed in `files`) and recomputes the id.
    pub fn refresh(&mut self, root: &Path, t: &Target, only: impl Fn(&str) -> bool) -> Result<()> {
        let read = |rel: &str| {
            let p = root.join(rel);
            fs::read(&p).map_err(io(&p))
        };
        // The documents are read anyway, so their hashes are always known.
        for doc in [&t.sider_ini, &t.map_teams].into_iter().filter(|d| only(d)) {
            match self.files.get_mut(doc) {
                Some(f) => {
                    let bytes = read(doc)?;
                    f.b3 = hash::b3_bytes(&bytes);
                    self.docs.insert(doc.clone(), DocText::decode(&bytes))
                }
                None => self.docs.remove(doc),
            };
        }
        let has = |rel: &String| only(rel) && self.files.contains_key(rel);
        if only(&t.exe) {
            let exe = has(&t.exe).then(|| sha256_file(&root.join(&t.exe)));
            self.exe_sha256 = exe.transpose()?;
        }
        if only(&t.version_file) {
            let v = has(&t.version_file)
                .then(|| read(&t.version_file))
                .transpose()?;
            self.version = v.and_then(|v| parse_version_file(&String::from_utf8_lossy(&v)));
        }
        self.id = manifest_id(&self.files);
        Ok(())
    }

    pub fn load(path: &Path) -> Result<Self> {
        let text = fs::read_to_string(path).map_err(io(path))?;
        let snap: Snapshot = serde_json::from_str(&text).map_err(|source| Error::Json {
            path: path.into(),
            source,
        })?;
        if snap.schema != SCHEMA {
            return Err(input(format!(
                "{}: unsupported snapshot schema {}",
                path.display(),
                snap.schema
            )));
        }
        Ok(snap)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Init (a folder walk) and a plan (single-path stats) must record the same size and mtime,
    /// or every unhashed base file would look changed after init.
    #[test]
    fn walk_and_single_path_stat_agree() {
        let root = std::env::temp_dir().join(format!("fl-stat-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("Data")).unwrap();
        fs::write(root.join("Data/a.cpk"), b"abc").unwrap();
        fs::write(root.join("b.txt"), b"").unwrap();
        let t = Target::fl27();
        let (walked, _) = scan_files(&root, &t, None, &mut Vec::new()).unwrap();
        let paths = walked.keys().map(String::as_str);
        let (stat, fresh) = scan_paths(&root, paths, &HashCache::new(), &walked).unwrap();
        let _ = fs::remove_dir_all(&root);
        assert_eq!(stat, walked);
        assert!(fresh.is_empty(), "nothing read: {fresh:?}");
        assert!(walked.values().all(|h| h.mtime.is_some_and(|t| t != 0)));
    }
}
