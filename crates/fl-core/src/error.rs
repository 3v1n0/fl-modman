use std::path::PathBuf;

/// Input, manifest or I/O errors.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{path}: {source}")]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("{path}: invalid TOML: {source}{}", newer_hint(source))]
    Toml {
        path: PathBuf,
        source: toml::de::Error,
    },
    #[error("{path}: invalid JSON: {source}")]
    Json {
        path: PathBuf,
        source: serde_json::Error,
    },
    #[error("invalid path {0:?}: {1}")]
    Path(String, &'static str),
    #[error("{0}")]
    Manifest(String),
    #[error("{0}")]
    Input(String),
    /// Files changed outside fl-modman since the last apply (grilling Q9).
    #[error(
        "{} file(s) changed outside fl-modman:\n  {}\nrun `fl-modman accept-drift` \
         (keep them as the new base) or `fl-modman restore`",
        .0.len(), .0[..(.0.len().min(50))].join("\n  ")
    )]
    Drift(Vec<String>),
    /// Import could not tell the mod root: the candidate roots and their types.
    #[error(
        "cannot tell the mod root (candidates: {}); re-run with --root <path in the archive> (repeat it for parts of one mod)",
        .0.iter().map(|(r, k)| format!("{r} ({k:?})")).collect::<Vec<_>>().join(", ")
    )]
    AmbiguousRoot(Vec<(String, crate::kinds::Kind)>),
    /// Import found one candidate root, but other content beside it would be left out.
    #[error(
        "only {} looks like a mod root, but importing it would leave out: {}; re-run with \
         --root <path in the archive> (repeat it for each part of a multi-part mod) or \
         --manifest <mod.toml> that names every file",
        .0, .1.join(", ")
    )]
    PartialRoot(String, Vec<String>),
    /// Import found nothing that looks like a mod: what the archive holds (the first entries).
    #[error(
        "no mod content recognised in the archive (it holds: {}); if it is a mod, re-run with \
         --type livecpk|lua|stadium|download|loose (and --root <path in the archive>); \
         catalog/EXCLUDED.md lists mods fl-modman cannot install",
        .0.join(", ")
    )]
    NoModContent(Vec<String>),
    /// Import of a stadium without a team.
    #[error("a stadium needs --team <id>[,<slot>]")]
    NeedsTeam,
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

pub fn input(msg: impl Into<String>) -> Error {
    Error::Input(msg.into())
}

pub(crate) fn io(path: impl Into<PathBuf>) -> impl FnOnce(std::io::Error) -> Error {
    let path = path.into();
    move |source| Error::Io { path, source }
}

/// `mod.toml` refuses unknown fields; one usually means a manifest for a newer release.
fn newer_hint(e: &toml::de::Error) -> &'static str {
    if e.message().starts_with("unknown field") {
        "\nthis file may be written for a newer fl-modman; update fl-modman"
    } else {
        ""
    }
}
