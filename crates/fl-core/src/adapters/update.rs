//! The update channel's edge: GitHub through the system `curl` (Windows 10+ ships `curl.exe`),
//! the checksum, and the swap of the installed files with a way back. Nothing is sent but the
//! requests to GitHub.

use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::process::Stdio;

use crate::error::{Result, input, io};
use crate::release::{self, Asset, PAGE, Release, allowed};

/// This build's version.
pub const CURRENT: &str = env!("CARGO_PKG_VERSION");
/// The CLI and the GUI of a Windows install, side by side in one folder.
pub const CLI_EXE: &str = "fl-modman.exe";
pub const GUI_EXE: &str = "fl-modman-gui.exe";
pub const EXES: [&str; 2] = [CLI_EXE, GUI_EXE];
/// Time limits, in seconds, of the `.sha256` download and of the package download.
pub const SUMS_SECS: u64 = 60;
pub const PACKAGE_SECS: u64 = 1800;
/// The end of every download's temp file name: `<asset>.<pid>.flmm-update`.
const DOWNLOAD_EXT: &str = ".flmm-update";
/// The end of an exe's temp name while it is taken out of the zip: `<exe>.flmm-new`.
const NEW_EXT: &str = ".flmm-new";

/// GitHub's latest published release, within `max_secs`.
pub fn latest(max_secs: u64) -> Result<Release> {
    Release::parse(&get(
        &format!("{}releases/latest", release::API),
        None,
        max_secs,
    )?)
}

/// Fetches an allowed `url` into `out`, or into memory when `out` is `None`.
fn get(url: &str, out: Option<File>, max_secs: u64) -> Result<Vec<u8>> {
    match allowed(url) {
        true => curl(url, out, max_secs),
        false => Err(input(format!("refusing to fetch {url}"))),
    }
}

/// `curl -fsSL` without the user's `.curlrc`, https only (also after redirects), with a time
/// limit; a connection that stalls (under 1 KiB/s for 30 s) fails too. curl writes to its
/// standard output, which is `out` when given: curl never gets a file path, so a path it could
/// not spell (an old Windows curl without Unicode) or a link planted at it cannot matter.
/// curl's own message goes to stderr; the player sees a plain one.
fn curl(url: &str, out: Option<File>, max_secs: u64) -> Result<Vec<u8>> {
    let mut c = super::host::command(if cfg!(windows) { "curl.exe" } else { "curl" });
    // `-q` only works as the first argument.
    c.args([
        "-q",
        "-fsSL",
        "--proto",
        "=https",
        "--proto-redir",
        "=https",
    ]);
    c.args([
        "--connect-timeout",
        "15",
        "--speed-limit",
        "1024",
        "--speed-time",
        "30",
    ]);
    c.arg("--max-time").arg(max_secs.to_string());
    if let Some(out) = out {
        c.stdout(Stdio::from(out));
    }
    c.arg(url).stdin(Stdio::null());
    let offline = || input("Couldn't reach GitHub (no internet?). Try again later.");
    let o = c.output().map_err(|e| match e.kind() {
        io::ErrorKind::NotFound => input(format!(
            "curl is missing. Install it, or download the new version from {PAGE}."
        )),
        _ => {
            eprintln!("update: could not run curl: {e}");
            offline()
        }
    })?;
    match o.status.success() {
        true => Ok(o.stdout),
        false => {
            let why = String::from_utf8_lossy(&o.stderr);
            eprintln!("update: {url}: {}", why.trim());
            // curl's exit code 23: it could not write what it received.
            match o.status.code() {
                Some(23) => Err(input(
                    "fl-modman couldn't save the download (is the disk full?). Nothing was \
                     changed.",
                )),
                _ => Err(offline()),
            }
        }
    }
}

/// How this program is installed, and so how an update replaces it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Install {
    /// Windows: the folder holding [`EXES`].
    Folder(PathBuf),
    /// Linux: the AppImage file (`$APPIMAGE`).
    AppImage(PathBuf),
}

impl Install {
    /// The running install; refused for a build from source (on Linux anything but the
    /// AppImage, as the only Linux package is the AppImage).
    pub fn current() -> Result<Self> {
        let exe = std::env::current_exe().map_err(|e| input(format!("own path: {e}")))?;
        if cfg!(windows) && !kept_its_name(&exe) {
            // The update replaces fl-modman.exe and fl-modman-gui.exe: a renamed copy would
            // stay as it is and ask to update at every start.
            let name = exe.file_name().unwrap_or_default().to_string_lossy();
            return Err(input(format!(
                "This copy is named {name}, so it can't update itself: name it {CLI_EXE} or \
                 {GUI_EXE} again, or download the new version from {PAGE}."
            )));
        }
        let found = match cfg!(windows) {
            true => exe
                .parent()
                .filter(|d| !cargo_build_dir(d))
                .map(|d| Install::Folder(d.into())),
            false => appimage(
                std::env::var_os("APPIMAGE"),
                std::env::var_os("APPDIR"),
                &exe,
            )
            .map(Install::AppImage),
        };
        found.ok_or_else(|| {
            input(format!(
                "This copy was built from source and can't update itself. Download the new \
                 version from {PAGE}."
            ))
        })
    }

    /// The GUI to start once the update is in.
    pub fn gui(&self) -> PathBuf {
        match self {
            Install::Folder(d) => d.join(GUI_EXE),
            Install::AppImage(p) => p.clone(),
        }
    }

    /// The folder the install lives in, where downloads go so the final rename stays on one drive.
    fn dir(&self) -> &Path {
        match self {
            Install::Folder(d) => d,
            Install::AppImage(p) => p.parent().unwrap_or(Path::new(".")),
        }
    }
}

/// `$APPIMAGE`, but only when this program runs from the AppImage's mount (`$APPDIR`): both are
/// set by the AppImage runtime, and a variable left over in the environment of another build
/// must not make it overwrite that file.
fn appimage(appimage: Option<OsString>, appdir: Option<OsString>, exe: &Path) -> Option<PathBuf> {
    let appdir = PathBuf::from(appdir?);
    let mounted =
        exe.starts_with(&appdir) || fs::canonicalize(&appdir).is_ok_and(|d| exe.starts_with(d));
    mounted.then(|| appimage.map(PathBuf::from)).flatten()
}

/// `exe` is still named as one of [`EXES`] (any case).
fn kept_its_name(exe: &Path) -> bool {
    let name = exe.file_name().unwrap_or_default().to_string_lossy();
    EXES.iter().any(|n| name.eq_ignore_ascii_case(n))
}

/// `…/target/release` or `…/target/debug`: where cargo puts a build from source.
fn cargo_build_dir(dir: &Path) -> bool {
    let name = |p: Option<&Path>| p.and_then(Path::file_name).map(|n| n.to_ascii_lowercase());
    matches!(name(Some(dir)), Some(n) if n == "release" || n == "debug")
        && name(dir.parent()).is_some_and(|n| n == "target")
}

/// Downloads `pkg` next to `to`, checks it against the release's `sum` file and swaps it in.
/// The download is removed whatever happens; a failure leaves the install as it was.
pub fn install(pkg: &Asset, sum: &Asset, to: &Install) -> Result<()> {
    let sums = get(&sum.url, None, SUMS_SECS)?;
    let expected = release::sha256_in(&String::from_utf8_lossy(&sums), &pkg.name)?;
    let (dl, file) = new_download(to.dir(), &pkg.name)?;
    let r = get(&pkg.url, Some(file), PACKAGE_SECS).and_then(|_| {
        verify(&dl, &expected)?;
        match to {
            Install::Folder(dir) => replace_exes(dir, &dl),
            Install::AppImage(file) => replace_file(&dl, file),
        }
    });
    let _ = fs::remove_file(&dl);
    r
}

/// Creates and opens `<name>.<pid>.flmm-update` in `dir`: a new file, never an existing one or
/// a link (a leftover of the same name is removed first: the entry itself, not what a link
/// points to). Created before curl runs so a folder fl-modman cannot write to is said plainly.
fn new_download(dir: &Path, name: &str) -> Result<(PathBuf, File)> {
    let dl = dir.join(format!("{name}.{}{DOWNLOAD_EXT}", std::process::id()));
    let create = || OpenOptions::new().write(true).create_new(true).open(&dl);
    let file = create().or_else(|e| match e.kind() {
        io::ErrorKind::AlreadyExists => fs::remove_file(&dl).and_then(|()| create()),
        _ => Err(e),
    });
    match file {
        Ok(f) => Ok((dl, f)),
        Err(e) => Err(input(format!(
            "fl-modman can't write to {} ({e}). Move it to a folder you own, or download the \
             new version from {PAGE}.",
            dir.display()
        ))),
    }
}

/// Checks that `file`'s SHA-256 is `expected` (both hashes go to stderr when not); the caller
/// deletes a bad download.
pub fn verify(file: &Path, expected: &str) -> Result<()> {
    let got = crate::adapters::fs::sha256_file(file)?;
    if got == expected {
        return Ok(());
    }
    eprintln!(
        "update: {} has sha256 {got}, the release says {expected}",
        file.display()
    );
    Err(input(
        "The download was damaged or incomplete, so it was deleted. Nothing was changed. Try \
         again.",
    ))
}

/// Makes `new` executable and renames it over `target` (same folder, so atomic).
pub fn replace_file(new: &Path, target: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(new, fs::Permissions::from_mode(0o755)).map_err(io(new))?;
    }
    fs::rename(new, target).map_err(io(target))
}

/// `<exe>.old`: where the replaced exe waits until the next start deletes it.
fn old_path(dst: &Path) -> PathBuf {
    let mut s = dst.as_os_str().to_owned();
    s.push(".old");
    s.into()
}

/// Puts the [`EXES`] of the release zip `zip` into `dir` through [`swap`].
pub fn replace_exes(dir: &Path, zip: &Path) -> Result<()> {
    let pairs: Vec<(PathBuf, PathBuf)> = EXES
        .iter()
        .map(|n| (dir.join(format!("{n}{NEW_EXT}")), dir.join(n)))
        .collect();
    let r = extract_exes(zip, &pairs).and_then(|()| swap(&pairs));
    pairs.iter().for_each(|(new, _)| drop(fs::remove_file(new)));
    r
}

/// Writes each exe of `zip` (found by file name, at any depth) to its pair's temp path.
fn extract_exes(zip: &Path, pairs: &[(PathBuf, PathBuf)]) -> Result<()> {
    let bad = |e: zip::result::ZipError| input(format!("{}: {e}", zip.display()));
    let mut z = zip::ZipArchive::new(File::open(zip).map_err(io(zip))?).map_err(bad)?;
    for (new, dst) in pairs {
        let name = dst.file_name().unwrap_or_default().to_string_lossy();
        let index = (0..z.len()).find(|&i| {
            z.by_index(i).is_ok_and(|f| {
                let base =
                    |n: std::borrow::Cow<str>| n.rsplit(['/', '\\']).next() == Some(name.as_ref());
                f.is_file() && f.name().is_ok_and(base)
            })
        });
        let index = index.ok_or_else(|| input(format!("the release zip has no {name}")))?;
        let mut entry = z.by_index(index).map_err(bad)?;
        let mut out = File::create(new).map_err(io(new))?;
        io::copy(&mut entry, &mut out).map_err(io(new))?;
    }
    Ok(())
}

/// Moves each `(new, dst)`'s `new` to `dst`, keeping the old `dst` as `<dst>.old` (Windows can
/// rename a running exe, not overwrite it). On any failure, the files already swapped are put
/// back, so the install is never half old and half new.
pub fn swap(pairs: &[(PathBuf, PathBuf)]) -> Result<()> {
    // A leftover from an earlier update that cannot go (still running) stops it before any change.
    // One whose exe is missing is the only copy left: it stays.
    for (_, dst) in pairs.iter().filter(|(_, dst)| dst.exists()) {
        let old = old_path(dst);
        match fs::remove_file(&old) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(io(&old)(e)),
            _ => {}
        }
    }
    let (mut done, mut failed) = (Vec::new(), None);
    for (new, dst) in pairs {
        let had = fs::symlink_metadata(dst).is_ok();
        if had && let Err(e) = fs::rename(dst, old_path(dst)) {
            failed = Some(io(dst)(e));
            break;
        }
        if let Err(e) = fs::rename(new, dst) {
            if had {
                let _ = fs::rename(old_path(dst), dst);
            }
            failed = Some(io(dst)(e));
            break;
        }
        done.push((dst, had));
    }
    let Some(e) = failed else {
        return Ok(());
    };
    let mut stuck = Vec::new();
    for (dst, had) in done.into_iter().rev() {
        let _ = fs::remove_file(dst);
        if had && fs::rename(old_path(dst), dst).is_err() {
            stuck.push(dst);
        }
    }
    let Some((first, rest)) = stuck.split_first() else {
        return Err(e);
    };
    let name = |p: &Path| {
        p.file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    };
    let (dir, first) = (first.parent().unwrap_or(Path::new(".")), name(first));
    let others: Vec<String> = rest.iter().map(|p| name(p)).collect();
    let also = match others.is_empty() {
        true => String::new(),
        false => format!(" (and the same for {})", others.join(", ")),
    };
    Err(input(format!(
        "{e}. The update failed and the old version could not be put back: in {}, rename \
         {first}.old back to {first}{also}.",
        dir.display()
    )))
}

/// Tidies what an update left beside this program at the next start: each `<exe>.old` is
/// deleted (Windows frees a running exe only once it exits) or, when its exe is missing (the
/// update stopped half-way), renamed back; and stale downloads (`*.flmm-update`) are deleted.
pub fn remove_leftovers() {
    match Install::current() {
        Ok(Install::Folder(dir)) => {
            restore_or_remove_old(&dir);
            remove_downloads(&dir);
        }
        Ok(to @ Install::AppImage(_)) => remove_downloads(to.dir()),
        Err(_) => {}
    }
}

fn restore_or_remove_old(dir: &Path) {
    for n in EXES {
        let (exe, old) = (dir.join(n), old_path(&dir.join(n)));
        let _ = match exe.exists() {
            true => fs::remove_file(&old),
            false => fs::rename(&old, &exe),
        };
    }
}

/// Every `fl-modman-*.flmm-update` (a download) and `fl-modman*.flmm-new` (an exe taken out of
/// the zip) in `dir`, whichever process left it.
fn remove_downloads(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let download = name.starts_with("fl-modman-") && name.ends_with(DOWNLOAD_EXT);
        let unpacked = EXES.iter().any(|n| name == format!("{n}{NEW_EXT}"));
        if download || unpacked {
            let _ = fs::remove_file(e.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("fl-update-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn read(p: &Path) -> String {
        fs::read_to_string(p).unwrap()
    }

    /// A zip like the release's: the exes, LICENSE and README at the top.
    fn release_zip(path: &Path, files: &[(&str, &str)]) {
        let mut z = zip::ZipWriter::new(File::create(path).unwrap());
        for (name, body) in files {
            z.start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            z.write_all(body.as_bytes()).unwrap();
        }
        z.finish().unwrap();
    }

    #[test]
    fn a_download_must_match_its_checksum() {
        let d = scratch("sha");
        let f = d.join("pkg");
        fs::write(&f, "abc").unwrap();
        let abc = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        verify(&f, abc).unwrap();
        let err = verify(&f, &"0".repeat(64)).unwrap_err().to_string();
        assert!(err.contains("damaged or incomplete"), "{err}");
        assert!(
            f.exists(),
            "verify only checks: install deletes the download"
        );
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn the_windows_swap_keeps_the_old_exes_beside_the_new_ones() {
        let d = scratch("swap");
        fs::write(d.join("fl-modman.exe"), "old cli").unwrap();
        fs::write(d.join("fl-modman-gui.exe"), "old gui").unwrap();
        // A leftover of an earlier update goes first.
        fs::write(d.join("fl-modman.exe.old"), "older cli").unwrap();
        let zip = d.join("u.zip");
        let files = [
            ("fl-modman-gui.exe", "new gui"),
            ("fl-modman.exe", "new cli"),
            ("LICENSE", "MIT"),
        ];
        release_zip(&zip, &files);
        replace_exes(&d, &zip).unwrap();
        assert_eq!(read(&d.join("fl-modman.exe")), "new cli");
        assert_eq!(read(&d.join("fl-modman-gui.exe")), "new gui");
        assert_eq!(read(&d.join("fl-modman.exe.old")), "old cli");
        assert_eq!(read(&d.join("fl-modman-gui.exe.old")), "old gui");
        assert!(!d.join("LICENSE").exists(), "only the exes are taken");
        assert!(!d.join("fl-modman.exe.flmm-new").exists());
        // The next start deletes the old ones.
        restore_or_remove_old(&d);
        assert!(!d.join("fl-modman.exe.old").exists());
        assert!(!d.join("fl-modman-gui.exe.old").exists());
        assert_eq!(read(&d.join("fl-modman.exe")), "new cli");
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_failed_swap_puts_the_old_exes_back() {
        let d = scratch("rollback");
        fs::write(d.join("a.exe"), "old a").unwrap();
        fs::write(d.join("b.exe"), "old b").unwrap();
        fs::write(d.join("a.exe.new"), "new a").unwrap();
        // b's new file is missing: moving it in fails after a was swapped.
        let pairs = [
            (d.join("a.exe.new"), d.join("a.exe")),
            (d.join("b.exe.new"), d.join("b.exe")),
        ];
        assert!(swap(&pairs).is_err());
        assert_eq!(read(&d.join("a.exe")), "old a");
        assert_eq!(read(&d.join("b.exe")), "old b");
        assert!(!d.join("a.exe.old").exists() && !d.join("b.exe.old").exists());
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_zip_without_both_exes_changes_nothing() {
        let d = scratch("partial");
        fs::write(d.join("fl-modman.exe"), "old cli").unwrap();
        fs::write(d.join("fl-modman-gui.exe"), "old gui").unwrap();
        let zip = d.join("u.zip");
        release_zip(&zip, &[("fl-modman.exe", "new cli")]);
        let err = replace_exes(&d, &zip).unwrap_err().to_string();
        assert!(err.contains("no fl-modman-gui.exe"), "{err}");
        assert_eq!(read(&d.join("fl-modman.exe")), "old cli");
        assert_eq!(read(&d.join("fl-modman-gui.exe")), "old gui");
        let left: Vec<_> = fs::read_dir(&d)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(left.len(), 3, "no temp file left: {left:?}");
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn the_appimage_is_replaced_by_an_executable_file() {
        let d = scratch("appimage");
        let (app, new) = (d.join("fl-modman.AppImage"), d.join("x.flmm-update"));
        fs::write(&app, "old").unwrap();
        fs::write(&new, "new").unwrap();
        replace_file(&new, &app).unwrap();
        assert_eq!(read(&app), "new");
        assert!(!new.exists());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&app).unwrap().permissions().mode() & 0o111,
                0o111
            );
        }
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn only_release_urls_are_fetched() {
        let err = get("file:///etc/hostname", None, 5)
            .unwrap_err()
            .to_string();
        assert!(err.contains("refusing"), "{err}");
    }

    #[test]
    fn a_start_after_a_half_done_swap_puts_the_missing_exe_back() {
        let d = scratch("halfdone");
        // The swap stopped after renaming the GUI away: only its `.old` is left.
        fs::write(d.join("fl-modman.exe"), "cli").unwrap();
        fs::write(d.join("fl-modman.exe.old"), "older cli").unwrap();
        fs::write(d.join("fl-modman-gui.exe.old"), "old gui").unwrap();
        restore_or_remove_old(&d);
        assert_eq!(read(&d.join("fl-modman.exe")), "cli");
        assert!(!d.join("fl-modman.exe.old").exists());
        assert_eq!(read(&d.join("fl-modman-gui.exe")), "old gui");
        assert!(!d.join("fl-modman-gui.exe.old").exists());
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_start_deletes_stale_downloads_of_any_process() {
        let d = scratch("stale");
        let stale = [
            "fl-modman-0.5.0-windows-x86_64.zip.123.flmm-update",
            "fl-modman-0.5.0-x86_64.AppImage.9.flmm-update",
        ];
        for n in stale {
            fs::write(d.join(n), "partial").unwrap();
        }
        fs::write(d.join("fl-modman-gui.exe.flmm-new"), "half unpacked").unwrap();
        fs::write(d.join("notes.flmm-update"), "not ours").unwrap();
        fs::write(d.join("notes.flmm-new"), "not ours").unwrap();
        fs::write(d.join("fl-modman.exe"), "cli").unwrap();
        remove_downloads(&d);
        assert!(stale.iter().all(|n| !d.join(n).exists()));
        assert!(!d.join("fl-modman-gui.exe.flmm-new").exists());
        let kept = ["notes.flmm-update", "notes.flmm-new", "fl-modman.exe"];
        assert!(kept.iter().all(|n| d.join(n).exists()));
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_download_is_a_new_file_and_a_leftover_is_replaced_not_followed() {
        let d = scratch("newdl");
        let (dl, mut f) = new_download(&d, "pkg").unwrap();
        assert!(dl.ends_with(format!("pkg.{}.flmm-update", std::process::id())));
        f.write_all(b"partial").unwrap();
        drop(f);
        // A leftover of the same name: removed, and the download starts empty.
        let (again, f) = new_download(&d, "pkg").unwrap();
        assert_eq!(again, dl);
        assert_eq!(f.metadata().unwrap().len(), 0);
        drop(f);
        // A link planted there: the link goes, what it points to is not written.
        #[cfg(unix)]
        {
            fs::remove_file(&dl).unwrap();
            fs::write(d.join("victim"), "keep me").unwrap();
            std::os::unix::fs::symlink(d.join("victim"), &dl).unwrap();
            let (_, mut f) = new_download(&d, "pkg").unwrap();
            f.write_all(b"download").unwrap();
            assert_eq!(read(&d.join("victim")), "keep me");
            assert!(!fs::symlink_metadata(&dl).unwrap().file_type().is_symlink());
        }
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_renamed_exe_is_not_an_install_that_updates_itself() {
        assert!(kept_its_name(Path::new("C:/Games/fl-modman-gui.exe")));
        assert!(kept_its_name(Path::new("C:/Games/FL-Modman.EXE")));
        assert!(!kept_its_name(Path::new("C:/Games/modman.exe")));
        assert!(!kept_its_name(Path::new("C:/Games/fl-modman-gui (1).exe")));
    }

    #[test]
    fn appimage_only_when_running_from_its_mount() {
        let os = |s: &str| Some(OsString::from(s));
        let exe = Path::new("/tmp/.mount_flmXYZ/usr/bin/fl-modman-gui");
        assert_eq!(
            appimage(
                os("/home/p/fl-modman.AppImage"),
                os("/tmp/.mount_flmXYZ"),
                exe
            ),
            Some(PathBuf::from("/home/p/fl-modman.AppImage"))
        );
        // A variable left in the environment of a build from source.
        let built = Path::new("/home/p/src/target/release/fl-modman-gui");
        assert_eq!(
            appimage(
                os("/home/p/fl-modman.AppImage"),
                os("/tmp/.mount_flmXYZ"),
                built
            ),
            None
        );
        assert_eq!(appimage(os("/home/p/fl-modman.AppImage"), None, exe), None);
        assert_eq!(appimage(None, os("/tmp/.mount_flmXYZ"), exe), None);
    }

    #[test]
    fn a_cargo_build_folder_is_a_source_build() {
        let root = PathBuf::from("C:").join("src").join("fl-modman");
        assert!(cargo_build_dir(&root.join("target").join("release")));
        assert!(cargo_build_dir(&root.join("target").join("debug")));
        assert!(!cargo_build_dir(
            &PathBuf::from("C:").join("Games").join("fl-modman")
        ));
        assert!(!cargo_build_dir(&root.join("release")));
    }
}
