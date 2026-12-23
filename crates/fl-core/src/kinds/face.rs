//! Player faces by id (`<id>/#Win/face.fpk`) → the `Faces` livecpk folder + its `cpk.root`.

use super::*;

pub struct Face;

/// Where the game reads a real player's face from, by player id.
const REAL: &str = "@livecpk/Faces/Asset/model/character/face/real/";

impl ModKind for Face {
    /// Only folders named by a player id, one of them with the `#Win` folder of a face.
    fn detect(&self, top: &Listing) -> u8 {
        let id = |d: &String| (2..=7).contains(&d.len()) && d.bytes().all(|b| b.is_ascii_digit());
        let face = |d: &String| (top.below)(d).iter().any(|n| n.eq_ignore_ascii_case("#Win"));
        let ids = top.files.is_empty() && !top.dirs.is_empty() && top.dirs.iter().all(id);
        if ids && top.dirs.iter().any(face) { 25 } else { 0 }
    }

    fn contribute(&self, root: &Root) -> Contribution {
        folder(root, "faces", REAL, |m| {
            m.cpk_root = vec![r".\livecpk\Faces".into()];
            Ok(())
        })
    }

    fn describe(&self) -> &'static str {
        "Faces"
    }
}
