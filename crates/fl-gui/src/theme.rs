//! The matchday look (design/mocks/c4-combo): bundled Barlow faces, a stadium photograph behind a
//! scrim, the score bug and the pad glyphs of the legend.

use std::sync::Arc;

use eframe::egui::{
    Color32, ColorImage, Context, FontData, FontDefinitions, FontFamily, FontId, LayerId, Mesh,
    Painter, Pos2, Rect, Shape, Stroke, TextureHandle, TextureOptions, Ui, pos2, vec2,
};

use crate::ui::{ACCENT_INK, MUTED, OFF, ON, SCRIM, SCRIM2, TEXT};

/// The bundled backgrounds: name, credit (author, licence) and the JPEG. Credits and sources
/// are in `assets/backgrounds/CREDITS.md`.
pub const BACKGROUNDS: [(&str, &str, &[u8]); 4] = [
    (
        "London 2012",
        "cdephotos, CC BY 2.0",
        include_bytes!("../assets/backgrounds/london.jpg"),
    ),
    (
        "Peninsula Stadium",
        "Emessem T, CC BY-SA 4.0",
        include_bytes!("../assets/backgrounds/peninsula.jpg"),
    ),
    (
        "Roosevelt Stadium",
        "JonRidinger, CC BY 3.0",
        include_bytes!("../assets/backgrounds/roosevelt.jpg"),
    ),
    (
        "Champasak Stadium",
        "AddedUpdatePoster, CC0",
        include_bytes!("../assets/backgrounds/champasak.jpg"),
    ),
];

/// Where the GUI keeps its own choices: `$XDG_CONFIG_HOME` or `~/.config` on Linux,
/// `%APPDATA%` on Windows, under `fl-modman/background`.
fn choice_file() -> Option<std::path::PathBuf> {
    choice("background")
}

fn choice(name: &str) -> Option<std::path::PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .or_else(|| std::env::var_os("APPDATA"))
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::home_dir().map(|h| h.join(".config")))?;
    Some(base.join("fl-modman").join(name))
}

/// The background picked last time (by name, so a reordered list keeps it), else the first.
pub fn saved_background() -> usize {
    let name = choice_file()
        .and_then(|f| std::fs::read_to_string(f).ok())
        .unwrap_or_default();
    BACKGROUNDS
        .iter()
        .position(|b| b.0 == name.trim())
        .unwrap_or(0)
}

/// Keeps background `i` for the next start; a failure to write only loses the choice.
pub fn save_background(i: usize) {
    if let Some(f) = choice_file() {
        let _ = f.parent().map(std::fs::create_dir_all);
        let _ = std::fs::write(f, BACKGROUNDS[i % BACKGROUNDS.len()].0);
    }
}

/// The palette picked last time (by name), else the first.
pub fn saved_palette() -> usize {
    let name = choice("palette")
        .and_then(|f| std::fs::read_to_string(f).ok())
        .unwrap_or_default();
    crate::ui::PALETTES
        .iter()
        .position(|p| p.name == name.trim())
        .unwrap_or(0)
}

/// Keeps palette `i` for the next start.
pub fn save_palette(i: usize) {
    if let Some(f) = choice("palette") {
        let _ = f.parent().map(std::fs::create_dir_all);
        let _ = std::fs::write(f, crate::ui::PALETTES[i % crate::ui::PALETTES.len()].name);
    }
}

/// The workspace opened last time, if it still is one: the only one fl-modman opens without
/// asking (a workspace found by detection, e.g. on a USB stick, is confirmed first).
pub fn saved_workspace() -> Option<std::path::PathBuf> {
    let dir = std::fs::read_to_string(choice("workspace")?).ok()?;
    let dir = std::path::PathBuf::from(dir.trim());
    dir.join("state.toml").is_file().then_some(dir)
}

/// Keeps `dir` as the workspace to open next time; a failure only loses the choice.
pub fn save_workspace(dir: &std::path::Path) {
    if let Some(f) = choice("workspace") {
        let _ = f.parent().map(std::fs::create_dir_all);
        let _ = std::fs::write(f, dir.to_string_lossy().as_bytes());
    }
}

/// The folder the Add mod picker was in last time, if it still exists.
pub fn saved_folder() -> Option<std::path::PathBuf> {
    folder_in(&choice("add-folder")?)
}

/// Keeps `dir` as the Add mod picker's folder for the next start.
pub fn save_folder(dir: &std::path::Path) {
    if let Some(f) = choice("add-folder") {
        write_folder(&f, dir);
    }
}

fn folder_in(file: &std::path::Path) -> Option<std::path::PathBuf> {
    let text = std::fs::read_to_string(file).ok()?;
    let dir = std::path::PathBuf::from(text.trim_end_matches(['\r', '\n']));
    dir.is_dir().then_some(dir)
}

/// A failure to write only loses the choice.
fn write_folder(file: &std::path::Path, dir: &std::path::Path) {
    let _ = file.parent().map(std::fs::create_dir_all);
    let _ = std::fs::write(file, dir.to_string_lossy().as_bytes());
}

/// "Check for new versions at start": on unless it was turned off.
pub fn saved_update_check() -> bool {
    let text = choice("update-check").and_then(|f| std::fs::read_to_string(f).ok());
    text.is_none_or(|t| t.trim() != "off")
}

pub fn save_update_check(on: bool) {
    if let Some(f) = choice("update-check") {
        let _ = f.parent().map(std::fs::create_dir_all);
        let _ = std::fs::write(f, if on { "on" } else { "off" });
    }
}

/// The version the player answered "Later" to: the update question is not repeated for it.
pub fn saved_declined_update() -> Option<String> {
    let text = std::fs::read_to_string(choice("update-declined")?).ok()?;
    Some(text.trim().to_owned()).filter(|v| !v.is_empty())
}

pub fn save_declined_update(version: &str) {
    if let Some(f) = choice("update-declined") {
        let _ = f.parent().map(std::fs::create_dir_all);
        let _ = std::fs::write(f, version);
    }
}

/// Heads, tabs, numbers: Barlow Semi Condensed Bold.
pub fn display(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("display".into()))
}

/// Names and labels: Barlow SemiBold.
pub fn semi(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semi".into()))
}

/// Barlow for body text, with egui's own fonts kept as fallbacks for the symbols (◀ ▶ ⚠).
pub fn fonts(ctx: &Context) {
    let mut f = FontDefinitions::default();
    let faces = [
        (
            "barlow",
            &include_bytes!("../assets/fonts/Barlow-Regular.ttf")[..],
        ),
        (
            "barlow-semi",
            &include_bytes!("../assets/fonts/Barlow-SemiBold.ttf")[..],
        ),
        (
            "barlow-display",
            &include_bytes!("../assets/fonts/BarlowSemiCondensed-Bold.ttf")[..],
        ),
    ];
    for (name, bytes) in faces {
        f.font_data
            .insert(name.into(), Arc::new(FontData::from_static(bytes)));
    }
    let fallbacks = f.families[&FontFamily::Proportional].clone();
    let family = |first: &str| [vec![first.to_string()], fallbacks.clone()].concat();
    f.families
        .insert(FontFamily::Proportional, family("barlow"));
    f.families
        .insert(FontFamily::Name("semi".into()), family("barlow-semi"));
    f.families
        .insert(FontFamily::Name("display".into()), family("barlow-display"));
    ctx.set_fonts(f);
}

/// The background photograph, decoded on first use and when the choice changes.
#[derive(Default)]
pub struct Backdrop {
    tex: Option<(usize, TextureHandle)>,
}

impl Backdrop {
    /// Paints background `index` over the whole window, cropped to cover it, under a scrim
    /// that darkens towards the bottom.
    pub fn paint(&mut self, ctx: &Context, index: usize) {
        let index = index % BACKGROUNDS.len();
        if self.tex.as_ref().is_none_or(|t| t.0 != index) {
            self.tex = decode(BACKGROUNDS[index].2).map(|img| {
                (
                    index,
                    ctx.load_texture("backdrop", img, TextureOptions::LINEAR),
                )
            });
        }
        let painter = ctx.layer_painter(LayerId::background());
        let screen = ctx.content_rect();
        painter.rect_filled(screen, 0.0, crate::ui::BACKGROUND);
        if let Some((_, tex)) = &self.tex {
            painter.image(
                tex.id(),
                screen,
                cover(tex.size_vec2(), screen.size()),
                Color32::WHITE,
            );
        }
        scrim(&painter, screen);
    }
}

fn decode(bytes: &[u8]) -> Option<ColorImage> {
    let img = image::load_from_memory_with_format(bytes, image::ImageFormat::Jpeg).ok()?;
    let rgba = img.to_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    Some(ColorImage::from_rgba_unmultiplied(size, rgba.as_raw()))
}

/// The UV rect that crops an image of `img` size to cover `area`, centred, a little high.
pub fn cover(img: eframe::egui::Vec2, area: eframe::egui::Vec2) -> Rect {
    let (ia, aa) = (img.x / img.y, area.x / area.y);
    let (w, h) = if ia > aa {
        (aa / ia, 1.0)
    } else {
        (1.0, ia / aa)
    };
    let (x0, y0) = ((1.0 - w) / 2.0, (1.0 - h) * 0.35);
    Rect::from_min_size(pos2(x0, y0), vec2(w, h))
}

/// A vertical gradient: the scrim to 55 % of the height, then darker to the bottom.
fn scrim(painter: &Painter, r: Rect) {
    let mut mesh = Mesh::default();
    let mid = r.top() + r.height() * 0.55;
    for (y, c) in [(r.top(), SCRIM), (mid, SCRIM), (r.bottom(), SCRIM2)] {
        mesh.colored_vertex(pos2(r.left(), y), c);
        mesh.colored_vertex(pos2(r.right(), y), c);
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(1, 3, 2);
    mesh.add_triangle(2, 3, 4);
    mesh.add_triangle(3, 5, 4);
    painter.add(Shape::mesh(mesh));
}

/// A plate with a cut lower-right corner (and a cut lower-left when `lead_cut`), the shape of
/// the score bug and the list strips.
pub fn plate(painter: &Painter, r: Rect, fill: Color32, cut: f32, lead_cut: bool) {
    let lead = if lead_cut { cut } else { 0.0 };
    let pts = vec![
        pos2(r.left() + lead, r.top()),
        r.right_top(),
        pos2(r.right() - cut, r.bottom()),
        r.left_bottom(),
    ];
    painter.add(Shape::convex_polygon(pts, fill, Stroke::NONE));
}

/// The score bug: the wordmark, the on and off counts and the applied generation.
pub fn bug(ui: &mut Ui, on: usize, off: usize, generation: Option<u32>) {
    const H: f32 = 36.0;
    const CUT: f32 = 14.0;
    let painter = ui.painter().clone();
    let at = ui.cursor().min;
    let mut x = at.x;
    let mut segment = |parts: &[(String, Color32, FontId)], fill: Color32, lead: bool| {
        let galleys: Vec<_> = parts
            .iter()
            .map(|(t, c, f)| painter.layout_no_wrap(t.clone(), f.clone(), *c))
            .collect();
        let gap = 6.0;
        let text_w: f32 =
            galleys.iter().map(|g| g.size().x).sum::<f32>() + gap * (galleys.len() as f32 - 1.0);
        let w = text_w + 2.0 * 14.0 + CUT + if lead { CUT } else { 0.0 };
        let r = Rect::from_min_size(pos2(x - if lead { CUT } else { 0.0 }, at.y), vec2(w, H));
        plate(&painter, r, fill, CUT, lead);
        let mut tx = r.left() + 14.0 + if lead { CUT } else { 0.0 };
        for g in galleys {
            let y = r.center().y - g.size().y / 2.0;
            let w = g.size().x;
            painter.galley(pos2(tx, y), g, TEXT);
            tx += w + gap;
        }
        x = r.right();
    };
    segment(
        &[("fl-modman".into(), ACCENT_INK, display(20.0))],
        TEXT,
        false,
    );
    let score = [
        (on.to_string(), ON, display(20.0)),
        ("on".into(), MUTED, display(15.0)),
        (off.to_string(), OFF, display(20.0)),
        ("off".into(), MUTED, display(15.0)),
    ];
    segment(&score, crate::ui::plate(), true);
    let generation = generation.map_or("No apply yet".into(), |g| format!("Gen {g}"));
    segment(
        &[(generation, TEXT, display(20.0))],
        crate::ui::panel_hi(),
        true,
    );
    ui.allocate_rect(
        Rect::from_min_max(at, pos2(x, at.y + H)),
        eframe::egui::Sense::hover(),
    );
}

/// A pad glyph: a ring in the button's colour around its name (A, B, Y, X, Start, L1…).
pub fn glyph(painter: &Painter, center: Pos2, label: &str, color: Color32, size: f32) -> Rect {
    let font = display(size * 0.55);
    let g = painter.layout_no_wrap(label.to_owned(), font, color);
    let w = (g.size().x + size * 0.5).max(size);
    let r = Rect::from_center_size(center, vec2(w, size));
    let radius = if label.len() > 1 { 5.0 } else { size / 2.0 };
    painter.rect_stroke(
        r,
        radius,
        Stroke::new(1.5, color),
        eframe::egui::StrokeKind::Inside,
    );
    painter.galley(r.center() - g.size() / 2.0, g, color);
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cover_crops_the_long_side_and_keeps_the_short_one() {
        // A 3:2 photo on a 16:9 screen: full width, a band of the height.
        let uv = cover(vec2(1600.0, 1066.0), vec2(1920.0, 1080.0));
        assert!((uv.width() - 1.0).abs() < 1e-6);
        assert!(uv.height() < 1.0 && uv.min.y > 0.0);
        // A panorama on 16:10: full height, a centred band of the width.
        let uv = cover(vec2(1920.0, 894.0), vec2(1280.0, 800.0));
        assert!((uv.height() - 1.0).abs() < 1e-6);
        assert!((uv.center().x - 0.5).abs() < 1e-6);
    }

    #[test]
    fn the_add_folder_is_remembered_while_it_exists() {
        let root = std::env::temp_dir().join(format!("fl-gui-folder-{}", std::process::id()));
        let (file, dir) = (root.join("cfg/add-folder"), root.join("My Mods"));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(folder_in(&file), None, "nothing saved yet");
        write_folder(&file, &dir);
        assert_eq!(folder_in(&file), Some(dir.clone()));
        std::fs::remove_dir(&dir).unwrap();
        assert_eq!(folder_in(&file), None, "gone: the default is used");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn every_background_decodes() {
        for (name, _, bytes) in BACKGROUNDS {
            let img = decode(bytes).unwrap_or_else(|| panic!("{name} does not decode"));
            assert!(img.size[0] >= 1280, "{name}");
        }
    }
}
