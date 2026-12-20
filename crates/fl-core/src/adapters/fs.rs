//! Filesystem edge: TOML/JSON files, atomic writes, hardlink-or-copy placement, the sorted
//! no-symlink walk and file hashing. `std::fs` already is the cross-platform layer, so this is
//! plain functions, not a port.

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
    let mut s = dst.as_os_str().to_owned();
    s.push(".flmm-tmp");
    Ok(s.into())
}

pub fn write_atomic(dst: &Path, bytes: &[u8]) -> Result<()> {
    let t = tmp(dst)?;
    fs::write(&t, bytes)
        .and_then(|()| fs::rename(&t, dst))
        .map_err(io(dst))
}

/// Hardlinks (if `link` and on one filesystem) or copies `src` to `dst`; never a symlink.
pub fn place(src: &Path, dst: &Path, link: bool) -> Result<()> {
    let t = tmp(dst)?;
    let _ = fs::remove_file(&t);
    if !(link && fs::hard_link(src, &t).is_ok()) {
        fs::copy(src, &t).map_err(io(src))?;
    }
    fs::rename(&t, dst).map_err(io(dst))
}

/// Deletes `p` without following symlinks: a symlink itself (never its target), else the file
/// or the folder tree. A missing `p` is not an error.
pub fn remove_path(p: &Path) -> Result<()> {
    let r = match fs::symlink_metadata(p) {
        Ok(m) if m.is_dir() => fs::remove_dir_all(p),
        Ok(_) => fs::remove_file(p),
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => Err(e),
    };
    r.map_err(io(p))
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
    let dir = root.join(rel);
    let mut entries: Vec<_> = fs::read_dir(&dir)
        .map_err(io(&dir))?
        .collect::<io::Result<_>>()
        .map_err(io(&dir))?;
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let name = entry.file_name();
        let name = name
            .to_str()
            .ok_or_else(|| Error::Input(format!("non-UTF-8 file name in {}", dir.display())))?;
        let child = crate::paths::join(rel, name);
        let path = entry.path();
        // Not followed, and on Windows read from the listing without opening the file.
        let meta = entry.metadata().map_err(io(&path))?;
        if meta.is_dir() {
            walk_files(root, &child, visit, skipped)?;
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

/// (size, mtime in ns) of the regular file `p`, without following symlinks; `None` when `p` is
/// missing or not a regular file. It reads the same data as [`walk_files`]: an `lstat` on Unix.
#[cfg(not(windows))]
pub fn file_stat(p: &Path) -> io::Result<Option<(u64, u64)>> {
    use io::ErrorKind::{NotADirectory, NotFound};
    match p.symlink_metadata() {
        Ok(m) if m.is_file() => Ok(Some((m.len(), mtime_ns(&m)))),
        Ok(_) => Ok(None),
        Err(e) if matches!(e.kind(), NotFound | NotADirectory) => Ok(None),
        Err(e) => Err(e),
    }
}

/// (size, mtime in ns) of the regular file `p`, without following reparse points; `None` when
/// `p` is missing or not a regular file. On Windows it reads the directory entry
/// (`FindFirstFileW`), the data `read_dir` gives [`walk_files`], without opening the file: init
/// and the plans then agree to the 100 ns, and Defender scans nothing.
#[cfg(windows)]
pub fn file_stat(p: &Path) -> io::Result<Option<(u64, u64)>> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::{
        ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, INVALID_HANDLE_VALUE,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FindClose, FindFirstFileW,
        WIN32_FIND_DATAW,
    };
    let wide: Vec<u16> = p.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: a zeroed WIN32_FIND_DATAW is valid; `wide` is NUL-terminated.
    let mut d: WIN32_FIND_DATAW = unsafe { std::mem::zeroed() };
    let h = unsafe { FindFirstFileW(wide.as_ptr(), &mut d) };
    if h == INVALID_HANDLE_VALUE {
        let e = io::Error::last_os_error();
        let gone = [ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND].map(|c| c as i32);
        return if e.raw_os_error().is_some_and(|c| gone.contains(&c)) {
            Ok(None)
        } else {
            Err(e)
        };
    }
    // SAFETY: `h` is a valid find handle.
    unsafe { FindClose(h) };
    // As std's FileType: a name-surrogate reparse point is a link, else the directory bit.
    let link =
        d.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 && d.dwReserved0 & 0x2000_0000 != 0;
    if link || d.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0 {
        return Ok(None);
    }
    let size = (u64::from(d.nFileSizeHigh) << 32) | u64::from(d.nFileSizeLow);
    let t = &d.ftLastWriteTime;
    let ft = (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
    // FILETIME counts 100 ns from 1601, as std's SystemTime does on Windows.
    let mtime = ft
        .checked_sub(116_444_736_000_000_000)
        .map_or(0, |t| t * 100);
    Ok(Some((size, mtime)))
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
