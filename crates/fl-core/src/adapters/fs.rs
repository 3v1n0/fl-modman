//! Filesystem edge: TOML/JSON files, atomic writes, hardlink-or-copy placement, symlinks on
//! Unix, moves, the sorted no-symlink walk and file hashing. `std::fs` already is the
//! cross-platform layer, so this is plain functions, not a port.

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde::de::DeserializeOwned;
use sha2::{Digest, Sha256};

use crate::error::{Error, Result, io};

pub fn read_toml<T: DeserializeOwned>(path: &Path) -> Result<T> {
    let text = fs::read_to_string(path).map_err(io(path))?;
    toml::from_str(&text).map_err(|source| Error::Toml {
        path: path.into(),
        source,
    })
}

pub fn write_toml<T: Serialize>(path: &Path, v: &T) -> Result<()> {
    write_atomic(path, toml::to_string(v).expect("serializes").as_bytes())
}

/// The JSON file at `path`; `None` if it does not exist.
pub fn read_json<T: DeserializeOwned>(path: &Path) -> Result<Option<T>> {
    match fs::read(path) {
        Ok(b) => serde_json::from_slice(&b)
            .map(Some)
            .map_err(|source| Error::Json {
                path: path.into(),
                source,
            }),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(io(path)(e)),
    }
}

/// Creates `dst`'s folder and returns the temp path that is renamed over `dst`: files are never
/// written in place (the LAB instance shares hardlinked files with the stable install).
fn tmp(dst: &Path) -> Result<PathBuf> {
    let dir = dst.parent().expect("file path");
    fs::create_dir_all(dir).map_err(io(dir))?;
    Ok(tmp_path(dst))
}

/// The path `dst`'s temp file has while it is written (see [`write_atomic`], [`place`]).
pub fn tmp_path(dst: &Path) -> PathBuf {
    let mut s = dst.as_os_str().to_owned();
    s.push(".flmm-tmp");
    s.into()
}

/// Renames the temp file `t` over `dst`; on failure (a folder in the way, a locked file) the temp
/// file is removed, so nothing is left behind.
fn commit(t: &Path, dst: &Path) -> Result<()> {
    fs::rename(t, dst).map_err(|e| {
        let _ = fs::remove_file(t);
        io(dst)(e)
    })
}

pub fn write_atomic(dst: &Path, bytes: &[u8]) -> Result<()> {
    let t = tmp(dst)?;
    fs::write(&t, bytes).map_err(io(dst))?;
    commit(&t, dst)
}

/// Hardlinks (if `link` and on one filesystem) or copies `src` to `dst`; never a symlink.
pub fn place(src: &Path, dst: &Path, link: bool) -> Result<()> {
    let t = tmp(dst)?;
    let _ = fs::remove_file(&t);
    if !(link && fs::hard_link(src, &t).is_ok()) {
        fs::copy(src, &t).map_err(io(src))?;
    }
    commit(&t, dst)
}

/// Symlinks `src` to `dst` atomically on Unix, replacing an existing file or link.
#[cfg(unix)]
pub fn symlink_file(src: &Path, dst: &Path) -> Result<()> {
    let t = tmp(dst)?;
    let _ = fs::remove_file(&t);
    std::os::unix::fs::symlink(src, &t).map_err(io(dst))?;
    commit(&t, dst)
}

/// Creates the directory symlink `dst` → `src` on Unix; `dst` must not exist.
#[cfg(unix)]
pub fn symlink_dir(src: &Path, dst: &Path) -> Result<()> {
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent).map_err(io(parent))?;
    }
    std::os::unix::fs::symlink(src, dst).map_err(io(dst))
}

/// Moves `src` to `dst` with a rename, falling back to copy and delete across filesystems. The
/// parent folder of `dst` must exist.
pub fn move_file(src: &Path, dst: &Path) -> Result<()> {
    match fs::rename(src, dst) {
        Ok(()) => Ok(()),
        Err(_) => {
            fs::copy(src, dst).map_err(io(src))?;
            fs::remove_file(src).map_err(io(src))
        }
    }
}

/// Deletes `p` without following symlinks: a symlink itself (never its target), else the file
/// or the folder tree. A missing `p` is not an error.
pub fn remove_path(p: &Path) -> Result<()> {
    let r = match fs::symlink_metadata(p) {
        Ok(m) if m.is_dir() => fs::remove_dir_all(p).or_else(|_| remove_deep(p)),
        Ok(_) => fs::remove_file(p),
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => Err(e),
    };
    r.map_err(io(p))
}

/// Removes a folder tree by path, for one nested deeper than the open files allowed at once.
fn remove_deep(root: &Path) -> io::Result<()> {
    let (mut open, mut dirs) = (vec![root.to_path_buf()], Vec::new());
    while let Some(dir) = open.pop() {
        let entries: Vec<_> = fs::read_dir(&dir)?.collect::<io::Result<_>>()?;
        for path in entries.iter().map(fs::DirEntry::path) {
            match fs::symlink_metadata(&path)?.is_dir() {
                true => open.push(path),
                false => fs::remove_file(&path)?,
            }
        }
        dirs.push(dir);
    }
    dirs.iter().rev().try_for_each(fs::remove_dir)
}

/// `fs::canonicalize` without the `\\?\` prefix Windows adds to a drive path: a verbatim path
/// takes no `/` separators, and every relative path here is joined with `/`.
pub fn canonical(p: &Path) -> io::Result<PathBuf> {
    let c = fs::canonicalize(p)?;
    let s = c.to_string_lossy();
    Ok(match s.strip_prefix(r"\\?\") {
        Some(rest) if rest.as_bytes().get(1) == Some(&b':') => PathBuf::from(rest),
        _ => c,
    })
}

/// (device, inode) of `p`, from metadata read without following symlinks (`m`): two paths with
/// the same id are hardlinks to one file.
#[cfg(unix)]
pub fn file_id(_p: &Path, m: &fs::Metadata) -> (u64, u64) {
    use std::os::unix::fs::MetadataExt;
    (m.dev(), m.ino())
}

/// (volume serial, file index) of `p`, the Windows (device, inode); `p` is opened without
/// following a reparse point. A path that cannot be opened gets (0, 0) and matches nothing real.
#[cfg(windows)]
pub fn file_id(p: &Path, _m: &fs::Metadata) -> (u64, u64) {
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
        FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, GetFileInformationByHandle,
    };
    let file = fs::OpenOptions::new()
        .access_mode(0)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(p);
    let Ok(file) = file else { return (0, 0) };
    // SAFETY: a zeroed BY_HANDLE_FILE_INFORMATION is valid; the handle lives as long as `file`.
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return (0, 0);
    }
    let index = (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow);
    (u64::from(info.dwVolumeSerialNumber), index)
}

/// Visits every regular file under `root/rel` in sorted order without following symlinks.
/// Non-regular entries (symlinks, devices) are recorded in `skipped`. The metadata comes from
/// the listing (`DirEntry::metadata`): on Windows no file is opened, so Defender scans none.
pub fn walk_files(
    root: &Path,
    rel: &str,
    visit: &mut dyn FnMut(&str, &Path, &fs::Metadata) -> Result<()>,
    skipped: &mut Vec<String>,
) -> Result<()> {
    // A stack of open folders, not recursion: an archive may nest thousands of folders.
    let list = |rel: String| -> Result<(String, std::vec::IntoIter<fs::DirEntry>)> {
        let dir = root.join(&rel);
        let entries = fs::read_dir(&dir).map_err(io(&dir))?;
        let mut entries: Vec<_> = entries.collect::<io::Result<_>>().map_err(io(&dir))?;
        entries.sort_by_key(|e| e.file_name());
        Ok((rel, entries.into_iter()))
    };
    let mut open = vec![list(rel.to_string())?];
    while let Some((rel, entries)) = open.last_mut() {
        let Some(entry) = entries.next() else {
            open.pop();
            continue;
        };
        let name = entry.file_name();
        let name = name.to_str().ok_or_else(|| {
            Error::Input(format!(
                "non-UTF-8 file name in {}",
                root.join(&*rel).display()
            ))
        })?;
        let child = crate::paths::join(rel, name);
        let path = entry.path();
        // Not followed, and on Windows read from the listing without opening the file.
        let meta = entry.metadata().map_err(io(&path))?;
        if meta.is_dir() {
            open.push(list(child)?);
        } else if meta.is_file() {
            visit(&child, &path, &meta)?;
        } else {
            skipped.push(child);
        }
    }
    Ok(())
}

/// Nanoseconds since the Unix epoch of `m`'s mtime; 0 if unknown.
pub fn mtime_ns(m: &fs::Metadata) -> u64 {
    let since = m
        .modified()
        .map(|t| t.duration_since(std::time::UNIX_EPOCH));
    since.map_or(0, |d| d.map_or(0, |d| d.as_nanos() as u64))
}

/// (size, mtime in ns) of the regular file `p`; `None` when `p` is missing or not a regular
/// file. On Unix a final symlink is followed because apply places links to mod payloads; on
/// Windows it is not followed. Unlike [`walk_files`], which takes the directory listing, this
/// stats the file itself: on Windows that handles long paths and never returns a stale
/// directory entry of a hardlinked file. A plan that sees a different stat than init only
/// hashes the file.
pub fn file_stat(p: &Path) -> io::Result<Option<(u64, u64)>> {
    use io::ErrorKind::{NotADirectory, NotFound};
    #[cfg(unix)]
    let meta = fs::metadata(p);
    #[cfg(not(unix))]
    let meta = p.symlink_metadata();
    match meta {
        Ok(m) if m.is_file() => Ok(Some((m.len(), mtime_ns(&m)))),
        Ok(_) => Ok(None),
        Err(e) if matches!(e.kind(), NotFound | NotADirectory) => Ok(None),
        Err(e) => Err(e),
    }
}

/// Hashes a file with BLAKE3, streaming. Returns `(hex, size)`.
pub fn b3_file(path: &Path) -> Result<(String, u64)> {
    let mut file = File::open(path).map_err(io(path))?;
    let mut hasher = blake3::Hasher::new();
    let size = io::copy(&mut file, &mut hasher).map_err(io(path))?;
    Ok((hasher.finalize().to_hex().to_string(), size))
}

pub fn sha256_file(path: &Path) -> Result<String> {
    let mut file = File::open(path).map_err(io(path))?;
    let (mut hasher, mut buf) = (Sha256::new(), vec![0u8; 1 << 16]);
    loop {
        match file.read(&mut buf).map_err(io(path))? {
            0 => break,
            n => hasher.update(&buf[..n]),
        }
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}
