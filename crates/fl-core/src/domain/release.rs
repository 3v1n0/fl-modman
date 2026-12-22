//! The update channel's model: fl-modman releases on GitHub, the version in a tag, the
//! `releases/latest` answer and the package each platform installs. The download and the file
//! swap are in `adapters::update`.

use serde::Deserialize;

use crate::error::{Result, input};

/// The only URLs the update channel fetches start with one of these.
pub const API: &str = "https://api.github.com/repos/NoRoboto/fl-modman/";
pub const DOWNLOADS: &str = "https://github.com/NoRoboto/fl-modman/releases/download/";
/// Where a player downloads a release by hand.
pub const PAGE: &str = "https://github.com/NoRoboto/fl-modman/releases/latest";

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Asset {
    pub name: String,
    #[serde(rename = "browser_download_url")]
    pub url: String,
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

    /// A published release (not a draft nor a pre-release) strictly newer than `current`: an
    /// older or unreadable tag never counts, so an update never downgrades.
    pub fn newer_than(&self, current: &str) -> bool {
        let (latest, current) = (parse_version(&self.tag_name), parse_version(current));
        !self.draft && !self.prerelease && matches!((latest, current), (Some(l), Some(c)) if l > c)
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

    /// The package's file name in release `version` (as `.github/workflows` and
    /// `scripts/build-appimage.sh` name it).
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

/// The package for `platform` in `r` and its `.sha256` file, both release downloads.
pub fn pick(r: &Release, platform: Platform) -> Result<(Asset, Asset)> {
    let name = platform.asset_name(r.version());
    let find = |n: &str| {
        let a = r.assets.iter().find(|a| a.name == n).cloned();
        let a = a.ok_or_else(|| input(format!("release {} has no {n}", r.tag_name)))?;
        match a.url.starts_with(DOWNLOADS) && allowed(&a.url) {
            true => Ok(a),
            false => Err(input(format!(
                "refusing {}: not a fl-modman release download",
                a.url
            ))),
        }
    };
    Ok((find(&name)?, find(&format!("{name}.sha256"))?))
}

/// What the GUI and the CLI offer: `None` when `r` is not newer than `current`, else the package
/// for `platform` and its checksum file; an error when no release is built for this system or
/// `r` lacks the package.
pub fn offer(
    r: &Release,
    current: &str,
    platform: Option<Platform>,
) -> Result<Option<(Asset, Asset)>> {
    if !r.newer_than(current) {
        return Ok(None);
    }
    let platform = platform.ok_or_else(|| input("no release is built for this system"))?;
    pick(r, platform).map(Some)
}

/// The lower-case SHA-256 in a `.sha256` file (`<hex>  <file name>`, as `sha256sum` writes
/// it); the name, when present, must be `file`.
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
        let (pkg, sum) = pick(&r, Platform::Windows).unwrap();
        assert_eq!(pkg.name, "fl-modman-0.4.3-windows-x86_64.zip");
        assert_eq!(sum.name, "fl-modman-0.4.3-windows-x86_64.zip.sha256");
        let (pkg, sum) = pick(&r, Platform::Linux).unwrap();
        assert_eq!(pkg.name, "fl-modman-0.4.3-x86_64.AppImage");
        assert!(
            sum.url
                .ends_with("/v0.4.3/fl-modman-0.4.3-x86_64.AppImage.sha256")
        );
        // A release without the checksum is refused, as is a package hosted elsewhere.
        let mut r2 = r.clone();
        r2.assets.retain(|a| !a.name.ends_with(".AppImage.sha256"));
        assert!(pick(&r2, Platform::Linux).is_err());
        let mut r3 = r.clone();
        r3.assets[2].url = "https://example.com/fl-modman-0.4.3-x86_64.AppImage".into();
        assert!(pick(&r3, Platform::Linux).is_err());
        assert!(pick(&r3, Platform::Windows).is_ok());
    }

    #[test]
    fn an_update_is_offered_only_for_a_newer_release_this_system_has() {
        let r = Release::parse(LATEST.as_bytes()).unwrap();
        assert_eq!(offer(&r, "0.4.3", Some(Platform::Linux)).unwrap(), None);
        assert_eq!(
            offer(&r, "0.4.3", None).unwrap(),
            None,
            "up to date anywhere"
        );
        let (pkg, sum) = offer(&r, "0.4.2", Some(Platform::Linux)).unwrap().unwrap();
        assert_eq!(pkg.name, "fl-modman-0.4.3-x86_64.AppImage");
        assert_eq!(sum.name, "fl-modman-0.4.3-x86_64.AppImage.sha256");
        assert!(
            offer(&r, "0.4.2", None).is_err(),
            "no package for this system"
        );
        let mut r2 = r.clone();
        r2.assets.clear();
        assert!(offer(&r2, "0.4.2", Some(Platform::Windows)).is_err());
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
