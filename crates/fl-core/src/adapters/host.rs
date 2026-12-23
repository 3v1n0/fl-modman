//! The host OS: the running game (`/proc` on Linux, `tasklist` on Windows) and in-process zip,
//! 7z and rar extraction (no system tool is ever run on an archive).

use std::fs;
use std::path::Path;
use std::process::Command;

use crate::error::{Result, input, io};
use crate::paths::ext;
use crate::ports::Host;

pub struct Native;

impl Host for Native {
    #[cfg(not(windows))]
    /// A process is the game if its name, or the file name of its argv[0] (Wine sets it to the
    /// Windows path), is the exe. Tools that only mention the exe in arguments do not count.
    fn game_running(&self, exe: &str) -> bool {
        let mut procs = fs::read_dir("/proc").into_iter().flatten().flatten();
        procs.any(|p| {
            let comm = fs::read_to_string(p.path().join("comm")).unwrap_or_default();
            let cmd = fs::read(p.path().join("cmdline")).unwrap_or_default();
            let argv0 = String::from_utf8_lossy(cmd.split(|b| *b == 0).next().unwrap_or_default());
            let name = argv0.rsplit(['/', '\\']).next().unwrap_or_default();
            comm.trim().eq_ignore_ascii_case(exe) || name.eq_ignore_ascii_case(exe)
        })
    }

    #[cfg(windows)]
    /// A process is the game if `tasklist` lists one with the exe as its image name.
    fn game_running(&self, exe: &str) -> bool {
        let filter = format!("IMAGENAME eq {exe}");
        let out = command("tasklist")
            .args(["/FI", &filter, "/FO", "CSV", "/NH"])
            .output();
        let quoted = format!("\"{}\"", exe.to_lowercase());
        out.is_ok_and(|o| {
            String::from_utf8_lossy(&o.stdout)
                .to_lowercase()
                .contains(&quoted)
        })
    }

    /// Extracts into a fresh `to` and rejects links and outside paths (docs/engine.md, "Import").
    fn extract(&self, src: &Path, to: &Path) -> Result<()> {
        super::fs::remove_path(to)?;
        fs::create_dir_all(to).map_err(io(to))?;
        let res = unpack(src, to, Limits::MOD)
            .and_then(|used| check_extracted(to).map(|()| used))
            .and_then(|used| unpack_inner(to, Limits::MOD, used));
        if res.is_err() {
            let _ = fs::remove_dir_all(to);
        }
        res
    }
}

/// A command that opens no console window on Windows (the GUI is not a console program).
pub(crate) fn command(program: impl AsRef<std::ffi::OsStr>) -> Command {
    #[allow(unused_mut)]
    let mut c = Command::new(program);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut c, 0x0800_0000); // CREATE_NO_WINDOW
    c
}

pub(crate) enum RarOutcome {
    Done,
    /// The archive is encrypted: no tool will open it without the password.
    Password,
    /// Over the limits.
    Refused(String),
    /// Not a RAR `rars` can read.
    Failed,
}

/// RAR (1.5 to 7) in process with `rars`: no 7-Zip or unrar needed. Members stay inside `to`;
/// links are only kept when their target is inside it, and the post-extract check refuses any.
/// rars counts the bytes it writes against `limits.bytes`.
pub(crate) fn unpack_rar(src: &Path, to: &Path, limits: Limits) -> RarOutcome {
    let read = rars::ArchiveReadOptions::new().with_max_total_output_bytes(limits.bytes);
    let opts = rars::ExtractDirOptions::new().with_read_options(read);
    let classify = |e: rars::Error| match e.limit_detail() {
        Some(d) if d.kind == rars::LimitKind::TotalOutput => RarOutcome::Refused(limits.too_big()),
        _ if e.kind() == rars::ErrorKind::PasswordRequired => RarOutcome::Password,
        _ => RarOutcome::Failed,
    };
    let archive = match rars::ArchiveReader::read_path(src) {
        Ok(a) => a,
        Err(e) => return classify(e),
    };
    if let Err(e) = limits.check(archive.member_refs().count() as u64, 0) {
        return RarOutcome::Refused(e);
    }
    match archive.extract_to_dir(to, &opts) {
        Ok(_) => RarOutcome::Done,
        Err(e) => classify(e),
    }
}

/// The most one archive may unpack to: generous for real mods (the biggest seen is an 8.7 GiB
/// graphics pack with about 15,000 files), so only a decompression bomb meets it.
pub(crate) const MAX_ARCHIVE_BYTES: u64 = 64 << 30;
pub(crate) const MAX_ARCHIVE_ENTRIES: u64 = 200_000;

/// What one extraction may write: unpacked bytes and entries.
#[derive(Clone, Copy)]
pub(crate) struct Limits {
    pub bytes: u64,
    pub entries: u64,
}

impl Limits {
    pub(crate) const MOD: Limits = Limits {
        bytes: MAX_ARCHIVE_BYTES,
        entries: MAX_ARCHIVE_ENTRIES,
    };

    /// Refuses more entries, or more unpacked bytes, than the limits allow.
    fn check(self, entries: u64, bytes: u64) -> std::result::Result<(), String> {
        if entries > self.entries {
            return Err(format!(
                "the archive has more than {} entries, the most one mod may have; refused",
                self.entries
            ));
        }
        if bytes > self.bytes {
            return Err(self.too_big());
        }
        Ok(())
    }

    fn too_big(self) -> String {
        format!(
            "the archive unpacks to more than {} bytes, the most one mod may take; refused",
            self.bytes
        )
    }
}

/// Counts the bytes read through it into `used` and fails once they pass the byte limit.
struct Budget<'a> {
    inner: &'a mut dyn std::io::Read,
    used: &'a mut u64,
    limits: Limits,
}

impl std::io::Read for Budget<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.inner.read(buf)?;
        *self.used = self.used.saturating_add(n as u64);
        self.limits
            .check(0, *self.used)
            .map_err(std::io::Error::other)?;
        Ok(n)
    }
}

/// No tool opens an encrypted archive without the password, so none is tried.
const PASSWORD: &str =
    "the archive has a password: extract it with 7-Zip or WinRAR, then add the folder";

/// What any archive the in-process extractors cannot open gets: no system tool is run, since
/// none of them would be held to the limits.
fn unopenable(src: &Path) -> crate::error::Error {
    let name = src.file_name().unwrap_or(src.as_os_str()).to_string_lossy();
    let name = crate::workspace::import::printable(&name);
    input(format!(
        "could not open {name}: extract it with 7-Zip or WinRAR and add the folder"
    ))
}

/// zip, 7z and rar in process, held to `limits`; returns the entries and bytes it wrote.
fn unpack(src: &Path, to: &Path, limits: Limits) -> Result<(u64, u64)> {
    let shown = crate::workspace::import::printable(&src.display().to_string());
    let fail = |e: String| input(format!("{shown}: {e}"));
    match ext(&src.to_string_lossy()).as_str() {
        "zip" => {
            let file = fs::File::open(src).map_err(io(src))?;
            let mut zip = zip::ZipArchive::new(file).map_err(|_| unopenable(src))?;
            // The reader stops each entry at the size the central directory declares, so the
            // declared sizes bound what is written.
            let mut declared = 0u64;
            for i in 0..zip.len() {
                let size = zip
                    .by_index_data(i)
                    .map_err(|e| fail(e.to_string()))?
                    .size();
                declared = declared.saturating_add(size);
            }
            let entries = zip.len() as u64;
            limits.check(entries, declared).map_err(fail)?;
            zip.extract(to).map_err(|e| fail(e.to_string()))?;
            Ok((entries, declared))
        }
        "7z" => {
            use sevenz_rust2::Error as E;
            let (mut entries, mut used) = (0u64, 0u64);
            let unpacked = sevenz_rust2::decompress_file_with_extract_fn(src, to, |e, r, dest| {
                entries += 1;
                // The declared size refuses early; the counted bytes hold if it lies.
                limits
                    .check(entries, used.saturating_add(e.size()))
                    .map_err(|m| E::Other(m.into()))?;
                let mut r = Budget {
                    inner: r,
                    used: &mut used,
                    limits,
                };
                sevenz_rust2::default_entry_extract_fn(e, &mut r, dest)
            });
            let unpacked = unpacked.map(|()| (entries, used));
            unpacked.map_err(|e| match e {
                // Built without AES: an encrypted 7z (data or headers) names its AES coder.
                E::UnsupportedCompressionMethod(m) if m == "AES256_SHA256" => fail(PASSWORD.into()),
                E::PasswordRequired | E::MaybeBadPassword(_) => fail(PASSWORD.into()),
                // Nothing extracted yet: the archive itself could not be read.
                _ if entries == 0 => unopenable(src),
                e => fail(e.to_string()),
            })
        }
        "rar" => match unpack_rar(src, to, limits) {
            RarOutcome::Done => tree_size(to),
            RarOutcome::Password => Err(fail(PASSWORD.into())),
            RarOutcome::Refused(e) => Err(fail(e)),
            RarOutcome::Failed => Err(unopenable(src)),
        },
        _ => Err(unopenable(src)),
    }
}

/// The most archives one archive may hold and still have them opened.
const MAX_INNER: usize = 500;

/// The entries (files and folders) and the bytes of the tree at `root`.
fn tree_size(root: &Path) -> Result<(u64, u64)> {
    let (mut entries, mut bytes, mut open) = (0u64, 0u64, vec![root.to_path_buf()]);
    while let Some(dir) = open.pop() {
        for e in fs::read_dir(&dir).map_err(io(&dir))? {
            let path = e.map_err(io(&dir))?.path();
            let m = fs::symlink_metadata(&path).map_err(io(&path))?;
            entries += 1;
            match m.is_dir() {
                true => open.push(path),
                false => bytes = bytes.saturating_add(m.len()),
            }
        }
    }
    Ok((entries, bytes))
}

/// Opens the archives of a tree holding only archives (docs/engine.md, "Archives in archives").
fn unpack_inner(root: &Path, limits: Limits, used: (u64, u64)) -> Result<()> {
    let (mut inner, mut other, mut metadata) = (Vec::new(), false, Vec::new());
    let mut sort = |rel: &str, p: &Path, _: &fs::Metadata| {
        let mac = rel.starts_with("__MACOSX/")
            || rel.rsplit('/').next().is_some_and(|n| n.starts_with("._"));
        match ext(rel).as_str() {
            _ if mac => metadata.push(p.to_path_buf()),
            "zip" | "7z" | "rar" => inner.push(p.to_path_buf()),
            e if crate::kinds::JUNK.contains(&e) || ["gif", "webp", "docx"].contains(&e) => {}
            _ => other = true,
        }
        Ok(())
    };
    super::fs::walk_files(root, "", &mut sort, &mut Vec::new())?;
    if other || inner.is_empty() {
        return Ok(());
    }
    if inner.len() > MAX_INNER {
        let n = inner.len();
        return Err(input(format!(
            "the archive holds {n} archives, more than {MAX_INNER}; refused"
        )));
    }
    // macOS metadata beside the archives would count as content left out.
    for file in metadata {
        fs::remove_file(&file).map_err(io(&file))?;
    }
    // Each inner archive is charged what it wrote, also what it wrote twice.
    let (mut entries, mut bytes) = used;
    for file in inner {
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        let name = crate::workspace::import::printable(&name);
        let to = file.with_extension("");
        let taken = |_| input(format!("{name}: a folder of that name is beside it"));
        fs::create_dir(&to).map_err(taken)?;
        let left = Limits {
            bytes: limits.bytes.saturating_sub(bytes),
            entries: limits.entries.saturating_sub(entries),
        };
        let (n, b) = unpack(&file, &to, left)?;
        check_extracted(&to)?;
        (entries, bytes) = (entries.saturating_add(n), bytes.saturating_add(b));
        fs::remove_file(&file).map_err(io(&file))?;
    }
    Ok(())
}

/// Rejects a tree that holds a symlink or an entry whose canonical path is outside `root`.
fn check_extracted(root: &Path) -> Result<()> {
    let base = root.canonicalize().map_err(io(root))?;
    let mut dirs = vec![root.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        for e in fs::read_dir(&dir).map_err(io(&dir))? {
            let p = e.map_err(io(&dir))?.path();
            let m = fs::symlink_metadata(&p).map_err(io(&p))?;
            let inside = || p.canonicalize().is_ok_and(|c| c.starts_with(&base));
            if m.file_type().is_symlink() || !inside() {
                let rel = p.strip_prefix(root).unwrap_or(&p).display().to_string();
                return Err(input(format!(
                    "archive entry {rel} is a link or points outside the archive; refused"
                )));
            }
            if m.is_dir() {
                dirs.push(p);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod rar_tests {
    use super::*;

    fn rar(path: &Path, password: Option<&str>) {
        let mut b = rars::Builder::new(rars::ArchiveVersion::Rar50)
            .password(password.map(|p| p.as_bytes().to_vec()));
        b.add_bytes(b"Mod/common/c.dds".to_vec(), b"c".to_vec(), None, None)
            .unwrap();
        b.write_to_path(path, None).unwrap();
    }

    fn scratch(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("fl-rar-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn rar_unpacks_without_system_tools() {
        let d = scratch("plain");
        rar(&d.join("a.rar"), None);
        let out = d.join("out");
        assert!(matches!(
            unpack_rar(&d.join("a.rar"), &out, Limits::MOD),
            RarOutcome::Done
        ));
        assert_eq!(
            fs::read_to_string(out.join("Mod/common/c.dds")).unwrap(),
            "c"
        );
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_password_is_reported_not_retried() {
        let d = scratch("pw");
        rar(&d.join("a.rar"), Some("secret"));
        assert!(matches!(
            unpack_rar(&d.join("a.rar"), &d.join("out"), Limits::MOD),
            RarOutcome::Password
        ));
        fs::remove_dir_all(&d).unwrap();
    }
}

#[cfg(test)]
mod limit_tests {
    use super::*;
    use std::io::Write;

    const FILES: [&str; 3] = ["Mod/a.dds", "Mod/b.dds", "Mod/c.dds"];

    pub(super) fn scratch(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("fl-limit-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    /// Three files of 100 bytes each, as zip, 7z and rar.
    pub(super) fn archives(d: &Path) -> Vec<std::path::PathBuf> {
        let body = [b'x'; 100];
        let zip_path = d.join("m.zip");
        let mut z = zip::ZipWriter::new(fs::File::create(&zip_path).unwrap());
        for f in FILES {
            z.start_file(f, zip::write::SimpleFileOptions::default())
                .unwrap();
            z.write_all(&body).unwrap();
        }
        z.finish().unwrap();
        let src = d.join("7z-in");
        for f in FILES {
            fs::create_dir_all(src.join(f).parent().unwrap()).unwrap();
            fs::write(src.join(f), body).unwrap();
        }
        let seven = d.join("m.7z");
        sevenz_rust2::compress_to_path(&src, &seven).unwrap();
        let rar_path = d.join("m.rar");
        let mut b = rars::Builder::new(rars::ArchiveVersion::Rar50);
        for f in FILES {
            b.add_bytes(f.as_bytes().to_vec(), body.to_vec(), None, None)
                .unwrap();
        }
        b.write_to_path(&rar_path, None).unwrap();
        vec![zip_path, seven, rar_path]
    }

    #[test]
    fn an_archive_over_the_byte_or_entry_limit_is_refused() {
        let d = scratch("all");
        for a in archives(&d) {
            let out = d.join("out");
            let roomy = Limits {
                bytes: 1000,
                entries: 10,
            };
            unpack(&a, &out, roomy).unwrap();
            assert_eq!(fs::read(out.join("Mod/c.dds")).unwrap().len(), 100);
            let _ = fs::remove_dir_all(&out);
            let few_bytes = Limits {
                bytes: 250,
                ..roomy
            };
            let err = unpack(&a, &out, few_bytes).unwrap_err().to_string();
            assert!(
                err.contains("more than 250 bytes"),
                "{}: {err}",
                a.display()
            );
            assert!(!err.contains("rars:"), "no fallback after a refusal: {err}");
            let _ = fs::remove_dir_all(&out);
            let few_entries = Limits {
                entries: 2,
                ..roomy
            };
            let err = unpack(&a, &out, few_entries).unwrap_err().to_string();
            assert!(
                err.contains("more than 2 entries"),
                "{}: {err}",
                a.display()
            );
            let _ = fs::remove_dir_all(&out);
        }
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn the_budget_counts_bytes_read_whatever_was_declared() {
        let mut src: &[u8] = &[0; 300];
        let mut used = 0;
        let limits = Limits {
            bytes: 250,
            entries: 1,
        };
        let mut r = Budget {
            inner: &mut src,
            used: &mut used,
            limits,
        };
        let err = std::io::copy(&mut r, &mut std::io::sink()).unwrap_err();
        assert!(err.to_string().contains("more than 250 bytes"), "{err}");
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn archives_inside_an_archive_share_its_limits() {
        let d = super::limit_tests::scratch("inner");
        let zip = super::limit_tests::archives(&d).remove(0);
        let tree = |name: &str| {
            let root = d.join(name);
            fs::create_dir_all(&root).unwrap();
            fs::copy(&zip, root.join("One.zip")).unwrap();
            fs::copy(&zip, root.join("Two.zip")).unwrap();
            root
        };
        let packed = 2 * fs::metadata(&zip).unwrap().len();
        // Both fit: each is opened into a folder of its name and removed.
        let roomy = Limits {
            bytes: packed + 600,
            entries: 8,
        };
        let root = tree("fits");
        unpack_inner(&root, roomy, (2, packed)).unwrap();
        assert_eq!(fs::read(root.join("Two/Mod/c.dds")).unwrap().len(), 100);
        assert!(!root.join("One.zip").exists());
        // The second no longer fits in what the first left.
        let tight = Limits {
            bytes: packed + 400,
            ..roomy
        };
        let err = unpack_inner(&tree("bytes"), tight, (2, packed))
            .unwrap_err()
            .to_string();
        assert!(err.contains("unpacks to more than"), "{err}");
        let few = Limits {
            entries: 6,
            ..roomy
        };
        let err = unpack_inner(&tree("entries"), few, (2, packed))
            .unwrap_err()
            .to_string();
        assert!(err.contains("entries"), "{err}");
        // A mod file beside them: nothing is opened.
        let mixed = tree("mixed");
        fs::write(mixed.join("a.dds"), "x").unwrap();
        unpack_inner(&mixed, roomy, (3, packed)).unwrap();
        assert!(mixed.join("One.zip").exists() && !mixed.join("One").exists());
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn the_post_extract_check_rejects_links_and_accepts_plain_trees() {
        let root = std::env::temp_dir().join(format!("fl-check-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("a")).unwrap();
        fs::write(root.join("a/b.txt"), "x").unwrap();
        check_extracted(&root).unwrap();
        std::os::unix::fs::symlink("../..", root.join("a/up")).unwrap();
        let err = check_extracted(&root).unwrap_err().to_string();
        assert!(err.contains("a/up"), "{err}");
        fs::remove_dir_all(&root).unwrap();
    }
}
