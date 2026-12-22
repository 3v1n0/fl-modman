//! The update channel's edge: GitHub through the system `curl`, the checksum and the file swap.

use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, SystemTime};

use crate::error::{Error, Result, input, io};
use crate::release::{self, Download, PAGE, Release, allowed, parse_version};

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
/// The end of a replaced exe's name; not `.old`, which a player's own backup may have.
const OLD_EXT: &str = ".flmm-old";
/// A temp file written to within this time may belong to an update that is still running.
const STALE: Duration = Duration::from_secs(300);
/// A download's age limit: Windows may only date a file once its writer closes it.
const STALE_DOWNLOAD: Duration = Duration::from_secs(PACKAGE_SECS + 300);
const POLL: Duration = Duration::from_millis(100);

pub const CANCELLED: &str = "Update cancelled. Nothing was changed.";
const GENERAL: &str = "Couldn't get the update from GitHub. Nothing was changed. Check the \
                       connection and try again later.";
const DISK_FULL: &str = "fl-modman couldn't save the download (is the disk full?). Free some \
                         space and try again. Nothing was changed.";
const BUSY: &str = "An update of this folder is still running (or stopped a moment ago). Try \
                    again in a few minutes.";
const STILL_RUNNING: &str =
    "Another fl-modman is still running the old version. Close it and try again.";

/// The player's message for a curl that ended with exit `code` (`None`: it did not run).
pub fn curl_message(code: Option<i32>) -> &'static str {
    match code {
        // `-f`: HTTP 400 or above; on GitHub's API almost always the rate limit.
        Some(22) => {
            "GitHub refused the request (too many from this network?). Try again in an hour. \
             Nothing was changed."
        }
        // Over the time limit, or under 1 KiB/s for 30 s.
        Some(28) => "The connection is too slow. Nothing was changed.",
        Some(23) => DISK_FULL,
        _ => GENERAL,
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Fetch {
    NoCurl,
    /// curl's exit code; `None` when it could not be run or the URL was refused.
    Exit(Option<i32>),
    Cancelled,
}

impl From<Fetch> for Error {
    fn from(f: Fetch) -> Self {
        match f {
            Fetch::NoCurl => input(format!(
                "Download the new version from {PAGE} (this copy needs curl to update itself)."
            )),
            Fetch::Exit(code) => input(curl_message(code)),
            Fetch::Cancelled => input(CANCELLED),
        }
    }
}

/// Never set: for the fetches nobody can cancel.
static NEVER: AtomicBool = AtomicBool::new(false);

pub fn latest(max_secs: u64) -> Result<Release> {
    let url = format!("{}releases/latest", release::API);
    match get(&url, None, max_secs, &NEVER) {
        Ok(json) => parse(&json),
        Err(Fetch::NoCurl) => Err(Fetch::NoCurl.into()),
        // The API allows few requests an hour per network; the release page has no such limit.
        Err(api) => match latest_tag(max_secs) {
            Some(tag) => Ok(by_tag(&tag, max_secs)?),
            None => Err(api.into()),
        },
    }
}

/// The latest release's tag, read from where the release page redirects to.
fn latest_tag(max_secs: u64) -> Option<String> {
    let mut c = curl_base(max_secs);
    c.args(["-I", "--suppress-connect-headers"]).arg(PAGE);
    c.stdout(Stdio::piped());
    match run(&mut c, &NEVER) {
        Ok(Ran::Exit {
            code: Some(0),
            stdout,
            ..
        }) => {
            let headers = String::from_utf8_lossy(&stdout);
            release::tag_in_redirect(&headers).map(str::to_owned)
        }
        _ => None,
    }
}

/// The release tagged `tag` without the API: it has this platform's package when its `.sha256` is there.
fn by_tag(tag: &str, max_secs: u64) -> std::result::Result<Release, Fetch> {
    let version = tag.strip_prefix('v').unwrap_or(tag);
    let Some(name) = release::Platform::current().map(|p| p.asset_name(version)) else {
        return Ok(release::known(tag, &[]));
    };
    let sum = format!("{name}.sha256");
    let url = format!("{}{tag}/{sum}", release::DOWNLOADS);
    match get(&url, None, max_secs, &NEVER) {
        Ok(_) => Ok(release::known(tag, &[name, sum])),
        // GitHub refused the file (404 as a rule): the player is sent to the page.
        Err(Fetch::Exit(Some(22))) => Ok(release::known(tag, &[])),
        Err(e) => Err(e),
    }
}

/// The release tagged `tag` (`v0.5.0`), whatever its age or state, within `max_secs`.
pub fn tagged(tag: &str, max_secs: u64) -> Result<Release> {
    let url = release::tag_url(tag)?;
    let json = match get(&url, None, max_secs, &NEVER) {
        Ok(json) => json,
        Err(Fetch::NoCurl) => return Err(Fetch::NoCurl.into()),
        // Without the API: the tag is real when its `.sha256` is there.
        Err(_) => {
            let [a, b, c] = parse_version(tag).unwrap_or_default();
            let r = by_tag(&format!("v{a}.{b}.{c}"), max_secs)?;
            return match r.assets.is_empty() {
                false => Ok(r),
                true => Err(input(format!(
                    "GitHub has no release {tag} for this system (or it refused the request). \
                     Nothing was changed."
                ))),
            };
        }
    };
    let r = parse(&json)?;
    match parse_version(&r.tag_name) == parse_version(tag) {
        true => Ok(r),
        false => {
            eprintln!("update: asked for {tag}, GitHub answered {}", r.tag_name);
            Err(input(GENERAL))
        }
    }
}

/// The release in GitHub's answer; what the parser says goes to stderr, not to the player.
fn parse(json: &[u8]) -> Result<Release> {
    Release::parse(json).map_err(|e| {
        eprintln!("update: {e}");
        input(GENERAL)
    })
}

/// Fetches an allowed `url` into `out`, or into memory when `out` is `None`.
fn get(
    url: &str,
    out: Option<File>,
    max_secs: u64,
    cancel: &AtomicBool,
) -> std::result::Result<Vec<u8>, Fetch> {
    if cancel.load(Ordering::Relaxed) {
        return Err(Fetch::Cancelled);
    }
    if !allowed(url) {
        eprintln!("update: refusing to fetch {url}");
        return Err(Fetch::Exit(None));
    }
    let mut c = curl_command(url, max_secs);
    // curl never gets a file path: one it cannot spell, or a link planted at it, cannot matter.
    c.stdout(out.map_or_else(Stdio::piped, Stdio::from));
    match run(&mut c, cancel) {
        Ok(Ran::Exit {
            code: Some(0),
            stdout,
            ..
        }) => Ok(stdout),
        Ok(Ran::Exit { code, stderr, .. }) => {
            let why = String::from_utf8_lossy(&stderr);
            eprintln!("update: {url}: {}", why.trim());
            Err(Fetch::Exit(code))
        }
        Ok(Ran::Cancelled) => Err(Fetch::Cancelled),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Err(Fetch::NoCurl),
        Err(e) => {
            eprintln!("update: could not run curl: {e}");
            Err(Fetch::Exit(None))
        }
    }
}

/// curl for `url`, to its standard output (options: docs/engine.md, "Update").
fn curl_command(url: &str, max_secs: u64) -> Command {
    let mut c = curl_base(max_secs);
    c.args(["-fL", "--max-redirs", "5", "--proto-redir", "=https"]);
    c.args(["--speed-limit", "1024", "--speed-time", "30"]);
    c.arg(url);
    c
}

/// curl with what every request shares: no config file, no globbing, https only, the time limits.
fn curl_base(max_secs: u64) -> Command {
    let program = curl_program(cfg!(windows), std::env::var_os("SystemRoot"));
    let mut c = super::host::command(program);
    // `-q` only works as the first argument.
    c.args(["-q", "-g", "-sS", "--proto", "=https"]);
    c.args(["--connect-timeout", "15"]);
    c.arg("--max-time").arg(max_secs.to_string());
    c.stdin(Stdio::null());
    c
}

/// The curl to run: on Windows the shipped one by full path (a bare name finds one beside us).
fn curl_program(windows: bool, system_root: Option<OsString>) -> PathBuf {
    let shipped = system_root
        .map(PathBuf::from)
        .filter(|r| r.is_absolute())
        .map(|r| r.join("System32").join("curl.exe"));
    match (windows, shipped) {
        (false, _) => "curl".into(),
        (true, Some(p)) if p.is_file() => p,
        (true, _) => "curl.exe".into(),
    }
}

#[derive(Debug)]
enum Ran {
    /// By itself (`code` is `None` when a signal ended it), with what it wrote to its pipes.
    Exit {
        code: Option<i32>,
        stdout: Vec<u8>,
        stderr: Vec<u8>,
    },
    Cancelled,
}

/// Runs `c` to its end, looking every [`POLL`]; once `cancel` is set the child is killed.
fn run(c: &mut Command, cancel: &AtomicBool) -> io::Result<Ran> {
    let mut child = c.stderr(Stdio::piped()).spawn()?;
    // Read on threads: a child that writes more than a pipe holds must not wait for us.
    let (stdout, stderr) = (drain(child.stdout.take()), drain(child.stderr.take()));
    let ended = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Ok(Some(status)),
            Ok(None) if cancel.load(Ordering::Relaxed) => break Ok(None),
            Ok(None) => thread::sleep(POLL),
            Err(e) => break Err(e),
        }
    };
    if !matches!(ended, Ok(Some(_))) {
        let _ = child.kill();
        let _ = child.wait();
    }
    let read = |t: Option<thread::JoinHandle<Vec<u8>>>| t.and_then(|t| t.join().ok());
    let (stdout, stderr) = (
        read(stdout).unwrap_or_default(),
        read(stderr).unwrap_or_default(),
    );
    Ok(match ended? {
        Some(status) => Ran::Exit {
            code: status.code(),
            stdout,
            stderr,
        },
        None => Ran::Cancelled,
    })
}

fn drain<R: Read + Send + 'static>(pipe: Option<R>) -> Option<thread::JoinHandle<Vec<u8>>> {
    pipe.map(|mut p| {
        thread::spawn(move || {
            let mut all = Vec::new();
            let _ = p.read_to_end(&mut all);
            all
        })
    })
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
    /// The running install, or the plain reason this copy cannot update itself.
    pub fn current() -> Result<Self> {
        let exe = std::env::current_exe().map_err(|e| {
            eprintln!("update: own path: {e}");
            source_build()
        })?;
        // Without `TMP` or `TEMP`, Windows gives the user's profile: no temporary folder to tell.
        let temp = ["TMP", "TEMP"]
            .iter()
            .any(|k| std::env::var_os(k).is_some());
        match cfg!(windows) {
            true => folder_install(&exe, temp.then(std::env::temp_dir).as_deref()),
            false => appimage_install(
                std::env::var_os("APPIMAGE"),
                std::env::var_os("APPDIR"),
                &exe,
            ),
        }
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

fn source_build() -> Error {
    input(format!(
        "This copy was built from source and can't update itself. Download the new version \
         from {PAGE}."
    ))
}

/// The Windows install `exe` (this program) is part of; `temp`: the temporary folder, if known.
fn folder_install(exe: &Path, temp: Option<&Path>) -> Result<Install> {
    if !kept_its_name(exe) {
        // A renamed copy would stay as it is and ask to update at every start.
        let name = exe.file_name().unwrap_or_default().to_string_lossy();
        return Err(input(format!(
            "This copy is named {name}, so it can't update itself: name it {CLI_EXE} or \
             {GUI_EXE} again, or download the new version from {PAGE}."
        )));
    }
    // As the disk spells both: the temporary folder often comes as a short `LONGNA~1` name.
    let real = |p: &Path| super::fs::canonical(p).unwrap_or_else(|_| p.into());
    let temp = temp.filter(|t| t.is_absolute());
    if temp.is_some_and(|t| real(exe).starts_with(real(t))) {
        return Err(input(
            "fl-modman is running from a temporary folder (opened straight from the zip?). \
             Unzip it to a folder of your own first.",
        ));
    }
    match exe.parent().filter(|d| !cargo_build_dir(d)) {
        Some(d) => Ok(Install::Folder(d.into())),
        None => Err(source_build()),
    }
}

/// `$APPIMAGE`, when `exe` runs from its mount (`$APPDIR`) and the file is still there.
fn appimage_install(
    appimage: Option<OsString>,
    appdir: Option<OsString>,
    exe: &Path,
) -> Result<Install> {
    // Absolute: an empty `$APPDIR` would hold every path.
    let appdir = appdir.map(PathBuf::from).filter(|d| d.is_absolute());
    let mounted = appdir.is_some_and(|d| {
        exe.starts_with(&d) || fs::canonicalize(&d).is_ok_and(|d| exe.starts_with(d))
    });
    let file = appimage.map(PathBuf::from);
    match file.filter(|f| mounted && f.is_absolute()) {
        None => Err(source_build()),
        Some(f) if !f.is_file() => Err(input(
            "The fl-modman AppImage was moved or renamed while it is running. Close fl-modman \
             and start it again from where the file is now, then update.",
        )),
        Some(f) => Ok(Install::AppImage(f)),
    }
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

/// Downloads `d`, checks it and swaps it into `to`; `cancel` stops it until the swap starts.
pub fn install(d: &Download, to: &Install, cancel: &AtomicBool) -> Result<()> {
    let sums = get(&d.sum_url, None, SUMS_SECS, cancel)?;
    let expected = release::sha256_in(&String::from_utf8_lossy(&sums), &d.name).map_err(|e| {
        eprintln!("update: {e}");
        input(GENERAL)
    })?;
    let (dl, file) = new_download(to.dir(), &d.name)?;
    let r = download(d, &dl, file, &expected, cancel).and_then(|()| match to {
        Install::Folder(dir) => replace_exes(dir, &dl, SystemTime::now()),
        Install::AppImage(file) => replace_file(&dl, file),
    });
    let _ = fs::remove_file(&dl);
    r
}

fn download(
    d: &Download,
    dl: &Path,
    file: File,
    expected: &str,
    cancel: &AtomicBool,
) -> Result<()> {
    let written = file.try_clone().map_err(io(dl))?;
    get(&d.url, Some(file), PACKAGE_SECS, cancel)?;
    // On the disk before any rename: after a power cut the renamed file must not be empty.
    written.sync_all().map_err(write_error(dl))?;
    drop(written);
    verify(dl, expected)?;
    // The last moment a cancel counts.
    match cancel.load(Ordering::Relaxed) {
        true => Err(input(CANCELLED)),
        false => Ok(()),
    }
}

/// Creates `path` as a new file, never an existing one or a link (a leftover entry goes first).
fn create_new(path: &Path) -> io::Result<File> {
    let create = || OpenOptions::new().write(true).create_new(true).open(path);
    create().or_else(|e| match e.kind() {
        io::ErrorKind::AlreadyExists => fs::remove_file(path).and_then(|()| create()),
        _ => Err(e),
    })
}

fn cannot_create(dir: &Path, e: io::Error) -> Error {
    match disk_full(&e) {
        true => input(DISK_FULL),
        false => input(format!(
            "fl-modman can't write to {} ({e}). Move it to a folder you own, or download the \
             new version from {PAGE}.",
            dir.display()
        )),
    }
}

fn disk_full(e: &io::Error) -> bool {
    use io::ErrorKind::{QuotaExceeded, StorageFull, WriteZero};
    matches!(e.kind(), StorageFull | QuotaExceeded | WriteZero)
}

/// A failed write to `path`: a full disk is said as curl's is.
fn write_error(path: &Path) -> impl FnOnce(io::Error) -> Error {
    let path = path.to_owned();
    move |e| match disk_full(&e) {
        true => input(DISK_FULL),
        false => io(path)(e),
    }
}

/// Creates `<name>.<pid>.flmm-update` in `dir` before curl runs, so a read-only folder is said.
fn new_download(dir: &Path, name: &str) -> Result<(PathBuf, File)> {
    let dl = dir.join(format!("{name}.{}{DOWNLOAD_EXT}", std::process::id()));
    match create_new(&dl) {
        Ok(f) => Ok((dl, f)),
        Err(e) => Err(cannot_create(dir, e)),
    }
}

/// Checks that `file`'s SHA-256 is `expected`; the caller deletes a bad download.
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

/// `<exe>.flmm-old`: where the replaced exe waits until the next start deletes it.
fn old_path(dst: &Path) -> PathBuf {
    let mut s = dst.as_os_str().to_owned();
    s.push(OLD_EXT);
    s.into()
}

/// Each exe of the install in `dir` as (`<exe>.flmm-new`, exe).
fn pairs(dir: &Path) -> [(PathBuf, PathBuf); 2] {
    EXES.map(|n| (dir.join(format!("{n}{NEW_EXT}")), dir.join(n)))
}

/// How long ago `p` was written (`None`: no such file); a date in the future counts the same.
fn age(p: &Path, now: SystemTime) -> Option<Duration> {
    let written = fs::symlink_metadata(p).ok()?.modified().ok()?;
    Some(now.duration_since(written).unwrap_or_else(|e| e.duration()))
}

/// The ages of the `<exe>.flmm-new` files in `dir`: any means a swap that did not end.
fn unpacked(dir: &Path, now: SystemTime) -> Vec<Duration> {
    let news = pairs(dir).into_iter().filter_map(|(new, _)| age(&new, now));
    news.collect()
}

/// Puts the [`EXES`] of the release zip `zip` into `dir` through [`swap`].
fn replace_exes(dir: &Path, zip: &Path, now: SystemTime) -> Result<()> {
    // Another fl-modman may be swapping right now.
    if unpacked(dir, now).iter().any(|a| *a < STALE) {
        return Err(input(BUSY));
    }
    let pairs = pairs(dir);
    // Before unpacking: a `.flmm-old` beside a `.flmm-new` is then always this swap's own.
    remove_old(&pairs)?;
    // What a crashed swap left; one that appeared since the check above is another's and stays.
    let stale = |new: &&PathBuf| age(new, now).is_some_and(|a| a >= STALE);
    let leftovers = pairs.iter().map(|(new, _)| new).filter(stale);
    leftovers.for_each(|new| drop(fs::remove_file(new)));
    let mut made = Vec::new();
    let r = extract_exes(zip, &pairs, &mut made).and_then(|()| swap(&pairs));
    made.iter().for_each(|new| drop(fs::remove_file(new)));
    r
}

/// Deletes each `<exe>.flmm-old` of an earlier update; one that cannot go is still running.
fn remove_old(pairs: &[(PathBuf, PathBuf)]) -> Result<()> {
    // One whose exe is missing is the only copy left: it stays.
    for (_, dst) in pairs.iter().filter(|(_, dst)| dst.exists()) {
        let old = old_path(dst);
        match fs::remove_file(&old) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => {
                eprintln!("update: {}: {e}", old.display());
                return Err(input(STILL_RUNNING));
            }
            _ => {}
        }
    }
    Ok(())
}

/// Writes each exe of `zip` (by file name, at any depth) to its pair's temp file, listed in `made`.
fn extract_exes<'a>(
    zip: &Path,
    pairs: &'a [(PathBuf, PathBuf)],
    made: &mut Vec<&'a Path>,
) -> Result<()> {
    // The checksum matched, so the release itself is not a zip this copy reads.
    let unreadable = |e: &dyn std::fmt::Display| {
        eprintln!("update: {}: {e}", zip.display());
        input(format!(
            "This copy can't unpack the new version. Nothing was changed. Download it from \
             {PAGE}."
        ))
    };
    let file = File::open(zip).map_err(io(zip))?;
    let mut z = zip::ZipArchive::new(file).map_err(|e| unreadable(&e))?;
    for (new, dst) in pairs {
        let name = dst.file_name().unwrap_or_default().to_string_lossy();
        let index = (0..z.len()).find(|&i| {
            z.by_index(i).is_ok_and(|f| {
                let base =
                    |n: std::borrow::Cow<str>| n.rsplit(['/', '\\']).next() == Some(name.as_ref());
                f.is_file() && f.name().is_ok_and(base)
            })
        });
        let index = index.ok_or_else(|| unreadable(&format!("no {name} in it")))?;
        let mut entry = z.by_index(index).map_err(|e| unreadable(&e))?;
        let dir = new.parent().unwrap_or(Path::new("."));
        // Strictly new: one that exists is being written by another fl-modman, and is not ours.
        let create = OpenOptions::new().write(true).create_new(true).open(new);
        let mut out = create.map_err(|e| match e.kind() {
            io::ErrorKind::AlreadyExists => input(BUSY),
            _ => cannot_create(dir, e),
        })?;
        made.push(new);
        io::copy(&mut entry, &mut out).map_err(|e| match e.kind() {
            // The zip's own data: a bad CRC, a method this copy does not read.
            io::ErrorKind::InvalidData | io::ErrorKind::InvalidInput | io::ErrorKind::Other => {
                unreadable(&e)
            }
            _ => write_error(new)(e),
        })?;
        out.sync_all().map_err(write_error(new))?;
    }
    Ok(())
}

/// Moves each `new` to its `dst`, keeping the old one as `<dst>.flmm-old`; all or nothing.
fn swap(pairs: &[(PathBuf, PathBuf)]) -> Result<()> {
    let (mut done, mut failed) = (Vec::new(), None);
    for (new, dst) in pairs {
        // Windows can rename a running exe, not overwrite it.
        let had = fs::symlink_metadata(dst).is_ok();
        if had && let Err(e) = fs::rename(dst, old_path(dst)) {
            failed = Some((dst, e));
            break;
        }
        // Counted before the move: if it fails, `put_back` returns the old one all the same.
        done.push((dst.as_path(), had));
        if let Err(e) = fs::rename(new, dst) {
            failed = Some((dst, e));
            break;
        }
    }
    let Some((at, e)) = failed else {
        return Ok(());
    };
    eprintln!("update: {}: {e}", at.display());
    let name = |p: &Path| {
        p.file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    };
    let stuck = put_back(&done);
    let Some((first, rest)) = stuck.split_first() else {
        return Err(input(format!(
            "fl-modman couldn't replace {} (is it open in another program?). Nothing was \
             changed. Close other fl-modman windows and try again.",
            name(at)
        )));
    };
    let (dir, first) = (first.parent().unwrap_or(Path::new(".")), name(first));
    let others: Vec<String> = rest.iter().map(|p| name(p)).collect();
    let also = match others.is_empty() {
        true => String::new(),
        false => format!(" (and the same for {})", others.join(", ")),
    };
    Err(input(format!(
        "The update failed and the old version could not be put back. Start fl-modman again; \
         if it does not start, in {} rename {first}{OLD_EXT} back to {first}{also}.",
        dir.display()
    )))
}

/// Undoes the swapped `(dst, had)` of a failed swap; returns those whose old exe stays aside.
fn put_back<'a>(done: &[(&'a Path, bool)]) -> Vec<&'a Path> {
    let mut stuck = Vec::new();
    for &(dst, had) in done.iter().rev() {
        let old = old_path(dst);
        match had {
            // Somebody removed the old one meanwhile: the new one stays.
            true if fs::symlink_metadata(&old).is_err() => {}
            // Back over the new one in one step, so `dst` is never missing in between.
            true => {
                if let Err(e) = fs::rename(&old, dst) {
                    eprintln!("update: {}: {e}", old.display());
                    stuck.push(dst);
                }
            }
            false => drop(fs::remove_file(dst)),
        }
    }
    stuck
}

/// Tidies what an update left beside this program (the rules: docs/engine.md, "Update").
pub fn remove_leftovers() {
    let now = SystemTime::now();
    match Install::current() {
        Ok(Install::Folder(dir)) => tidy_folder(&dir, now),
        Ok(to @ Install::AppImage(_)) => remove_downloads(to.dir(), now),
        Err(_) => {}
    }
}

/// The Windows folder after an update or a crash, safe beside a fl-modman updating right now.
fn tidy_folder(dir: &Path, now: SystemTime) {
    let news = unpacked(dir, now);
    // A swap may be running: nothing is touched.
    if news.iter().any(|a| *a < STALE) {
        return;
    }
    // A swap stopped half-way: every exe goes back, so the two are never of different versions.
    let (pairs, crashed) = (pairs(dir), !news.is_empty());
    let mut all_back = true;
    for (_, exe) in &pairs {
        let old = old_path(exe);
        let r = match crashed || !exe.exists() {
            true => fs::rename(&old, exe),
            false => fs::remove_file(&old),
        };
        all_back &= r.is_ok() || !old.exists();
    }
    // Kept when an exe could not go back (it is running): the next start tries again.
    if crashed && all_back {
        pairs.iter().for_each(|(new, _)| drop(fs::remove_file(new)));
    }
    remove_downloads(dir, now);
}

fn remove_downloads(dir: &Path, now: SystemTime) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let download = name.starts_with("fl-modman-") && name.ends_with(DOWNLOAD_EXT);
        if download && age(&e.path(), now).is_some_and(|a| a >= STALE_DOWNLOAD) {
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

    /// Writes each `(name, body)` into `d`.
    fn put(d: &Path, files: &[(&str, &str)]) {
        for (name, body) in files {
            fs::write(d.join(name), body).unwrap();
        }
    }

    /// The file names in `d`, sorted.
    fn names(d: &Path) -> Vec<String> {
        let all = fs::read_dir(d).unwrap();
        let mut all: Vec<String> = all
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        all.sort();
        all
    }

    /// Dates `p` as written `secs` ago.
    fn written_ago(p: &Path, secs: u64) {
        let f = OpenOptions::new().write(true).open(p).unwrap();
        f.set_modified(SystemTime::now() - Duration::from_secs(secs))
            .unwrap();
    }

    /// A time by which every file written during the test is older than [`STALE`].
    fn later() -> SystemTime {
        SystemTime::now() + STALE + Duration::from_secs(60)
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

    const CLI_NEW: &str = "fl-modman.exe.flmm-new";
    const GUI_NEW: &str = "fl-modman-gui.exe.flmm-new";
    const CLI_OLD: &str = "fl-modman.exe.flmm-old";
    const GUI_OLD: &str = "fl-modman-gui.exe.flmm-old";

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
    fn each_curl_exit_code_has_its_plain_message() {
        let refused = curl_message(Some(22));
        assert!(
            refused.starts_with("GitHub refused the request (too many from this network?)"),
            "{refused}"
        );
        assert!(refused.contains("Try again in an hour."));
        assert_eq!(
            curl_message(Some(28)),
            "The connection is too slow. Nothing was changed."
        );
        let disk = curl_message(Some(23));
        assert!(
            disk.contains("(is the disk full?). Free some space and try again."),
            "{disk}"
        );
        let general = "Couldn't get the update from GitHub. Nothing was changed. Check the \
                       connection and try again later.";
        for code in [Some(6), Some(7), Some(35), Some(56), Some(1), None] {
            assert_eq!(curl_message(code), general, "{code:?}");
        }
        for code in [Some(22), Some(28), Some(23), Some(6), None] {
            let msg = curl_message(code);
            assert!(msg.contains("Nothing was changed."), "{code:?}: {msg}");
        }
        // The same words whoever fails: curl, or fl-modman writing the unpacked exe.
        let full = io::Error::from(io::ErrorKind::StorageFull);
        let unpacking = write_error(Path::new("x.flmm-new"))(full).to_string();
        assert_eq!(unpacking, disk);
        let full = io::Error::from(io::ErrorKind::StorageFull);
        assert_eq!(cannot_create(Path::new("d"), full).to_string(), disk);
        let denied = io::Error::from(io::ErrorKind::PermissionDenied);
        let denied = cannot_create(Path::new("d"), denied).to_string();
        assert!(denied.contains("can't write to d"), "{denied}");
    }

    #[test]
    fn a_missing_curl_leads_with_the_download_page_and_a_cancel_says_so() {
        let missing = Error::from(Fetch::NoCurl).to_string();
        let page = format!("Download the new version from {PAGE} ");
        assert!(missing.starts_with(&page), "{missing}");
        assert!(missing.ends_with("(this copy needs curl to update itself)."));
        assert_eq!(
            Error::from(Fetch::Cancelled).to_string(),
            "Update cancelled. Nothing was changed."
        );
        assert_eq!(
            Error::from(Fetch::Exit(Some(28))).to_string(),
            curl_message(Some(28))
        );
    }

    #[test]
    fn windows_runs_its_own_curl_when_it_is_there() {
        let d = scratch("curl");
        let root = Some(d.clone().into_os_string());
        assert_eq!(curl_program(true, root.clone()), Path::new("curl.exe"));
        let shipped = d.join("System32").join("curl.exe");
        fs::create_dir_all(shipped.parent().unwrap()).unwrap();
        fs::write(&shipped, "").unwrap();
        assert_eq!(curl_program(true, root.clone()), shipped);
        assert_eq!(curl_program(false, root), Path::new("curl"));
        assert_eq!(curl_program(true, None), Path::new("curl.exe"));
        let relative = Some(OsString::from("Windows"));
        assert_eq!(curl_program(true, relative), Path::new("curl.exe"));
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn curl_takes_the_url_literally_and_follows_few_redirects() {
        let c = curl_command("https://example.invalid/a[1-9]", 7);
        let args: Vec<_> = c.get_args().map(|a| a.to_string_lossy()).collect();
        assert_eq!(args[0], "-q", "only read as the first argument");
        assert!(args.iter().any(|a| a == "-g"), "{args:?}");
        let at = |flag: &str| args.iter().position(|a| a == flag).map(|i| &*args[i + 1]);
        assert_eq!(at("--max-redirs"), Some("5"));
        assert_eq!(at("--proto"), Some("=https"));
        assert_eq!(at("--proto-redir"), Some("=https"));
        assert_eq!(at("--max-time"), Some("7"));
        assert_eq!(args.last().unwrap(), "https://example.invalid/a[1-9]");
    }

    #[test]
    fn only_release_urls_are_fetched_and_a_cancel_comes_first() {
        assert_eq!(
            get("file:///etc/hostname", None, 5, &NEVER),
            Err(Fetch::Exit(None))
        );
        let cancelled = AtomicBool::new(true);
        let url = format!("{}releases/latest", release::API);
        assert_eq!(get(&url, None, 5, &cancelled), Err(Fetch::Cancelled));
    }

    #[cfg(unix)]
    #[test]
    fn a_child_runs_to_its_end_and_keeps_what_it_wrote() {
        let mut c = Command::new("sh");
        c.args(["-c", "printf out; printf err >&2; exit 3"]);
        c.stdout(Stdio::piped());
        let Ran::Exit {
            code,
            stdout,
            stderr,
        } = run(&mut c, &NEVER).unwrap()
        else {
            panic!("it was not cancelled");
        };
        assert_eq!(
            (code, &stdout[..], &stderr[..]),
            (Some(3), &b"out"[..], &b"err"[..])
        );
        // More than a pipe holds: read while it runs, not after.
        let mut c = Command::new("sh");
        c.args(["-c", "head -c 300000 /dev/zero"]);
        c.stdout(Stdio::piped());
        let Ran::Exit { code, stdout, .. } = run(&mut c, &NEVER).unwrap() else {
            panic!("it was not cancelled");
        };
        assert_eq!((code, stdout.len()), (Some(0), 300_000));
        let missing = run(&mut Command::new("fl-modman-no-such-program"), &NEVER);
        assert_eq!(missing.unwrap_err().kind(), io::ErrorKind::NotFound);
    }

    #[cfg(unix)]
    #[test]
    fn the_cancel_flag_stops_a_running_child() {
        let d = scratch("cancel");
        let (out, cancel) = (d.join("out"), AtomicBool::new(false));
        let mut c = Command::new("sh");
        c.args(["-c", "echo started; exec sleep 600"]);
        c.stdout(Stdio::from(File::create(&out).unwrap()));
        let started = std::time::Instant::now();
        let ran = thread::scope(|s| {
            s.spawn(|| {
                // Once the child runs for sure: it wrote its first line.
                while read(&out).is_empty() {
                    thread::sleep(Duration::from_millis(10));
                }
                cancel.store(true, Ordering::Relaxed);
            });
            run(&mut c, &cancel).unwrap()
        });
        assert!(matches!(ran, Ran::Cancelled), "{ran:?}");
        assert!(
            started.elapsed() < Duration::from_secs(60),
            "killed, not waited for"
        );
        assert_eq!(read(&out), "started\n");
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn the_windows_swap_keeps_the_old_exes_beside_the_new_ones() {
        let d = scratch("swap");
        let old = [
            ("fl-modman.exe", "old cli"),
            ("fl-modman-gui.exe", "old gui"),
        ];
        put(&d, &old);
        // A leftover of an earlier update goes first.
        put(&d, &[(CLI_OLD, "older cli")]);
        let zip = d.join("u.zip");
        let files = [
            ("fl-modman-gui.exe", "new gui"),
            ("fl-modman.exe", "new cli"),
            ("LICENSE", "MIT"),
        ];
        release_zip(&zip, &files);
        replace_exes(&d, &zip, SystemTime::now()).unwrap();
        assert_eq!(read(&d.join("fl-modman.exe")), "new cli");
        assert_eq!(read(&d.join("fl-modman-gui.exe")), "new gui");
        assert_eq!(read(&d.join(CLI_OLD)), "old cli");
        assert_eq!(read(&d.join(GUI_OLD)), "old gui");
        assert!(!d.join("LICENSE").exists(), "only the exes are taken");
        assert!(!d.join(CLI_NEW).exists() && !d.join(GUI_NEW).exists());
        // The next start deletes the old ones.
        tidy_folder(&d, SystemTime::now());
        assert!(!d.join(CLI_OLD).exists() && !d.join(GUI_OLD).exists());
        assert_eq!(read(&d.join("fl-modman.exe")), "new cli");
        assert_eq!(read(&d.join("fl-modman-gui.exe")), "new gui");
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_players_own_old_files_are_never_touched() {
        let d = scratch("player-old");
        let mine = [
            ("fl-modman.exe.old", "my backup"),
            ("fl-modman-gui.exe.old", "my other backup"),
            ("fl-modman.exe.new", "my notes"),
        ];
        put(&d, &mine);
        put(
            &d,
            &[
                ("fl-modman.exe", "old cli"),
                ("fl-modman-gui.exe", "old gui"),
            ],
        );
        let zip = d.join("u.zip");
        release_zip(
            &zip,
            &[
                ("fl-modman-gui.exe", "new gui"),
                ("fl-modman.exe", "new cli"),
            ],
        );
        replace_exes(&d, &zip, SystemTime::now()).unwrap();
        tidy_folder(&d, SystemTime::now());
        tidy_folder(&d, later());
        for (name, body) in mine {
            assert_eq!(read(&d.join(name)), body, "{name}");
        }
        assert_eq!(read(&d.join("fl-modman.exe")), "new cli");
        assert!(!d.join(CLI_OLD).exists() && !d.join(GUI_OLD).exists());
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_failed_swap_puts_the_old_exes_back() {
        let d = scratch("rollback");
        put(
            &d,
            &[
                ("a.exe", "old a"),
                ("b.exe", "old b"),
                ("a.exe.new", "new a"),
            ],
        );
        // b's new file is missing: moving it in fails after a was swapped.
        let pairs = [
            (d.join("a.exe.new"), d.join("a.exe")),
            (d.join("b.exe.new"), d.join("b.exe")),
        ];
        let err = swap(&pairs).unwrap_err().to_string();
        assert!(err.contains("couldn't replace b.exe"), "{err}");
        assert!(err.contains("Nothing was changed."), "{err}");
        assert_eq!(read(&d.join("a.exe")), "old a");
        assert_eq!(read(&d.join("b.exe")), "old b");
        assert_eq!(names(&d), ["a.exe", "b.exe"]);
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn putting_back_never_leaves_an_exe_missing() {
        let d = scratch("putback");
        // Both were swapped: the new ones are in, the old ones aside.
        put(&d, &[("a.exe", "new a"), ("a.exe.flmm-old", "old a")]);
        put(&d, &[("b.exe", "new b"), ("b.exe.flmm-old", "old b")]);
        // c did not exist before the update; d's old file was removed by somebody meanwhile.
        put(&d, &[("c.exe", "new c"), ("d.exe", "new d")]);
        let (a, b, c, dd) = (
            d.join("a.exe"),
            d.join("b.exe"),
            d.join("c.exe"),
            d.join("d.exe"),
        );
        let done = [
            (a.as_path(), true),
            (b.as_path(), true),
            (c.as_path(), false),
            (dd.as_path(), true),
        ];
        assert!(put_back(&done).is_empty());
        assert_eq!(read(&a), "old a");
        assert_eq!(read(&b), "old b");
        assert!(!c.exists(), "as before the update");
        assert_eq!(read(&dd), "new d", "the only copy left stays");
        assert_eq!(names(&d), ["a.exe", "b.exe", "d.exe"]);
        // The move that failed left no exe at all: the old one comes back just the same.
        put(&d, &[("e.exe.flmm-old", "old e")]);
        let e = d.join("e.exe");
        assert!(put_back(&[(e.as_path(), true)]).is_empty());
        assert_eq!(read(&e), "old e");
        // An old exe that cannot be renamed back is reported, and the new one stays in place.
        put(&d, &[("f.exe.flmm-old", "old f")]);
        fs::create_dir(d.join("f.exe")).unwrap();
        fs::write(d.join("f.exe").join("in use"), "").unwrap();
        let f = d.join("f.exe");
        assert_eq!(put_back(&[(f.as_path(), true)]), [f.as_path()]);
        assert!(f.exists() && d.join("f.exe.flmm-old").exists());
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_zip_without_both_exes_changes_nothing() {
        let d = scratch("partial");
        put(
            &d,
            &[
                ("fl-modman.exe", "old cli"),
                ("fl-modman-gui.exe", "old gui"),
            ],
        );
        let zip = d.join("u.zip");
        release_zip(&zip, &[("fl-modman.exe", "new cli")]);
        let err = replace_exes(&d, &zip, SystemTime::now())
            .unwrap_err()
            .to_string();
        assert!(err.contains("can't unpack the new version"), "{err}");
        assert!(
            err.contains("Nothing was changed.") && err.contains(PAGE),
            "{err}"
        );
        assert!(
            !err.contains("u.zip"),
            "no raw detail for the player: {err}"
        );
        assert_eq!(read(&d.join("fl-modman.exe")), "old cli");
        assert_eq!(read(&d.join("fl-modman-gui.exe")), "old gui");
        assert_eq!(names(&d).len(), 3, "no temp file left: {:?}", names(&d));
        // Not a zip at all: the same plain words.
        fs::write(&zip, "<html>").unwrap();
        let err = replace_exes(&d, &zip, SystemTime::now())
            .unwrap_err()
            .to_string();
        assert!(err.contains("can't unpack the new version"), "{err}");
        assert_eq!(names(&d).len(), 3);
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn an_old_exe_that_is_still_running_stops_the_update_before_any_change() {
        let d = scratch("running");
        put(
            &d,
            &[("fl-modman.exe", "cli"), ("fl-modman-gui.exe", "gui")],
        );
        // Stands for an exe Windows will not delete while it runs: a folder that is not empty.
        fs::create_dir(d.join(GUI_OLD)).unwrap();
        fs::write(d.join(GUI_OLD).join("running"), "").unwrap();
        let zip = d.join("u.zip");
        release_zip(
            &zip,
            &[
                ("fl-modman-gui.exe", "new gui"),
                ("fl-modman.exe", "new cli"),
            ],
        );
        let err = replace_exes(&d, &zip, SystemTime::now())
            .unwrap_err()
            .to_string();
        assert_eq!(
            err,
            "Another fl-modman is still running the old version. Close it and try again."
        );
        assert_eq!(read(&d.join("fl-modman.exe")), "cli");
        assert_eq!(read(&d.join("fl-modman-gui.exe")), "gui");
        assert!(!d.join(CLI_NEW).exists() && !d.join(GUI_NEW).exists());
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_swap_another_fl_modman_is_doing_is_not_disturbed() {
        let d = scratch("busy");
        put(
            &d,
            &[("fl-modman.exe", "cli"), ("fl-modman-gui.exe", "gui")],
        );
        put(&d, &[(GUI_NEW, "being unpacked by another fl-modman")]);
        let zip = d.join("u.zip");
        release_zip(
            &zip,
            &[
                ("fl-modman-gui.exe", "new gui"),
                ("fl-modman.exe", "new cli"),
            ],
        );
        let before = names(&d);
        let err = replace_exes(&d, &zip, SystemTime::now())
            .unwrap_err()
            .to_string();
        assert!(
            err.contains("still running") && err.contains("few minutes"),
            "{err}"
        );
        assert_eq!(names(&d), before);
        assert_eq!(
            read(&d.join(GUI_NEW)),
            "being unpacked by another fl-modman"
        );
        assert_eq!(read(&d.join("fl-modman.exe")), "cli");
        // Left by a crash long ago: replaced, and the update goes through.
        written_ago(&d.join(GUI_NEW), 3600);
        replace_exes(&d, &zip, SystemTime::now()).unwrap();
        assert_eq!(read(&d.join("fl-modman-gui.exe")), "new gui");
        assert_eq!(read(&d.join("fl-modman.exe")), "new cli");
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn an_exe_is_unpacked_only_to_a_file_this_update_made() {
        let d = scratch("newexe");
        put(&d, &[(CLI_NEW, "another fl-modman's, just made")]);
        let zip = d.join("u.zip");
        let files = [
            ("fl-modman-gui.exe", "new gui"),
            ("fl-modman.exe", "new cli"),
        ];
        release_zip(&zip, &files);
        // Two updates passed the first check together: the second one finds the first one's file.
        let (pairs, mut made) = (pairs(&d), Vec::new());
        let err = extract_exes(&zip, &pairs, &mut made).unwrap_err();
        assert!(err.to_string().contains("still running"), "{err}");
        assert!(made.is_empty(), "nothing of ours to remove");
        assert_eq!(read(&d.join(CLI_NEW)), "another fl-modman's, just made");
        // A link planted there is not written through: refused while new, replaced once stale.
        #[cfg(unix)]
        {
            put(
                &d,
                &[("fl-modman.exe", "cli"), ("fl-modman-gui.exe", "gui")],
            );
            put(&d, &[("victim", "keep me")]);
            fs::remove_file(d.join(CLI_NEW)).unwrap();
            std::os::unix::fs::symlink(d.join("victim"), d.join(CLI_NEW)).unwrap();
            assert!(replace_exes(&d, &zip, SystemTime::now()).is_err());
            assert_eq!(read(&d.join("victim")), "keep me");
            assert_eq!(read(&d.join("fl-modman.exe")), "cli");
            replace_exes(&d, &zip, later()).unwrap();
            assert_eq!(read(&d.join("victim")), "keep me");
            assert_eq!(read(&d.join("fl-modman.exe")), "new cli");
            let cli = fs::symlink_metadata(d.join("fl-modman.exe")).unwrap();
            assert!(cli.file_type().is_file());
        }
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
    fn a_start_during_another_fl_modmans_swap_touches_nothing() {
        let d = scratch("inflight");
        // Mid-swap: the CLI is renamed aside and its new file not moved in yet.
        put(
            &d,
            &[
                (CLI_OLD, "old cli"),
                (CLI_NEW, "new cli"),
                (GUI_NEW, "new gui"),
            ],
        );
        put(
            &d,
            &[("fl-modman-gui.exe", "old gui"), (GUI_OLD, "older gui")],
        );
        let dl = "fl-modman-0.5.0-windows-x86_64.zip.123.flmm-update";
        put(&d, &[(dl, "partial")]);
        written_ago(&d.join(dl), 3600);
        // One fresh `.flmm-new` is enough, even beside a stale one.
        written_ago(&d.join(CLI_NEW), 3600);
        let before = names(&d);
        tidy_folder(&d, SystemTime::now());
        assert_eq!(names(&d), before);
        assert_eq!(read(&d.join(CLI_OLD)), "old cli");
        assert_eq!(read(&d.join(GUI_OLD)), "older gui");
        assert_eq!(read(&d.join("fl-modman-gui.exe")), "old gui");
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_start_after_a_crashed_swap_puts_every_exe_back() {
        // Each state a power cut can leave, by the step the swap had reached.
        let states: [&[(&str, &str)]; 4] = [
            // Unpacked, nothing renamed yet.
            &[
                ("fl-modman.exe", "old cli"),
                ("fl-modman-gui.exe", "old gui"),
                (CLI_NEW, "new cli"),
                (GUI_NEW, "half a gui"),
            ],
            // The CLI renamed aside.
            &[
                (CLI_OLD, "old cli"),
                ("fl-modman-gui.exe", "old gui"),
                (CLI_NEW, "new cli"),
                (GUI_NEW, "new gui"),
            ],
            // The new CLI in: without this, a new CLI beside an old GUI.
            &[
                ("fl-modman.exe", "new cli"),
                (CLI_OLD, "old cli"),
                ("fl-modman-gui.exe", "old gui"),
                (GUI_NEW, "new gui"),
            ],
            // The GUI renamed aside too.
            &[
                ("fl-modman.exe", "new cli"),
                (CLI_OLD, "old cli"),
                (GUI_OLD, "old gui"),
                (GUI_NEW, "new gui"),
            ],
        ];
        for (i, state) in states.iter().enumerate() {
            let d = scratch(&format!("crashed-{i}"));
            put(&d, state);
            tidy_folder(&d, later());
            assert_eq!(read(&d.join("fl-modman.exe")), "old cli", "state {i}");
            assert_eq!(read(&d.join("fl-modman-gui.exe")), "old gui", "state {i}");
            assert_eq!(
                names(&d),
                ["fl-modman-gui.exe", "fl-modman.exe"],
                "state {i}"
            );
            fs::remove_dir_all(&d).unwrap();
        }
    }

    #[test]
    fn a_crashed_swap_that_cannot_be_undone_yet_is_tried_again_at_the_next_start() {
        let d = scratch("crashed-stuck");
        // The new CLI is in and cannot be replaced (on Windows: it is the one running).
        fs::create_dir(d.join("fl-modman.exe")).unwrap();
        fs::write(d.join("fl-modman.exe").join("running"), "").unwrap();
        put(
            &d,
            &[
                (CLI_OLD, "old cli"),
                ("fl-modman-gui.exe", "old gui"),
                (GUI_NEW, "new gui"),
            ],
        );
        tidy_folder(&d, later());
        assert_eq!(read(&d.join(CLI_OLD)), "old cli", "kept for the next start");
        assert!(d.join(GUI_NEW).exists(), "so the next start sees the crash");
        assert_eq!(read(&d.join("fl-modman-gui.exe")), "old gui");
        // The next start, from the other exe.
        fs::remove_dir_all(d.join("fl-modman.exe")).unwrap();
        fs::write(d.join("fl-modman.exe"), "new cli").unwrap();
        tidy_folder(&d, later());
        assert_eq!(read(&d.join("fl-modman.exe")), "old cli");
        assert_eq!(names(&d), ["fl-modman-gui.exe", "fl-modman.exe"]);
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_start_restores_a_missing_exe_and_deletes_the_old_one_of_an_exe_that_is_there() {
        let d = scratch("halfdone");
        // The GUI is missing with its old copy aside; the CLI was updated.
        put(
            &d,
            &[
                ("fl-modman.exe", "cli"),
                (CLI_OLD, "older cli"),
                (GUI_OLD, "old gui"),
            ],
        );
        tidy_folder(&d, SystemTime::now());
        assert_eq!(read(&d.join("fl-modman.exe")), "cli");
        assert_eq!(read(&d.join("fl-modman-gui.exe")), "old gui");
        assert_eq!(names(&d), ["fl-modman-gui.exe", "fl-modman.exe"]);
        // Nothing to do: nothing changes.
        tidy_folder(&d, later());
        assert_eq!(names(&d), ["fl-modman-gui.exe", "fl-modman.exe"]);
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_start_deletes_downloads_only_once_they_are_stale() {
        let d = scratch("stale");
        let (stale, fresh, slow) = (
            "fl-modman-0.5.0-windows-x86_64.zip.123.flmm-update",
            "fl-modman-0.5.0-x86_64.AppImage.9.flmm-update",
            "fl-modman-0.5.0-x86_64.AppImage.10.flmm-update",
        );
        let not_ours = ["notes.flmm-update", "notes.flmm-new", "fl-modman.exe"];
        for n in [stale, fresh, slow].into_iter().chain(not_ours) {
            fs::write(d.join(n), "partial").unwrap();
            written_ago(&d.join(n), 3600);
        }
        // Still being downloaded by another fl-modman: written to a moment ago...
        written_ago(&d.join(fresh), 200);
        // ...or dated when it began, as Windows may until the writer closes the file.
        written_ago(&d.join(slow), PACKAGE_SECS);
        for tidy in [tidy_folder, remove_downloads] {
            tidy(&d, SystemTime::now());
            assert!(!d.join(stale).exists());
            assert!(d.join(fresh).exists() && d.join(slow).exists());
            assert!(not_ours.iter().all(|n| d.join(n).exists()));
            fs::write(d.join(stale), "partial").unwrap();
            written_ago(&d.join(stale), 3600);
        }
        // Dated in the future by a clock that was set back: old all the same.
        let ahead = SystemTime::now() + Duration::from_secs(86_400);
        let f = OpenOptions::new().write(true).open(d.join(fresh)).unwrap();
        f.set_modified(ahead).unwrap();
        remove_downloads(&d, SystemTime::now());
        assert!(!d.join(fresh).exists() && !d.join(stale).exists());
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
    fn a_windows_copy_says_why_it_cannot_update_itself() {
        let d = scratch("folder");
        let (games, temp) = (d.join("Games").join("fl-modman"), d.join("Temp"));
        let unzipped = temp.join("Temp1_fl-modman-0.5.0-windows-x86_64.zip");
        for dir in [&games, &unzipped] {
            fs::create_dir_all(dir).unwrap();
        }
        // Real files: both paths are then compared as the disk spells them (short names).
        put(&unzipped, &[("fl-modman-gui.exe", "")]);
        put(&temp, &[("fl-modman.exe", "")]);
        let refusal = |exe: &Path| folder_install(exe, Some(&temp)).unwrap_err().to_string();
        assert_eq!(
            folder_install(&games.join("fl-modman-gui.exe"), Some(&temp)).unwrap(),
            Install::Folder(games.clone())
        );
        assert_eq!(
            folder_install(&games.join("FL-Modman.EXE"), Some(&temp)).unwrap(),
            Install::Folder(games.clone())
        );
        // Opened straight from the zip: Windows runs a copy under the temporary folder.
        let from_zip = refusal(&unzipped.join("fl-modman-gui.exe"));
        assert_eq!(
            from_zip,
            "fl-modman is running from a temporary folder (opened straight from the zip?). \
             Unzip it to a folder of your own first."
        );
        assert_eq!(refusal(&temp.join("fl-modman.exe")), from_zip);
        // Renamed.
        let renamed = refusal(&games.join("fl-modman-gui (1).exe"));
        assert!(
            renamed.contains("is named fl-modman-gui (1).exe"),
            "{renamed}"
        );
        assert!(refusal(&games.join("modman.exe")).contains("is named modman.exe"));
        // Built from source.
        let built = d.join("src").join("target").join("release");
        let source = refusal(&built.join("fl-modman.exe"));
        assert!(
            source.contains("built from source") && source.contains(PAGE),
            "{source}"
        );
        // An unknown temporary folder (an empty path holds every path) refuses nothing.
        assert!(folder_install(&games.join("fl-modman.exe"), Some(Path::new(""))).is_ok());
        assert!(folder_install(&unzipped.join("fl-modman-gui.exe"), None).is_ok());
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn an_appimage_updates_itself_only_from_its_mount_and_while_its_file_is_there() {
        let d = scratch("mount");
        let os = |p: &Path| Some(p.as_os_str().to_owned());
        let (file, mount) = (d.join("fl-modman.AppImage"), d.join(".mount_flmXYZ"));
        let exe = mount.join("usr").join("bin").join("fl-modman-gui");
        fs::write(&file, "appimage").unwrap();
        assert_eq!(
            appimage_install(os(&file), os(&mount), &exe).unwrap(),
            Install::AppImage(file.clone())
        );
        let refusal = |appimage: Option<OsString>, appdir: Option<OsString>, exe: &Path| {
            appimage_install(appimage, appdir, exe)
                .unwrap_err()
                .to_string()
        };
        // A variable left in the environment of a build from source.
        let built = d
            .join("src")
            .join("target")
            .join("release")
            .join("fl-modman-gui");
        let source = refusal(os(&file), os(&mount), &built);
        assert!(
            source.contains("built from source") && source.contains(PAGE),
            "{source}"
        );
        assert_eq!(refusal(os(&file), None, &exe), source);
        assert_eq!(refusal(None, os(&mount), &exe), source);
        // An empty `$APPDIR` holds every path: it must not pass for the mount.
        assert_eq!(refusal(os(&file), Some(OsString::new()), &built), source);
        assert_eq!(
            refusal(os(&file), Some(OsString::from("usr")), &exe),
            source
        );
        assert_eq!(
            refusal(Some(OsString::from("fl-modman.AppImage")), os(&mount), &exe),
            source
        );
        // Moved or renamed while it runs.
        fs::rename(&file, d.join("fl-modman-0.5.0.AppImage")).unwrap();
        let moved = refusal(os(&file), os(&mount), &exe);
        assert!(
            moved.contains("moved or renamed while it is running"),
            "{moved}"
        );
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
