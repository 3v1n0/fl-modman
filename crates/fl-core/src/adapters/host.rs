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
        let res = unpack(src, to).and_then(|()| check_extracted(to));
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
    Failed(String),
}

/// RAR (1.5 to 7) in process with `rars`: no 7-Zip or unrar needed. Members stay inside `to`;
/// links are only kept when their target is inside it, and the post-extract check refuses any.
pub(crate) fn unpack_rar(src: &Path, to: &Path) -> RarOutcome {
    let opts = rars::ExtractDirOptions::default();
    match rars::ArchiveReader::read_path(src).and_then(|a| a.extract_to_dir(to, &opts)) {
        Ok(_) => RarOutcome::Done,
        Err(e) if e.kind() == rars::ErrorKind::PasswordRequired => RarOutcome::Password,
        Err(e) => RarOutcome::Failed(e.to_string()),
    }
}

/// No tool opens an encrypted archive without the password, so none is tried.
const PASSWORD: &str =
    "the archive has a password: extract it with 7-Zip or WinRAR, then add the folder";

/// zip, 7z and rar in process; a rar `rars` cannot read, and anything else, with the first of `7z`, `7zz`, `unrar`, `bsdtar`
/// (on Windows also 7-Zip's default install path and the system `tar`, which is bsdtar) that
/// succeeds. 7-Zip skips symlink entries (`-snl-`).
fn unpack(src: &Path, to: &Path) -> Result<()> {
    let fail = |e: String| input(format!("{}: {e}", src.display()));
    let mut errors = Vec::new();
    match ext(&src.to_string_lossy()).as_str() {
        "zip" => {
            let file = fs::File::open(src).map_err(io(src))?;
            let zip = zip::ZipArchive::new(file).and_then(|mut z| z.extract(to));
            return zip.map_err(|e| fail(e.to_string()));
        }
        "7z" => {
            use sevenz_rust2::Error as E;
            return sevenz_rust2::decompress_file(src, to).map_err(|e| match e {
                // Built without AES: an encrypted 7z (data or headers) names its AES coder.
                E::UnsupportedCompressionMethod(m) if m == "AES256_SHA256" => fail(PASSWORD.into()),
                E::PasswordRequired | E::MaybeBadPassword(_) => fail(PASSWORD.into()),
                e => fail(e.to_string()),
            });
        }
        "rar" => match unpack_rar(src, to) {
            RarOutcome::Done => return Ok(()),
            RarOutcome::Password => return Err(fail(PASSWORD.into())),
            // A RAR rars cannot read yet: the system's tools below get a try.
            RarOutcome::Failed(e) => errors.push(format!("rars: {e}")),
        },
        _ => {}
    }
    let tools: &[&[&str]] = &[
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
        &["unrar", "x", "-y", "-o+", "-p-", "--", "@S", "@D/"],
        &["bsdtar", "-xf", "@S", "-C", "@D"],
        #[cfg(windows)]
        &["tar", "-xf", "@S", "-C", "@D"],
    ];
    let (s, d) = (src.to_string_lossy(), to.to_string_lossy());
    for tool in tools {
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
        errors.push("no extractor: install 7-Zip with RAR support (7z), unrar or bsdtar".into());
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
            unpack_rar(&d.join("a.rar"), &out),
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
            unpack_rar(&d.join("a.rar"), &d.join("out")),
            RarOutcome::Password
        ));
        fs::remove_dir_all(&d).unwrap();
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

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
