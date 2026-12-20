//! The host OS: the running game (`/proc` on Linux, `tasklist` on Windows), in-process zip/7z and
//! the system's rar tools.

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

    /// Extracts into a fresh `to`, then rejects the result (and deletes it) if it holds a
    /// symlink or an entry that resolves outside `to`, before anything else reads it.
    fn extract(&self, src: &Path, to: &Path) -> Result<()> {
        let _ = fs::remove_dir_all(to);
        fs::create_dir_all(to).map_err(io(to))?;
        let res = unpack(src, to, Limits::MOD).and_then(|()| check_extracted(to));
        if res.is_err() {
            let _ = fs::remove_dir_all(to);
        }
        res
    }
}

/// A command that opens no console window on Windows (the GUI is not a console program).
fn command(program: &str) -> Command {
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
    /// Over the limits: no other tool gets a try.
    Refused(String),
    Failed(String),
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
        _ => RarOutcome::Failed(e.to_string()),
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

/// The system's extractors, in the order they are tried. No unrar: it has no switch to skip
/// symlink entries, and before 6.12 it writes through them outside the target.
const TOOLS: &[&[&str]] = &[
    &["7z", "x", "-y", "-snl-", "-p-", "-o@D", "--", "@S"],
    &["7zz", "x", "-y", "-snl-", "-p-", "-o@D", "--", "@S"],
    #[cfg(windows)]
    &[
        r"C:\Program Files\7-Zip\7z.exe",
        "x",
        "-y",
        "-snl-",
        "-p-",
        "-o@D",
        "--",
        "@S",
    ],
    &["bsdtar", "-xf", "@S", "-C", "@D"],
    #[cfg(windows)]
    &["tar", "-xf", "@S", "-C", "@D"],
];

/// zip, 7z and rar in process; a rar `rars` cannot read, and anything else, with the first of `7z`, `7zz`, `bsdtar`
/// (on Windows also 7-Zip's default install path and the system `tar`, which is bsdtar) that
/// succeeds. 7-Zip skips symlink entries (`-snl-`).
fn unpack(src: &Path, to: &Path, limits: Limits) -> Result<()> {
    let fail = |e: String| input(format!("{}: {e}", src.display()));
    let mut errors = Vec::new();
    match ext(&src.to_string_lossy()).as_str() {
        "zip" => {
            let file = fs::File::open(src).map_err(io(src))?;
            let mut zip = zip::ZipArchive::new(file).map_err(|e| fail(e.to_string()))?;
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
            limits.check(zip.len() as u64, declared).map_err(fail)?;
            return zip.extract(to).map_err(|e| fail(e.to_string()));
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
            return unpacked.map_err(|e| match e {
                // Built without AES: an encrypted 7z (data or headers) names its AES coder.
                E::UnsupportedCompressionMethod(m) if m == "AES256_SHA256" => fail(PASSWORD.into()),
                E::PasswordRequired | E::MaybeBadPassword(_) => fail(PASSWORD.into()),
                e => fail(e.to_string()),
            });
        }
        "rar" => match unpack_rar(src, to, limits) {
            RarOutcome::Done => return Ok(()),
            RarOutcome::Password => return Err(fail(PASSWORD.into())),
            RarOutcome::Refused(e) => return Err(fail(e)),
            // A RAR rars cannot read yet: the system's tools below get a try.
            RarOutcome::Failed(e) => errors.push(format!("rars: {e}")),
        },
        _ => {}
    }
    let (s, d) = (src.to_string_lossy(), to.to_string_lossy());
    for tool in TOOLS {
        let _ = fs::remove_dir_all(to);
        fs::create_dir_all(to).map_err(io(to))?;
        // One pass, so a path that contains "@D" is never substituted twice.
        let args = tool[1..].iter().map(|a| {
            let mut out = String::new();
            let mut rest = *a;
            while let Some(i) = rest.find('@') {
                out.push_str(&rest[..i]);
                let (sub, n) = match &rest[i..].get(..2) {
                    Some("@S") => (s.as_ref(), 2),
                    Some("@D") => (d.as_ref(), 2),
                    _ => ("@", 1),
                };
                out.push_str(sub);
                rest = &rest[i + n..];
            }
            out + rest
        });
        // No tool may sit waiting for a password on a stdin nobody types into.
        let run = command(tool[0])
            .args(args)
            .stdin(std::process::Stdio::null())
            .output();
        match run {
            Ok(o) if o.status.success() => return Ok(()),
            Ok(o) => errors.push(format!(
                "{}: {}",
                tool[0],
                String::from_utf8_lossy(&o.stderr).trim()
            )),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => errors.push(format!("{}: {e}", tool[0])),
        }
    }
    if errors.is_empty() {
        errors.push("no extractor: install 7-Zip with RAR support (7z) or bsdtar".into());
    }
    Err(fail(errors.join("; ")))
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

    fn scratch(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("fl-limit-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    /// Three files of 100 bytes each, as zip, 7z and rar.
    fn archives(d: &Path) -> Vec<std::path::PathBuf> {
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
    fn unrar_is_not_a_fallback() {
        // unrar has no switch to skip links, and before 6.12 it writes through them.
        assert!(TOOLS.iter().all(|t| t[0] != "unrar"));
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
