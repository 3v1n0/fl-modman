use std::path::PathBuf;

use crate::workspace::import::printable;

/// One thing the player can pick when import cannot tell the mod root.
#[derive(Debug, Clone, PartialEq)]
pub struct Choice {
    /// The folder to pass as `--root`: a mod root, or the folder of a whole Sider layout.
    pub root: String,
    pub kinds: Vec<&'static str>,
    /// Whether it replaces the same game files as another choice: variants, pick one.
    pub variant: bool,
}

/// The teams a stadium's name points at, as the end of the needs-team message.
fn likely(teams: &[crate::codec::map_teams::Team]) -> String {
    let team = |t: &crate::codec::map_teams::Team| {
        format!("{} ({}, {})", printable(&t.name), t.id, printable(t.home()))
    };
    let teams: Vec<_> = teams.iter().map(team).collect();
    match teams.is_empty() {
        true => String::new(),
        false => format!("; its name points at: {}", teams.join("; ")),
    }
}

/// The message of an ambiguous root: the candidates, and the variants among the choices.
fn ambiguous(roots: &[(String, crate::kinds::Kind)], choices: &[Choice]) -> String {
    let list = |r: &(String, crate::kinds::Kind)| format!("{} ({:?})", printable(&r.0), r.1);
    let list: Vec<_> = roots.iter().map(list).collect();
    let variants: Vec<_> = choices.iter().filter(|c| c.variant).collect();
    let variants: Vec<_> = variants.iter().map(|c| printable(&c.root)).collect();
    let pick = match variants.is_empty() {
        true => String::new(),
        false => format!(
            "; these replace the same files, so pick one: {}",
            variants.join(", ")
        ),
    };
    format!(
        "cannot tell the mod root (candidates: {}); re-run with --root <path in the archive> \
         (repeat it to install several as one mod){pick}",
        list.join(", ")
    )
}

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
    #[error("{}", ambiguous(candidates, choices))]
    AmbiguousRoot {
        candidates: Vec<(String, crate::kinds::Kind)>,
        choices: Vec<Choice>,
    },
    /// Import found one candidate root, but other content beside it would be left out.
    #[error(
        "only {} looks like a mod root, but importing it would leave out: {}; re-run with \
         --root <path in the archive> (repeat it for each part of a multi-part mod) or \
         --manifest <mod.toml> that names every file",
        printable(.0), printable(&.1.join(", "))
    )]
    PartialRoot(String, Vec<String>),
    /// Import found nothing that looks like a mod: what the archive holds (the first entries).
    #[error(
        "no mod content recognised in the archive (it holds: {}); if it is a mod, re-run with \
         --type livecpk|lua|stadium|download|loose (and --root <path in the archive>); \
         catalog/EXCLUDED.md lists mods fl-modman cannot install",
        printable(&.0.join(", "))
    )]
    NoModContent(Vec<String>),
    /// Import of a stadium without a team.
    #[error("a stadium needs --team <id>[,<slot>]{}", likely(.0))]
    NeedsTeam(Vec<crate::codec::map_teams::Team>),
    /// Import of kits whose texture names carry no team id.
    #[error("cannot tell the team of these kits: pass --team <id or name>{}", likely(.0))]
    NeedsKitTeam(Vec<crate::codec::map_teams::Team>),
    /// Import of a stadium whose team has no row to take the stadium slot from.
    #[error("team {0} has no base row: use --team {0},<slot>")]
    NeedsSlot(String),
    /// Import of a known file that is already mod `id` of the list (`on`: enabled).
    #[error("{name} {version} is already {}", match on {
        true => format!("installed ({id}). Nothing to do."),
        false => format!("in your list, switched off ({id}). Switch it on instead of importing it again."),
    })]
    AlreadyInstalled {
        name: String,
        version: String,
        id: String,
        on: bool,
    },
    /// Import of a known file while mod `id`, another version (`have`) of the same mod, is on.
    #[error(
        "You have {name} {have} ({id}). This file is {name} {new}. To replace it, switch {id} \
         off and add this file again."
    )]
    OtherVersion {
        name: String,
        have: String,
        new: String,
        id: String,
    },
    /// Import of an unknown file with the name or files of mod `id`, a known mod that is on.
    #[error(
        "This may be a newer {name} that fl-modman does not know yet: it has the same name or \
         files as {name} {have} ({id}), which you have. To replace it, switch {id} off and add this file \
         again."
    )]
    MaybeNewer {
        name: String,
        have: String,
        id: String,
    },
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
