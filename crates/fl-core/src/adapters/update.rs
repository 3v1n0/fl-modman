//! The update channel's edge: GitHub through the system `curl` (Windows 10+ ships `curl.exe`),
//! the checksum, and the swap of the installed files with a way back. Nothing is sent but the
//! requests to GitHub.

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::process::Stdio;

use crate::error::{Result, input, io};
use crate::release::{self, Asset, PAGE, Release, allowed};

/// This build's version.
pub const CURRENT: &str = env!("CARGO_PKG_VERSION");
/// The files a Windows install is made of, side by side in one folder.
pub const EXES: [&str; 2] = ["fl-modman.exe", "fl-modman-gui.exe"];

/// GitHub's latest published release, within `max_secs`.
pub fn latest(max_secs: u64) -> Result<Release> {
    Release::parse(&get(
        &format!("{}releases/latest", release::API),
        None,
        max_secs,
    )?)
}

/// Fetches an allowed `url` into `out`, or into memory when `out` is `None`.
fn get(url: &str, out: Option<&Path>, max_secs: u64) -> Result<Vec<u8>> {
    match allowed(url) {
        true => curl(url, out, max_secs),
        false => Err(input(format!("refusing to fetch {url}"))),
    }
}

/// `curl -fsSL` with a time limit; redirects stay on https.
fn curl(url: &str, out: Option<&Path>, max_secs: u64) -> Result<Vec<u8>> {
    let mut c = super::host::command(if cfg!(windows) { "curl.exe" } else { "curl" });
    c.args(["-fsSL", "--proto", "=https,file", "--proto-redir", "=https"]);
    c.arg("--max-time").arg(max_secs.to_string());
    if let Some(out) = out {
        c.arg("-o").arg(out);
    }
    c.arg(url).stdin(Stdio::null());
    let o = c.output().map_err(|e| match e.kind() {
        io::ErrorKind::NotFound => input(
            "curl was not found: fl-modman uses it to reach GitHub (Windows 10 and later and \
             most Linux systems have it); install curl, or download the new version from \
             https://github.com/NoRoboto/fl-modman/releases/latest",
        ),
        _ => input(format!("could not run curl: {e}")),
    })?;
    match o.status.success() {
        true => Ok(o.stdout),
        false => {
            let why = String::from_utf8_lossy(&o.stderr);
            Err(input(format!("could not download {url}: {}", why.trim())))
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
    /// The running install; refused for a Linux build that is not the AppImage, as the only
    /// Linux package is the AppImage and it would not replace a `fl-modman` binary in place.
    pub fn current() -> Result<Self> {
        if cfg!(windows) {
            let exe = std::env::current_exe().map_err(|e| input(format!("own path: {e}")))?;
            let dir = exe
                .parent()
                .ok_or_else(|| input("own path has no folder"))?;
            return Ok(Install::Folder(dir.into()));
        }
        match std::env::var_os("APPIMAGE") {
            Some(p) => Ok(Install::AppImage(p.into())),
            None => Err(input(format!(
                "this fl-modman is not the AppImage (a build from source?), so it cannot update \
                 itself: rebuild it from the new source, or download the AppImage from {PAGE}"
            ))),
        }
    }

    /// The GUI to start once the update is in.
    pub fn gui(&self) -> PathBuf {
        match self {
            Install::Folder(d) => d.join(EXES[1]),
            Install::AppImage(p) => p.clone(),
        }
    }

    /// The download's temp file, next to the install so the final rename stays on one drive.
    fn download_path(&self, pkg: &Asset) -> PathBuf {
        let dir = match self {
            Install::Folder(d) => d.as_path(),
            Install::AppImage(p) => p.parent().unwrap_or(Path::new(".")),
        };
        dir.join(format!("{}.flmm-update", pkg.name))
    }
}

/// Downloads `pkg` next to `to`, checks it against the release's `sum` file and swaps it in.
/// Every temp file is removed whatever happens; a failure leaves the install as it was.
pub fn install(pkg: &Asset, sum: &Asset, to: &Install) -> Result<()> {
    let sums = get(&sum.url, None, 60)?;
    let expected = release::sha256_in(&String::from_utf8_lossy(&sums), &pkg.name)?;
    let dl = to.download_path(pkg);
    // Created first so a folder fl-modman cannot write to is said plainly, not as a curl error.
    File::create(&dl).map_err(|e| {
        input(format!(
            "cannot write in {}: {e}; download the new version from {PAGE}",
            dl.parent().unwrap_or(&dl).display()
        ))
    })?;
    let r = get(&pkg.url, Some(&dl), 1800).and_then(|_| {
        verify(&dl, &expected)?;
        match to {
            Install::Folder(dir) => replace_exes(dir, &dl),
            Install::AppImage(file) => replace_file(&dl, file),
        }
    });
    let _ = fs::remove_file(&dl);
    r
}

/// Refuses (and deletes) a download whose SHA-256 is not `expected`.
pub fn verify(file: &Path, expected: &str) -> Result<()> {
    let got = crate::adapters::fs::sha256_file(file)?;
    if got == expected {
        return Ok(());
    }
    let _ = fs::remove_file(file);
    Err(input(format!(
        "the download does not match the release's checksum (sha256 {got}, expected \
         {expected}); it was deleted and nothing was changed"
    )))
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
        .map(|n| (dir.join(format!("{n}.flmm-new")), dir.join(n)))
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
    for (_, dst) in pairs {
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
            stuck.push(old_path(dst).display().to_string());
        }
    }
    match stuck.is_empty() {
        true => Err(e),
        false => Err(input(format!(
            "{e}; the old version could not be put back: rename {} by hand (drop `.old`)",
            stuck.join(", ")
        ))),
    }
}

/// Deletes the `<exe>.old` files an update left beside this program (Windows frees a running
/// exe only once it exits, so they go at the next start). Elsewhere it does nothing.
pub fn remove_leftovers() {
    if let (true, Ok(Install::Folder(dir))) = (cfg!(windows), Install::current()) {
        remove_old_in(&dir);
    }
}

fn remove_old_in(dir: &Path) {
    for n in EXES {
        let _ = fs::remove_file(old_path(&dir.join(n)));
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
        assert!(f.exists(), "a match keeps the download");
        let err = verify(&f, &"0".repeat(64)).unwrap_err().to_string();
        assert!(err.contains("does not match"), "{err}");
        assert!(!f.exists(), "a mismatch deletes the download");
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
        remove_old_in(&d);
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

    /// curl itself, on a local file (never the network); skipped where curl is missing.
    #[cfg(unix)]
    #[test]
    fn curl_fetches_to_memory_and_to_a_file() {
        if super::super::host::command("curl")
            .arg("--version")
            .output()
            .is_err()
        {
            return;
        }
        let d = scratch("curl");
        fs::write(d.join("src"), "payload").unwrap();
        let url = format!("file://{}", d.join("src").display());
        assert_eq!(curl(&url, None, 5).unwrap(), b"payload");
        curl(&url, Some(&d.join("dst")), 5).unwrap();
        assert_eq!(read(&d.join("dst")), "payload");
        let missing = format!("file://{}", d.join("nope").display());
        assert!(curl(&missing, None, 5).is_err());
        fs::remove_dir_all(&d).unwrap();
    }
}
