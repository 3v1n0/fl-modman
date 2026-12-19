//! The pure parts of the My mods board: what changed since the last apply (the substitution
//! board), how big the tokens can be for the pitch to hold them all, and the short names.

/// The mods switched off, switched on and moved since the applied generation.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Changes {
    pub off: Vec<String>,
    pub on: Vec<String>,
    pub moved: Vec<String>,
}

impl Changes {
    pub fn count(&self) -> usize {
        self.off.len() + self.on.len() + self.moved.len()
    }
}

/// Compares the enabled list (in order) with the mods the last generation applied. A mod counts
/// as moved when, among the mods in both lists, it no longer sits after the same mods: the ones
/// it passed, not the ones that shifted to make room.
pub fn changes(enabled: &[String], applied: &[String]) -> Changes {
    let off = applied
        .iter()
        .filter(|m| !enabled.contains(m))
        .cloned()
        .collect();
    let on = enabled
        .iter()
        .filter(|m| !applied.contains(m))
        .cloned()
        .collect();
    let now: Vec<&String> = enabled.iter().filter(|m| applied.contains(m)).collect();
    let was: Vec<&String> = applied.iter().filter(|m| enabled.contains(m)).collect();
    // The mods outside a longest common subsequence of the two orders are the ones moved; on a
    // tie (two mods swapped) the one now higher in the list counts as moved.
    let keep = lcs(&was, &now);
    let moved = now
        .iter()
        .filter(|m| !keep.contains(m))
        .map(|m| m.to_string())
        .collect();
    Changes { off, on, moved }
}

fn lcs<'a>(a: &[&'a String], b: &[&'a String]) -> Vec<&'a String> {
    let mut t = vec![vec![0usize; b.len() + 1]; a.len() + 1];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            t[i][j] = if a[i] == b[j] {
                t[i + 1][j + 1] + 1
            } else {
                t[i + 1][j].max(t[i][j + 1])
            };
        }
    }
    let (mut i, mut j, mut out) = (0, 0, Vec::new());
    while i < a.len() && j < b.len() {
        if a[i] == b[j] {
            out.push(a[i]);
            (i, j) = (i + 1, j + 1);
        } else if t[i + 1][j] > t[i][j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    out
}

/// Token sizes for the pitch: the diameter, the width of a token's cell and how many tokens a
/// line shows before its "+N" (`usize::MAX` when all fit).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fit {
    pub d: f32,
    pub cell: f32,
    pub cap: usize,
}

pub const MAX_TOKEN: f32 = 34.0;
pub const MIN_TOKEN: f32 = 18.0;
const GAP: f32 = 8.0;
/// The name under a token.
const LABEL: f32 = 14.0;

/// The largest token from [`MAX_TOKEN`] down to [`MIN_TOKEN`] whose lines (`groups`: tokens per
/// line, a line wrapping as needed) all fit `w` x `h`; past the smallest, each line keeps as
/// many tokens as its share of the height holds and ends in "+N".
pub fn fit(groups: &[usize], w: f32, h: f32) -> Fit {
    let cell = |d: f32| (d + 18.0).max(d * 1.9);
    let per_row = |c: f32| (((w + GAP) / (c + GAP)).floor() as usize).max(1);
    let mut d = MAX_TOKEN;
    while d >= MIN_TOKEN {
        let rows: usize = groups.iter().map(|g| g.div_ceil(per_row(cell(d)))).sum();
        if rows as f32 * (d + LABEL + GAP) <= h {
            return Fit {
                d,
                cell: cell(d),
                cap: usize::MAX,
            };
        }
        d -= 2.0;
    }
    let c = cell(MIN_TOKEN);
    let lines = groups.iter().filter(|g| **g > 0).count().max(1);
    let rows_each = ((h / (MIN_TOKEN + LABEL + GAP)) as usize / lines).max(1);
    Fit {
        d: MIN_TOKEN,
        cell: c,
        cap: per_row(c) * rows_each,
    }
}

/// A token's name: the id without its version and without the words every mod repeats.
pub fn short(id: &str) -> String {
    let mut s = id.to_string();
    // A trailing version: -v1-2, -0-21, -1.7.1
    while let Some(i) = s.rfind('-') {
        let tail = &s[i + 1..];
        let numeric = tail
            .trim_start_matches('v')
            .chars()
            .all(|c| c.is_ascii_digit() || c == '.');
        if numeric && !tail.trim_start_matches('v').is_empty() {
            s.truncate(i);
        } else {
            break;
        }
    }
    for w in ["-screen", "-server", "-mod", "-extracted", "-attempt"] {
        s = s.replace(w, "");
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(xs: &[&str]) -> Vec<String> {
        xs.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn changes_name_what_went_off_on_and_moved() {
        let applied = v(&["a", "b", "c", "d"]);
        // c switched off, e switched on, d moved above b (a and b only shifted).
        let now = v(&["a", "d", "b", "e"]);
        let c = changes(&now, &applied);
        assert_eq!(c.off, v(&["c"]));
        assert_eq!(c.on, v(&["e"]));
        assert_eq!(c.moved, v(&["d"]));
        assert_eq!(c.count(), 3);
        assert_eq!(changes(&applied, &applied), Changes::default());
    }

    #[test]
    fn fit_shrinks_tokens_then_caps_lines() {
        let (w, h) = (380.0, 300.0);
        // 15 mods over three lines: full size.
        let f15 = fit(&[4, 7, 4], w, h);
        assert_eq!((f15.d, f15.cap), (MAX_TOKEN, usize::MAX));
        // 40: smaller, every token still shown.
        let f40 = fit(&[10, 18, 12], w, h);
        assert!(
            f40.d < MAX_TOKEN && f40.d >= MIN_TOKEN && f40.cap == usize::MAX,
            "{f40:?}"
        );
        // 80: the smallest size, and each line capped (the rest becomes "+N").
        let f80 = fit(&[20, 36, 24], w, h);
        assert_eq!(f80.d, MIN_TOKEN);
        assert!(f80.cap < 36, "{f80:?}");
    }

    #[test]
    fn short_names_drop_versions_and_filler_words() {
        assert_eq!(short("pre-match-screen-1st-attempt"), "pre-match-1st");
        assert_eq!(short("advanced-stats-server-v1-2"), "advanced-stats");
        assert_eq!(short("halfcinematics-0-1"), "halfcinematics");
        assert_eq!(short("pes-2021-handball-mod-v0-21"), "pes-2021-handball");
        assert_eq!(short("refcam"), "refcam");
    }
}
