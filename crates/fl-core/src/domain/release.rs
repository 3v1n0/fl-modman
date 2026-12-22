//! The update channel's model: GitHub's release answer, version order, the package per platform.

use serde::Deserialize;

use crate::error::{Result, input};

/// The update channel fetches only URLs under these two, and [`PAGE`] itself.
pub const API: &str = "https://api.github.com/repos/NoRoboto/fl-modman/";
pub const DOWNLOADS: &str = "https://github.com/NoRoboto/fl-modman/releases/download/";
/// Where a player downloads a release by hand.
pub const PAGE: &str = "https://github.com/NoRoboto/fl-modman/releases/latest";
/// Where [`PAGE`] redirects to, followed by the latest release's tag.
const TAGS: &str = "https://github.com/NoRoboto/fl-modman/releases/tag/";

/// A file of a release: only its name is read, never GitHub's URL for it (see [`Download`]).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Asset {
    pub name: String,
}

/// The fields of GitHub's release JSON fl-modman reads; the rest is ignored.
#[derive(Debug, Clone, Deserialize)]
pub struct Release {
    pub tag_name: String,
    #[serde(default)]
    pub draft: bool,
    #[serde(default)]
    pub prerelease: bool,
    #[serde(default)]
    pub assets: Vec<Asset>,
}

impl Release {
    pub fn parse(json: &[u8]) -> Result<Self> {
        serde_json::from_slice(json)
            .map_err(|e| input(format!("unexpected answer from GitHub: {e}")))
    }

    /// The tag without its `v`: `0.4.3`.
    pub fn version(&self) -> &str {
        self.tag_name.strip_prefix('v').unwrap_or(&self.tag_name)
    }

    /// Published and strictly newer than `current`: an update never downgrades.
    pub fn newer_than(&self, current: &str) -> bool {
        let (latest, current) = (parse_version(&self.tag_name), parse_version(current));
        !self.draft && !self.prerelease && matches!((latest, current), (Some(l), Some(c)) if l > c)
    }
}

/// The release tag in the `location` header of `headers` (curl `-I` on [`PAGE`]), when it is ours.
pub fn tag_in_redirect(headers: &str) -> Option<&str> {
    let mut location = None;
    for line in headers.lines() {
        // A proxy's own answer comes first: only the last block is the page's.
        if line.starts_with("HTTP/") {
            location = None;
        } else if location.is_none()
            && let Some((name, value)) = line.split_once(':')
            && name.trim().eq_ignore_ascii_case("location")
        {
            location = Some(value.trim());
        }
    }
    let tag = location?.strip_prefix(TAGS)?;
    parse_version(tag).map(|_| tag)
}

/// A published release known only by its tag and the files seen to exist (no API answer).
pub fn known(tag: &str, files: &[String]) -> Release {
    let assets = files.iter().map(|name| Asset { name: name.clone() });
    Release {
        tag_name: tag.into(),
        draft: false,
        prerelease: false,
        assets: assets.collect(),
    }
}

/// `[1, 2, 3]` from `v1.2.3` or `1.2.3`; anything else (`1.2`, `1.2.3-rc1`) is `None`.
pub fn parse_version(tag: &str) -> Option<[u64; 3]> {
    let parts: Vec<&str> = tag.strip_prefix('v').unwrap_or(tag).split('.').collect();
    let num = |s: &str| -> Option<u64> {
        s.bytes()
            .all(|b| b.is_ascii_digit())
            .then(|| s.parse().ok())?
    };
    match parts[..] {
        [a, b, c] => Some([num(a)?, num(b)?, num(c)?]),
        _ => None,
    }
}

/// What a release ships for each OS (x86_64 only).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    /// A zip with `fl-modman.exe` and `fl-modman-gui.exe`.
    Windows,
    /// One AppImage: the GUI, and the CLI with `cli` as the first argument.
    Linux,
}

impl Platform {
    /// This build's platform; `None` where no release is built.
    pub fn current() -> Option<Self> {
        match (cfg!(target_arch = "x86_64"), cfg!(windows)) {
            (false, _) => None,
            (true, true) => Some(Platform::Windows),
            (true, false) => Some(Platform::Linux),
        }
    }

    /// The package's file name in release `version`, as the build scripts name it.
    pub fn asset_name(self, version: &str) -> String {
        match self {
            Platform::Windows => format!("fl-modman-{version}-windows-x86_64.zip"),
            Platform::Linux => format!("fl-modman-{version}-x86_64.AppImage"),
        }
    }
}

/// True for a URL the update channel may fetch.
pub fn allowed(url: &str) -> bool {
    (url.starts_with(API) || url.starts_with(DOWNLOADS)) && !url.contains("..")
}

/// The API URL of the release tagged `tag` (`v0.5.0` or `0.5.0`: the URL always carries the `v`).
pub fn tag_url(tag: &str) -> Result<String> {
    match parse_version(tag) {
        Some([a, b, c]) => Ok(format!("{API}releases/tags/v{a}.{b}.{c}")),
        None => Err(input(format!(
            "{tag:?} is not a release tag: use vX.Y.Z, e.g. v0.5.0"
        ))),
    }
}

/// A package this copy can install; its URLs are built here (curl resolves `%2e%2e` like `..`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Download {
    /// `0.5.0`.
    pub version: String,
    /// The package's file name.
    pub name: String,
    pub url: String,
    /// Its `.sha256` file.
    pub sum_url: String,
}

/// The package for `platform` in `r`, which must list it and its `.sha256` by name.
pub fn pick(r: &Release, platform: Platform) -> Result<Download> {
    let tag = &r.tag_name;
    if parse_version(tag).is_none() {
        return Err(input(format!("release tag {tag:?} is not a version")));
    }
    let name = platform.asset_name(r.version());
    let sum = format!("{name}.sha256");
    for n in [&name, &sum] {
        if !r.assets.iter().any(|a| a.name == *n) {
            return Err(input(format!("release {tag} has no {n}")));
        }
    }
    Ok(Download {
        version: r.version().into(),
        url: format!("{DOWNLOADS}{tag}/{name}"),
        sum_url: format!("{DOWNLOADS}{tag}/{sum}"),
        name,
    })
}

/// What the latest release means for this copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Offer {
    /// Not newer than this copy, or a draft, a pre-release, a tag that is not a version.
    UpToDate,
    /// Newer, and this copy can install it.
    Install(Download),
    /// Newer (this version) but not installable here: the player gets it from [`PAGE`].
    ByHand(String),
}

/// What the GUI and the CLI offer for the latest release `r`.
pub fn offer(r: &Release, current: &str, platform: Option<Platform>) -> Offer {
    if !r.newer_than(current) {
        return Offer::UpToDate;
    }
    match platform.and_then(|p| pick(r, p).ok()) {
        Some(d) => Offer::Install(d),
        None => Offer::ByHand(r.version().into()),
    }
}

/// The lower-case SHA-256 in a `.sha256` file; the name after it, when present, must be `file`.
pub fn sha256_in(text: &str, file: &str) -> Result<String> {
    let mut words = text.split_whitespace();
    let (hex, name) = (words.next().unwrap_or(""), words.next());
    let hex_ok = hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit());
    match hex_ok && name.is_none_or(|n| n.trim_start_matches('*') == file) {
        true => Ok(hex.to_ascii_lowercase()),
        false => Err(input(format!(
            "the checksum file of {file} is not readable"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_latest_tag_is_read_from_the_page_redirect_only_when_it_is_ours() {
        let ok = "HTTP/2 302 \r\nserver: github.com\r\nLocation: https://github.com/NoRoboto/fl-modman/releases/tag/v0.5.0\r\n\r\n";
        assert_eq!(tag_in_redirect(ok), Some("v0.5.0"));
        let lower = "location: https://github.com/NoRoboto/fl-modman/releases/tag/v1.2.3\n";
        assert_eq!(tag_in_redirect(lower), Some("v1.2.3"));
        let proxy = "HTTP/1.1 200 Connection established\r\nLocation: https://github.com/NoRoboto/fl-modman/releases/tag/v99.0.0\r\n\r\n";
        assert_eq!(tag_in_redirect(&format!("{proxy}{ok}")), Some("v0.5.0"));
        assert_eq!(
            tag_in_redirect(&format!("{proxy}HTTP/2 200 \r\n\r\n")),
            None
        );
        for bad in [
            "HTTP/2 200 \r\n\r\n",
            "location: https://github.com/other/fl-modman/releases/tag/v9.9.9\r\n",
            "location: https://github.com/NoRoboto/fl-modman/releases/tag/v1.2.3-rc1\r\n",
            "location: https://github.com/NoRoboto/fl-modman/releases/tag/../../evil\r\n",
            "location: https://github.com/NoRoboto/fl-modman/releases\r\n",
            "x-location: https://github.com/NoRoboto/fl-modman/releases/tag/v1.2.3\r\n",
        ] {
            assert_eq!(tag_in_redirect(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_release_known_by_tag_is_offered_only_with_this_platforms_files() {
        let name = Platform::Linux.asset_name("0.5.0");
        let both = [name.clone(), format!("{name}.sha256")];
        let d = match offer(&known("v0.5.0", &both), "0.4.4", Some(Platform::Linux)) {
            Offer::Install(d) => d,
            o => panic!("{o:?}"),
        };
        assert_eq!(d.url, format!("{DOWNLOADS}v0.5.0/{name}"));
        // Its files are missing (a future packaging): the player is sent to the page.
        let o = offer(&known("v0.5.0", &[]), "0.4.4", Some(Platform::Linux));
        assert_eq!(o, Offer::ByHand("0.5.0".into()));
        assert_eq!(
            offer(&known("v0.4.4", &both), "0.4.4", Some(Platform::Linux)),
            Offer::UpToDate
        );
    }

    /// GitHub's `releases/latest` for v0.4.3, cut to the fields read plus a few ignored ones.
    const LATEST: &str = r#"{
      "url": "https://api.github.com/repos/NoRoboto/fl-modman/releases/1",
      "html_url": "https://github.com/NoRoboto/fl-modman/releases/tag/v0.4.3",
      "tag_name": "v0.4.3", "name": "v0.4.3", "draft": false, "prerelease": false,
      "assets": [
        {"name": "fl-modman-0.4.3-windows-x86_64.zip", "size": 10845031,
         "browser_download_url": "https://github.com/NoRoboto/fl-modman/releases/download/v0.4.3/fl-modman-0.4.3-windows-x86_64.zip"},
        {"name": "fl-modman-0.4.3-windows-x86_64.zip.sha256", "size": 100,
         "browser_download_url": "https://github.com/NoRoboto/fl-modman/releases/download/v0.4.3/fl-modman-0.4.3-windows-x86_64.zip.sha256"},
        {"name": "fl-modman-0.4.3-x86_64.AppImage", "size": 11713016,
         "browser_download_url": "https://github.com/NoRoboto/fl-modman/releases/download/v0.4.3/fl-modman-0.4.3-x86_64.AppImage"},
        {"name": "fl-modman-0.4.3-x86_64.AppImage.sha256", "size": 98,
         "browser_download_url": "https://github.com/NoRoboto/fl-modman/releases/download/v0.4.3/fl-modman-0.4.3-x86_64.AppImage.sha256"}
      ]
    }"#;

    fn tagged(tag: &str) -> Release {
        let r = Release::parse(LATEST.as_bytes()).unwrap();
        Release {
            tag_name: tag.into(),
            ..r
        }
    }

    #[test]
    fn only_a_strictly_newer_published_release_counts() {
        assert_eq!(parse_version("v0.4.3"), Some([0, 4, 3]));
        assert_eq!(parse_version("0.10.0"), Some([0, 10, 0]));
        for bad in ["v0.4", "v0.4.3-rc1", "v0.4.x", "", "v+1.0.0"] {
            assert_eq!(parse_version(bad), None, "{bad}");
        }
        assert!(tagged("v0.4.4").newer_than("0.4.3"));
        assert!(
            tagged("v0.10.0").newer_than("0.9.9"),
            "numeric, not text order"
        );
        assert!(tagged("v1.0.0").newer_than("0.99.99"));
        assert!(!tagged("v0.4.3").newer_than("0.4.3"));
        assert!(!tagged("v0.4.2").newer_than("0.4.3"), "never a downgrade");
        assert!(!tagged("v0.5.0-rc1").newer_than("0.4.3"));
        assert!(!tagged("v0.5.0").newer_than("dev"));
        let draft = Release {
            draft: true,
            ..tagged("v0.5.0")
        };
        let pre = Release {
            prerelease: true,
            ..tagged("v0.5.0")
        };
        assert!(!draft.newer_than("0.4.3") && !pre.newer_than("0.4.3"));
    }

    #[test]
    fn the_latest_release_json_parses() {
        let r = Release::parse(LATEST.as_bytes()).unwrap();
        assert_eq!((r.tag_name.as_str(), r.version()), ("v0.4.3", "0.4.3"));
        assert!(!r.draft && !r.prerelease);
        assert_eq!(r.assets.len(), 4);
        assert!(Release::parse(b"{\"message\": \"Not Found\"}").is_err());
        assert!(Release::parse(b"<html>").is_err());
    }

    #[test]
    fn each_platform_picks_its_package_and_checksum() {
        let r = Release::parse(LATEST.as_bytes()).unwrap();
        let d = pick(&r, Platform::Windows).unwrap();
        assert_eq!(d.name, "fl-modman-0.4.3-windows-x86_64.zip");
        assert_eq!(d.version, "0.4.3");
        assert_eq!(
            d.url,
            format!("{DOWNLOADS}v0.4.3/fl-modman-0.4.3-windows-x86_64.zip")
        );
        assert_eq!(d.sum_url, format!("{}.sha256", d.url));
        let d = pick(&r, Platform::Linux).unwrap();
        assert_eq!(d.name, "fl-modman-0.4.3-x86_64.AppImage");
        assert_eq!(
            d.sum_url,
            format!("{DOWNLOADS}v0.4.3/fl-modman-0.4.3-x86_64.AppImage.sha256")
        );
        // A release without the checksum, or without the package, is refused.
        let mut r2 = r.clone();
        r2.assets.retain(|a| !a.name.ends_with(".AppImage.sha256"));
        assert!(pick(&r2, Platform::Linux).is_err());
        assert!(pick(&r2, Platform::Windows).is_ok());
        let mut r3 = r.clone();
        r3.assets.retain(|a| a.name.ends_with(".sha256"));
        assert!(pick(&r3, Platform::Linux).is_err());
    }

    #[test]
    fn download_urls_are_built_here_whatever_the_json_says() {
        // The answer's URLs: one leaves the release folder through `%2e%2e`, one is another site.
        let hostile = LATEST
            .replace(
                "download/v0.4.3/fl-modman-0.4.3-x86_64.AppImage\"",
                "download/v0.4.3/%2e%2e/%2e%2e/%2e%2e/%2e%2e/evil/x.AppImage\"",
            )
            .replace(
                "https://github.com/NoRoboto/fl-modman/releases/download/v0.4.3/fl-modman-0.4.3-x86_64.AppImage.sha256",
                "https://example.com/x.sha256",
            );
        assert!(hostile.contains("%2e%2e") && hostile.contains("example.com"));
        let r = Release::parse(hostile.as_bytes()).unwrap();
        let d = pick(&r, Platform::Linux).unwrap();
        assert_eq!(
            d.url,
            "https://github.com/NoRoboto/fl-modman/releases/download/v0.4.3/fl-modman-0.4.3-x86_64.AppImage"
        );
        assert_eq!(d.sum_url, format!("{}.sha256", d.url));
        assert!(allowed(&d.url) && allowed(&d.sum_url));
        // A tag that is not a version never reaches a URL.
        for tag in ["v0.4.3/../..", "v0.4.3%2f..", "latest", "v1.2.3-rc1"] {
            assert!(pick(&tagged(tag), Platform::Linux).is_err(), "{tag}");
        }
    }

    #[test]
    fn an_update_is_offered_only_for_a_newer_release_this_system_has() {
        let r = Release::parse(LATEST.as_bytes()).unwrap();
        assert_eq!(offer(&r, "0.4.3", Some(Platform::Linux)), Offer::UpToDate);
        assert_eq!(offer(&r, "0.4.3", None), Offer::UpToDate, "anywhere");
        let Offer::Install(d) = offer(&r, "0.4.2", Some(Platform::Linux)) else {
            panic!("a newer release with this system's package installs");
        };
        assert_eq!(d.name, "fl-modman-0.4.3-x86_64.AppImage");
        assert_eq!(d.version, "0.4.3");
    }

    #[test]
    fn a_newer_release_this_copy_cannot_install_is_downloaded_by_hand() {
        let r = Release::parse(LATEST.as_bytes()).unwrap();
        let by_hand = Offer::ByHand("0.4.3".into());
        // No release is built for this system.
        assert_eq!(offer(&r, "0.4.2", None), by_hand);
        // The package was renamed, or removed on purpose (docs/engine.md, "Release contract").
        let mut renamed = r.clone();
        renamed.assets[2].name = "fl-modman-0.4.3-linux-x86_64.AppImage".into();
        assert_eq!(offer(&renamed, "0.4.2", Some(Platform::Linux)), by_hand);
        assert!(matches!(
            offer(&renamed, "0.4.2", Some(Platform::Windows)),
            Offer::Install(_)
        ));
        let mut empty = r.clone();
        empty.assets.clear();
        assert_eq!(offer(&empty, "0.4.2", Some(Platform::Windows)), by_hand);
        // Its checksum file is missing.
        let mut no_sum = r.clone();
        no_sum.assets.retain(|a| !a.name.ends_with(".zip.sha256"));
        assert_eq!(offer(&no_sum, "0.4.2", Some(Platform::Windows)), by_hand);
        // Never for a release that is not newer.
        assert_eq!(offer(&empty, "0.4.3", None), Offer::UpToDate);
    }

    #[test]
    fn a_release_is_looked_up_by_its_tag() {
        assert_eq!(
            tag_url("v0.5.0").unwrap(),
            "https://api.github.com/repos/NoRoboto/fl-modman/releases/tags/v0.5.0"
        );
        assert_eq!(tag_url("0.5.0").unwrap(), tag_url("v0.5.0").unwrap());
        assert!(allowed(&tag_url("v10.20.30").unwrap()));
        for bad in [
            "latest",
            "v0.5",
            "v0.5.0-rc1",
            "v0.5.0/../../x",
            "",
            "v0.5.0?x=1",
        ] {
            assert!(tag_url(bad).is_err(), "{bad}");
        }
        // An older release, a pre-release and a draft install by tag: `pick` does not look.
        let old = Release {
            prerelease: true,
            draft: true,
            ..Release::parse(LATEST.as_bytes()).unwrap()
        };
        assert!(!old.newer_than("0.4.2"));
        assert_eq!(pick(&old, Platform::Windows).unwrap().version, "0.4.3");
    }

    #[test]
    fn only_fl_modman_urls_are_allowed() {
        assert!(allowed(&format!("{API}releases/latest")));
        assert!(allowed(&format!("{DOWNLOADS}v0.4.3/a.zip")));
        assert!(!allowed(
            "http://github.com/NoRoboto/fl-modman/releases/download/v1/a"
        ));
        assert!(!allowed(
            "https://github.com/NoRoboto/fl-modman-evil/releases/download/a"
        ));
        assert!(!allowed(&format!("{DOWNLOADS}../../other/a")));
        assert!(!allowed("file:///etc/passwd"));
    }

    #[test]
    fn checksum_files_are_read_as_sha256sum_writes_them() {
        let hex = "446fca6d025530ed1686f9c64ca36d9dddbf5450344b3877b33731671ce78431";
        let file = "fl-modman-0.4.3-windows-x86_64.zip";
        // The Windows workflow writes no newline; the AppImage script ends with one.
        assert_eq!(sha256_in(&format!("{hex}  {file}"), file).unwrap(), hex);
        let upper = format!("{}  {file}\n", hex.to_uppercase());
        assert_eq!(sha256_in(&upper, file).unwrap(), hex);
        assert_eq!(sha256_in(hex, file).unwrap(), hex);
        assert!(sha256_in(&format!("{hex}  other.zip"), file).is_err());
        assert!(sha256_in("Not Found", file).is_err());
        assert!(sha256_in(&hex[1..], file).is_err());
    }
}
