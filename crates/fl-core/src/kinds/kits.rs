//! A team's kit folder (`order.ini`, `p1/`, `g1/`) → `@kits/<team>/` + its kit map row.

use super::*;
use crate::codec::map_teams::normalize_key;

pub struct Kits;

impl ModKind for Kits {
    /// The kit server lists a team's kits in `order.ini` and `gk_order.ini`.
    fn detect(&self, top: &Listing) -> u8 {
        let order = |f: &String| ["order.ini", "gk_order.ini"].contains(&lower(f).as_str());
        if top.files.iter().any(order) && !top.dirs.is_empty() { 25 } else { 0 }
    }

    fn contribute(&self, root: &Root) -> Contribution {
        let dir = format!("kits/{}", folder_name(root.name));
        let to = format!("@{dir}/");
        folder(root, &dir, &to, |m| {
            let id = team(root)?;
            m.kit_map = vec![format!("{id}, \"{}\"", folder_name(root.name))];
            Ok(())
        })
    }

    fn describe(&self) -> &'static str {
        "Kits"
    }
}

fn lower(name: &str) -> String {
    name.to_ascii_lowercase()
}

/// `name` in plain ASCII: the kit server reads the map with the system's code page.
fn folder_name(name: &str) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || " -_.".contains(c);
    let name: String = name.chars().map(|c| if plain(c) { c } else { '_' }).collect();
    name.trim_matches([' ', '.']).to_string()
}

/// The team id: `--team`, else the one most texture names carry (`u0197p1.ftex`).
fn team(root: &Root) -> Result<String> {
    if let Some(team) = root.team {
        return stadium::team_id(None, team.trim());
    }
    let mut count = std::collections::BTreeMap::new();
    for f in root.files {
        let name = lower(f.rsplit('/').next().unwrap_or(f));
        let id = name.strip_prefix('u').and_then(|n| n.get(..4).zip(n.get(4..5)));
        if let Some((id, kit)) = id.filter(|(id, _)| id.bytes().all(|b| b.is_ascii_digit()))
            && ["p", "g"].contains(&kit)
        {
            *count.entry(normalize_key(id)).or_insert(0) += 1;
        }
    }
    let id = count.into_iter().rev().max_by_key(|c| c.1).map(|c| c.0);
    let name = root.name;
    id.ok_or_else(|| input(format!("cannot tell the team of the kits in {name:?}: pass --team <id>")))
}
