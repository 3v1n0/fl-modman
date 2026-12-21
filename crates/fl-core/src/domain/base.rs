//! Tree hash manifests and the base snapshot: the first-run scan of the game dir, with any
//! hand-installed mods frozen inside it (grilling Q8). The base is lazy: files are hashed when a
//! plan first touches them. Scanning is `workspace::scan`.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::codec::DocText;
use crate::hash;

/// Schema 2 base files may hold no hash (`b3` empty) but their mtime. Schema 1 (every file
/// hashed) is turned into schema 2 by `workspace::migrate`.
pub const SCHEMA: u32 = 2;

/// A file's BLAKE3 and size. In a base snapshot `b3` is empty until the file is first hashed
/// (init records size and mtime only); such a file is unchanged while its size and mtime are.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileHash {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub b3: String,
    pub size: u64,
    /// Modification time in ns since the Unix epoch, recorded by init.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mtime: Option<u64>,
}

impl FileHash {
    /// Whether the content hash is known.
    pub fn known(&self) -> bool {
        !self.b3.is_empty()
    }

    /// Whether a file of `size` and `mtime` still is this unhashed record.
    pub fn same_stat(&self, size: u64, mtime: u64) -> bool {
        !self.known()
            && self.size == size
            && self.mtime.is_some_and(|t| same_mtime(t, mtime))
            && mtime != 0
    }
}

/// Mtimes in ns compared at NTFS's 100 ns: a workspace written on a finer filesystem (ext4 keeps
/// ns) and read on a coarser one must not see every file as changed. An mtime exactly one hour
/// off is the same too: FAT keeps local time, and Windows reports it an hour off across a DST
/// change (as `robocopy /DST`).
pub fn same_mtime(a: u64, b: u64) -> bool {
    const HOUR: u64 = 36_000_000_000; // in 100 ns
    matches!((a / 100).abs_diff(b / 100), 0 | HOUR)
}

/// Path (relative, `/`-separated) → content hash. User paths are never included.
pub type TreeManifest = BTreeMap<String, FileHash>;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    pub schema: u32,
    /// BLAKE3 of the file manifest, shortened; stable for identical trees.
    pub id: String,
    pub target: String,
    /// SHA-256 of the game exe (the `exe` guard of `mod.toml` compares against it).
    pub exe_sha256: Option<String>,
    /// Contents of the target's `version_file`.
    pub version: Option<String>,
    pub files: TreeManifest,
    /// Raw text of the managed documents present in the tree.
    pub docs: BTreeMap<String, DocText>,
    /// Entries that were skipped (symlinks, special files), for the user to review.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skipped: Vec<String>,
}

pub fn manifest_id(files: &TreeManifest) -> String {
    let canonical = serde_json::to_vec(files).expect("manifest serializes");
    hash::b3_bytes(&canonical)[..16].to_string()
}

/// Reads a version from `version.ini`/`version.txt`: the first meaningful line, either a bare
/// value (`27.1.0`) or `key = value`.
pub fn parse_version_file(text: &str) -> Option<String> {
    text.lines()
        .map(|l| l.trim_start_matches('\u{feff}').trim())
        .find(|l| !l.is_empty() && !l.starts_with(['[', ';', '#']))
        .map(|l| l.split_once('=').map_or(l, |(_, v)| v.trim()))
        .map(|v| v.trim_matches('"').to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mtimes_match_at_100_ns() {
        // ext4 keeps ns; NTFS keeps 100 ns: the same instant read back on NTFS.
        assert!(same_mtime(
            1_793_638_992_414_535_281,
            1_793_638_992_414_535_200
        ));
        assert!(!same_mtime(
            1_793_638_992_414_535_281,
            1_793_638_992_414_535_100
        ));
        let f = FileHash {
            b3: String::new(),
            size: 24,
            mtime: Some(1_793_638_992_414_535_281),
        };
        assert!(f.same_stat(24, 1_793_638_992_414_535_200));
    }

    #[test]
    fn version_file_forms() {
        assert_eq!(parse_version_file("27.1.0\r\n").as_deref(), Some("27.1.0"));
        assert_eq!(
            parse_version_file("[ver]\nversion = \"2.2.0\"\n").as_deref(),
            Some("2.2.0")
        );
        assert_eq!(parse_version_file("\n"), None);
    }
}
