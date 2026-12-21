//! The game's logs: Sider's `sider.log`, `ReShade.log`, the `*.log` of mods in the game root and
//! `SiderAddons`, and `*.txt` in folders named like `*log*`. The game rewrites some of them at
//! every start (sider.log), so [`snapshot`] copies them into `<workspace>/logs/<UTC time>/`
//! when they changed, keeping the newest [`KEEP`]. The game folder is only read.

use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::error::{Result, input, io};

/// Snapshots kept in `<workspace>/logs/`.
pub const KEEP: usize = 20;
/// [`tail`] reads at most this much from the end of a file.
const TAIL_BYTES: u64 = 1 << 20;
/// What a snapshot keeps of one log (its end) and of all logs together: a mod can ship a huge
/// `*.log`, and 20 snapshots of it must not fill the disk.
const SNAP_FILE_BYTES: u64 = 16 << 20;
const SNAP_TOTAL_BYTES: u64 = 64 << 20;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogFile {
    /// Relative to the game folder (or the snapshot), `/`-separated.
    pub rel: String,
    pub path: PathBuf,
    pub size: u64,
    pub modified: SystemTime,
}

/// One snapshot: `<workspace>/logs/<name>/` and the files in it.
#[derive(Debug, Clone)]
pub struct Session {
    pub dir: PathBuf,
    pub files: Vec<LogFile>,
}

impl Session {
    /// "2026-12-21 14:03:12 UTC", from the folder name `20261221-140312`.
    pub fn when(&self) -> String {
        let n = self.dir.file_name().unwrap_or_default().to_string_lossy();
        match (
            n.get(0..4),
            n.get(4..6),
            n.get(6..8),
            n.get(9..11),
            n.get(11..13),
        ) {
            (Some(y), Some(mo), Some(d), Some(h), Some(mi)) => {
                let s = n.get(13..15).unwrap_or("00");
                format!("{y}-{mo}-{d} {h}:{mi}:{s} UTC")
            }
            _ => n.into_owned(),
        }
    }
}

fn log_file(root: &Path, path: PathBuf) -> Option<LogFile> {
    let m = fs::metadata(&path).ok()?;
    let rel = path.strip_prefix(root).ok()?;
    let rel: Vec<_> = rel.iter().map(|c| c.to_string_lossy()).collect();
    let (rel, size, modified) = (rel.join("/"), m.len(), m.modified().ok()?);
    Some(LogFile {
        rel,
        path,
        size,
        modified,
    })
}

/// `*.log` in the game root, in `SiderAddons` and its folders two levels down, and in root
/// folders named like `*log*`; plus `*.txt` in any of those folders named like `*log*`.
/// Sorted by relative path; a missing game folder has none.
pub fn find(game: &Path) -> Vec<LogFile> {
    fn walk(game: &Path, dir: &Path, depth: usize, out: &mut Vec<LogFile>) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        let dir_name = dir.file_name().unwrap_or_default().to_string_lossy();
        let log_dir = depth > 0 && dir_name.to_lowercase().contains("log");
        for e in entries.flatten() {
            let Ok(kind) = e.file_type() else { continue };
            let name = e.file_name().to_string_lossy().to_lowercase();
            if kind.is_dir() {
                let top = depth == 0 && (name == "sideraddons" || name.contains("log"));
                if top || (1..3).contains(&depth) {
                    walk(game, &e.path(), depth + 1, out);
                }
            } else if kind.is_file()
                && (name.ends_with(".log") || log_dir && name.ends_with(".txt"))
            {
                out.extend(log_file(game, e.path()));
            }
        }
    }
    let mut out = Vec::new();
    walk(game, game, 0, &mut out);
    out.sort_by(|a, b| a.rel.cmp(&b.rel));
    out
}

/// The last `n` lines of `path` (from at most its last MiB), not UTF-8 bytes replaced.
pub fn tail(path: &Path, n: usize) -> Result<Vec<String>> {
    let mut f = File::open(path).map_err(io(path))?;
    let start = f
        .metadata()
        .map_err(io(path))?
        .len()
        .saturating_sub(TAIL_BYTES);
    f.seek(SeekFrom::Start(start)).map_err(io(path))?;
    let mut buf = Vec::new();
    f.read_to_end(&mut buf).map_err(io(path))?;
    let text = String::from_utf8_lossy(&buf);
    // Started mid-file: the first line is a fragment.
    let lines: Vec<&str> = text.lines().skip(usize::from(start > 0)).collect();
    let from = lines.len().saturating_sub(n);
    Ok(lines[from..].iter().map(|l| l.to_string()).collect())
}

/// The snapshots in `<workspace>/logs/`, newest first.
pub fn sessions(ws: &Path) -> Vec<Session> {
    fn walk(root: &Path, dir: &Path, out: &mut Vec<LogFile>) {
        for e in fs::read_dir(dir).into_iter().flatten().flatten() {
            match e.file_type() {
                Ok(k) if k.is_dir() => walk(root, &e.path(), out),
                Ok(k) if k.is_file() => out.extend(log_file(root, e.path())),
                _ => {}
            }
        }
    }
    let root = ws.join("logs");
    let mut dirs: Vec<PathBuf> = fs::read_dir(&root)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|k| k.is_dir()))
        .filter(|e| {
            e.file_name()
                .to_string_lossy()
                .starts_with(|c: char| c.is_ascii_digit())
        })
        .map(|e| e.path())
        .collect();
    dirs.sort_by(|a, b| b.cmp(a));
    let session = |dir: PathBuf| {
        let mut files = Vec::new();
        walk(&dir, &dir, &mut files);
        files.sort_by(|a, b| a.rel.cmp(&b.rel));
        Session { dir, files }
    };
    dirs.into_iter().map(session).collect()
}

fn secs(t: SystemTime) -> u64 {
    t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// `20261221-140312` (UTC): sorts by time, valid on every filesystem.
fn stamp(t: SystemTime) -> String {
    let s = secs(t);
    // Days to civil date (H. Hinnant's algorithm).
    let z = (s / 86_400) as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    let r = s % 86_400;
    format!(
        "{y:04}{m:02}{d:02}-{:02}{:02}{:02}",
        r / 3600,
        r / 60 % 60,
        r % 60
    )
}

/// Copies the game's logs into `<workspace>/logs/<UTC time>/` when any changed (size or mtime,
/// to the second) since the newest snapshot, then removes all but the newest [`KEEP`]. The
/// folder made, or None when nothing changed or there are no logs.
pub fn snapshot(game: &Path, ws: &Path) -> Result<Option<PathBuf>> {
    let now = find(game);
    let all = sessions(ws);
    let key = |f: &LogFile| (f.rel.clone(), f.size, secs(f.modified));
    let unchanged = |s: &Session| s.files.iter().map(key).eq(now.iter().map(key));
    if now.is_empty() || all.first().is_some_and(unchanged) {
        return Ok(None);
    }
    let base = stamp(SystemTime::now());
    let name = |i: usize| match i {
        0 => ws.join("logs").join(&base),
        _ => ws.join("logs").join(format!("{base}-{i:02}")),
    };
    // After the last one of this second, not in a gap pruning left: names must sort by time.
    let next = (0..100)
        .rev()
        .find(|i| name(*i).exists())
        .map_or(0, |i| i + 1);
    if next == 100 {
        return Err(input("too many log snapshots in one second"));
    }
    let dir = name(next);
    let mut budget = SNAP_TOTAL_BYTES;
    let mut copy = |f: &LogFile| {
        let keep = f.size.min(SNAP_FILE_BYTES).min(budget);
        if keep == 0 && f.size > 0 {
            return Ok(());
        }
        budget -= keep;
        let to = dir.join(&f.rel);
        let parent = to.parent().unwrap_or(&dir);
        fs::create_dir_all(parent).map_err(io(parent))?;
        let mut from = File::open(&f.path).map_err(io(&f.path))?;
        from.seek(SeekFrom::Start(f.size - keep))
            .map_err(io(&f.path))?;
        let mut out = File::create(&to).map_err(io(&to))?;
        std::io::copy(&mut from.take(keep), &mut out).map_err(io(&to))?;
        // The copy keeps the original's time, so the next snapshot compares against it.
        let out = File::options().write(true).open(&to);
        out.and_then(|o| o.set_modified(f.modified))
            .map_err(io(&to))
    };
    if let Err(e) = now.iter().try_for_each(&mut copy) {
        let _ = fs::remove_dir_all(&dir);
        return Err(e);
    }
    for old in all.iter().skip(KEEP - 1) {
        fs::remove_dir_all(&old.dir).map_err(io(&old.dir))?;
    }
    Ok(Some(dir))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn stamps_are_utc_civil_times() {
        let t = |s| stamp(UNIX_EPOCH + Duration::from_secs(s));
        assert_eq!(t(0), "19700101-000000");
        assert_eq!(t(951_782_400), "20000229-000000");
        assert_eq!(t(1_798_200_000 + 3_723), "20261225-130203");
        let s = Session {
            dir: PathBuf::from("logs/20261225-130323-02"),
            files: Vec::new(),
        };
        assert_eq!(s.when(), "2026-12-25 13:03:23 UTC");
    }
}
