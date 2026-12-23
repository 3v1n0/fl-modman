//! The design system: tokens (spacing, text sizes, colours, one radius, the focus ring) and the
//! only components the screens draw with. Handheld-first: a 7" 1080p screen at arm's length,
//! driven by a gamepad; the hint bar lists the real controls, so no screen explains them.

use eframe::egui::{
    Align, Button, Color32, Context, FontId, Frame, Label, Layout, Margin, Rect, Response,
    RichText, ScrollArea, Sense, Stroke, TextStyle, Ui, UiBuilder, Visuals, pos2, vec2,
};

use crate::input::Action;
use crate::nav::Nav;

pub const S1: f32 = 8.0;
pub const S2: f32 = 16.0;
pub const S3: f32 = 24.0;
pub const S4: f32 = 32.0;

pub const TITLE: f32 = 26.0;
pub const BODY: f32 = 20.0;
pub const HINT: f32 = 16.0;

// Matchday palette (design/mocks/c4-combo, OKLCH converted to sRGB).
pub const BACKGROUND: Color32 = Color32::from_rgb(4, 13, 28);
/// The primary fill (white pill) and the text on it.
pub const ACCENT: Color32 = Color32::from_rgb(240, 246, 252);
pub const ACCENT_INK: Color32 = Color32::from_rgb(7, 44, 115);
pub const WARNING: Color32 = Color32::from_rgb(245, 174, 57);
pub const MUTED: Color32 = Color32::from_rgb(149, 167, 186);
/// Body text (near white).
pub const TEXT: Color32 = Color32::from_rgb(240, 246, 252);
pub const TEXT2: Color32 = Color32::from_rgb(197, 211, 225);
pub const ON: Color32 = Color32::from_rgb(75, 201, 87);
pub const OFF: Color32 = Color32::from_rgb(255, 100, 95);
/// A look: the glass of panels, the plates, the chalkboard and the focus colour. The backdrop
/// photograph and the kind colours stay the same in every palette.
pub struct Palette {
    pub name: &'static str,
    pub surface: Color32,
    pub panel_hi: Color32,
    pub plate: Color32,
    pub slate: Color32,
    pub focus: Color32,
}

const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied_const(r, g, b, a)
}

pub const PALETTES: [Palette; 5] = [
    Palette {
        name: "Matchday",
        surface: rgba(11, 26, 49, 209),
        panel_hi: rgba(19, 43, 77, 230),
        plate: rgba(3, 9, 21, 230),
        slate: rgba(15, 45, 31, 235),
        focus: Color32::from_rgb(179, 238, 85),
    },
    Palette {
        name: "Gold Cup",
        surface: rgba(16, 22, 40, 214),
        panel_hi: rgba(36, 40, 62, 232),
        plate: rgba(8, 10, 20, 232),
        slate: rgba(24, 30, 52, 235),
        focus: Color32::from_rgb(243, 197, 48),
    },
    Palette {
        name: "Derby",
        surface: rgba(48, 12, 22, 212),
        panel_hi: rgba(78, 22, 36, 232),
        plate: rgba(20, 5, 10, 232),
        slate: rgba(36, 10, 18, 236),
        focus: Color32::from_rgb(110, 214, 236),
    },
    Palette {
        name: "Pitch",
        surface: rgba(8, 38, 24, 212),
        panel_hi: rgba(16, 60, 38, 232),
        plate: rgba(3, 16, 9, 232),
        slate: rgba(10, 52, 30, 236),
        focus: Color32::from_rgb(250, 250, 245),
    },
    Palette {
        name: "Graphite",
        surface: rgba(26, 28, 33, 216),
        panel_hi: rgba(44, 47, 54, 232),
        plate: rgba(12, 13, 16, 232),
        slate: rgba(30, 33, 38, 236),
        focus: Color32::from_rgb(255, 146, 72),
    },
];

static PALETTE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

pub fn set_palette(i: usize) {
    PALETTE.store(i % PALETTES.len(), std::sync::atomic::Ordering::Relaxed);
}

pub fn palette() -> &'static Palette {
    &PALETTES[PALETTE.load(std::sync::atomic::Ordering::Relaxed) % PALETTES.len()]
}

/// Glass over the photograph: panels, cards, the dock.
pub fn surface() -> Color32 {
    palette().surface
}
pub fn panel_hi() -> Color32 {
    palette().panel_hi
}
/// The darker plate of strips and the score bug.
pub fn plate() -> Color32 {
    palette().plate
}
pub fn slate() -> Color32 {
    palette().slate
}
/// The focus ring and pending changes.
pub fn focus_color() -> Color32 {
    palette().focus
}

pub const CHALK: Color32 = Color32::from_rgba_unmultiplied_const(234, 241, 228, 51);
pub const SCRIM: Color32 = Color32::from_rgba_unmultiplied_const(1, 6, 17, 158);
pub const SCRIM2: Color32 = Color32::from_rgba_unmultiplied_const(0, 3, 12, 235);
pub const PAD_A: Color32 = Color32::from_rgb(84, 191, 92);
pub const PAD_B: Color32 = Color32::from_rgb(237, 74, 73);
pub const PAD_Y: Color32 = Color32::from_rgb(243, 197, 48);

/// The colour of a mod kind, by the label [`crate::app::Cache::meta`] starts with.
pub fn kind_color(kind: &str) -> Color32 {
    match kind {
        "Livecpk" => Color32::from_rgb(75, 174, 237),
        "Lua" => Color32::from_rgb(95, 211, 127),
        "Stadium" => Color32::from_rgb(245, 174, 57),
        "Kits" => Color32::from_rgb(190, 140, 240),
        "Download" => Color32::from_rgb(246, 109, 103),
        _ => Color32::from_rgb(174, 185, 196),
    }
}

pub const RADIUS: u8 = 10;
/// The focus ring: the only focus indicator.
pub const FOCUS: f32 = 3.0;
/// Height reserved below a screen's scrolled body for its action bar.
const BAR: f32 = 48.0 + S2;
/// Minimum width of the action column (and of an action button).
const COLUMN: f32 = 240.0;
const BUTTON: f32 = 48.0;

/// Button names for the hint bar: the bundled fonts have no circled letters (Ⓐ), so text.
pub const A: &str = "[A]";
pub const B: &str = "[B]";
pub const Y: &str = "[Y]";

/// Installs the tokens as the egui style. Hover and press look like rest: on a handheld the
/// focus ring is the only state a widget shows.
pub fn install(ctx: &Context) {
    crate::theme::fonts(ctx);
    ctx.global_style_mut(|s| {
        let mut v = Visuals::dark();
        // Panels are clear: the backdrop photograph shows through (theme::Backdrop).
        (v.panel_fill, v.weak_text_color) = (Color32::TRANSPARENT, Some(MUTED));
        v.window_fill = BACKGROUND;
        (v.selection.bg_fill, v.selection.stroke) = (ACCENT, Stroke::new(1.0, ACCENT_INK));
        let w = &mut v.widgets;
        (
            w.noninteractive.fg_stroke.color,
            w.noninteractive.bg_stroke.color,
        ) = (TEXT, surface());
        (w.inactive.bg_fill, w.inactive.weak_bg_fill) = (surface(), surface());
        (w.inactive.fg_stroke.color, w.inactive.corner_radius) = (TEXT, RADIUS.into());
        (w.hovered, w.active) = (w.inactive, w.inactive);
        s.visuals = v;
        (s.spacing.item_spacing, s.spacing.button_padding) = (vec2(S1, S1), vec2(S2, S1));
        s.spacing.interact_size.y = 44.0;
        use TextStyle::*;
        let sizes = [
            (Heading, TITLE),
            (Body, BODY),
            (Button, BODY),
            (Monospace, BODY),
        ];
        for (style, size) in sizes.into_iter().chain([(Small, HINT)]) {
            let family = style.resolve(s).family;
            s.text_styles.insert(style, FontId::new(size, family));
        }
    });
}

/// A screen's scrolled body: fills the height left above the action bar.
pub fn body<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let height = (ui.available_height() - BAR).max(BAR);
    let area = ScrollArea::vertical()
        .max_height(height)
        .auto_shrink([false; 2]);
    area.show(ui, |ui| {
        ui.set_min_width(ui.available_width() - S1);
        add(ui)
    })
    .inner
}

/// A titled box grouping options.
pub fn card<R>(ui: &mut Ui, title: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    let frame = Frame::new().fill(surface()).corner_radius(RADIUS);
    let inner = frame.inner_margin(S2).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        if !title.is_empty() {
            ui.label(RichText::new(title).strong().color(MUTED));
        }
        add(ui)
    });
    ui.add_space(S2);
    inner.inner
}

/// A focusable list row: an optional lead (a [`toggle`]), the label on the left, the meta on
/// the right and one [`badge`] line each below.
#[derive(Default)]
pub struct Row<'a> {
    pub label: String,
    pub meta: String,
    pub badges: &'a [String],
    /// Filled with the accent tint (the mod being moved, the picked generation).
    pub hot: bool,
    /// Drawn in the muted colour (not actionable).
    pub muted: bool,
}

impl Row<'_> {
    pub fn new(label: impl Into<String>, meta: impl Into<String>) -> Self {
        let (label, meta) = (label.into(), meta.into());
        Row {
            label,
            meta,
            ..Default::default()
        }
    }

    /// Draws the row; the response covers all of it and senses clicks.
    pub fn show(self, ui: &mut Ui, lead: impl FnOnce(&mut Ui)) -> Response {
        let fill =
            [Color32::TRANSPARENT, focus_color().gamma_multiply(0.25)][usize::from(self.hot)];
        let color = [TEXT, MUTED][usize::from(self.muted)];
        let frame = Frame::new().fill(fill).corner_radius(RADIUS);
        let frame = frame.inner_margin(Margin::symmetric(S2 as i8, S1 as i8));
        // Vertical inside, also when the row sits in a horizontal layout (the drag handle).
        let r = frame.show(ui, |ui| {
            ui.vertical(|ui| {
                let size = vec2(ui.available_width(), ui.spacing().interact_size.y);
                ui.allocate_ui_with_layout(size, Layout::right_to_left(Align::Center), |ui| {
                    if !self.meta.is_empty() {
                        ui.label(RichText::new(&self.meta).color(MUTED));
                    }
                    let size = vec2(ui.available_width(), size.y);
                    ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |ui| {
                        lead(ui);
                        ui.add(Label::new(RichText::new(&self.label).color(color)).wrap());
                    });
                });
                for b in self.badges {
                    badge(ui, b);
                }
            })
        });
        r.response.interact(Sense::click())
    }

    /// Draws the row and registers it with the focus layer; true when activated.
    pub fn nav(self, ui: &mut Ui, nav: &mut Nav) -> bool {
        let r = self.show(ui, |_| {});
        nav.item(ui, &r)
    }
}

/// `label   ◀ value ▶` with `*` while the value is pending; +1 on A, Right or a tap, -1 on
/// Left, else 0.
pub fn stepper(ui: &mut Ui, nav: &mut Nav, label: &str, value: &str, pending: bool) -> i8 {
    let mark = if pending { " *" } else { "   " };
    let r = Row::new(label, format!("◀  {value}  ▶{mark}")).show(ui, |_| {});
    if nav.item(ui, &r) || nav.on_focused(Action::Right) {
        return 1;
    }
    -i8::from(nav.on_focused(Action::Left))
}

/// A screen's long list on the left, scrolled on its own, and its action column on the right,
/// which stays in view however far the list scrolls. The list registers first (its rows keep
/// the indexes from 0), then the buttons; see [`Nav::end`] for the jumps between the two.
pub struct Split {
    list: Rect,
    column: Rect,
}

impl Split {
    /// Splits the space left below the heading; the column is as wide as its widest label.
    pub fn new(ui: &Ui, labels: &[&str]) -> Self {
        let all = ui.available_rect_before_wrap();
        let width = labels
            .iter()
            .map(|l| button_width(ui, l))
            .fold(COLUMN, f32::max);
        let left = (all.max.x - width - S3).max(all.min.x);
        Split {
            list: Rect::from_min_max(all.min, pos2(left, all.max.y)),
            column: Rect::from_min_max(pos2(all.max.x - width, all.min.y), all.max),
        }
    }

    /// The list, filling the height left.
    pub fn body<R>(&self, ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
        let mut child = ui.new_child(UiBuilder::new().id_salt("list").max_rect(self.list));
        let area = ScrollArea::vertical()
            .max_height(self.list.height())
            .auto_shrink([false; 2]);
        let r = area.show(&mut child, |ui| {
            ui.set_min_width(ui.available_width() - S1);
            add(ui)
        });
        ui.advance_cursor_after_rect(self.list.union(self.column));
        r.inner
    }

    /// The action column: full-width buttons from the top, the last the primary (accent-filled).
    /// The index of the one pressed.
    pub fn actions(&self, ui: &mut Ui, nav: &mut Nav, labels: &[&str]) -> Option<usize> {
        let mut child = ui.new_child(UiBuilder::new().id_salt("actions").max_rect(self.column));
        nav.autofocus(nav.next_index() + labels.len() - 1);
        nav.column();
        let size = vec2(self.column.width(), BUTTON);
        let hits = labels
            .iter()
            .enumerate()
            .map(|(i, l)| button(&mut child, nav, l, size, i + 1 == labels.len()));
        hits.collect::<Vec<_>>().iter().position(|h| *h)
    }
}

/// The width a large button needs for `label`.
fn button_width(ui: &Ui, label: &str) -> f32 {
    let font = TextStyle::Button.resolve(ui.style());
    let g = ui.painter().layout_no_wrap(label.into(), font, TEXT);
    (g.size().x + 2.0 * S2).max(180.0)
}

/// A large focusable button, accent-filled when `primary`; true when activated.
fn button(
    ui: &mut Ui,
    nav: &mut Nav,
    label: &str,
    size: eframe::egui::Vec2,
    primary: bool,
) -> bool {
    let (fill, color) = [(surface(), TEXT), (ACCENT, ACCENT_INK)][usize::from(primary)];
    let text = RichText::new(label)
        .font(crate::theme::display(BODY))
        .color(color);
    let b = Button::new(text)
        .fill(fill)
        .stroke(Stroke::new(1.0, [CHALK, ACCENT][usize::from(primary)]));
    let r = ui.add(b.corner_radius(size.y as u8 / 2).min_size(size));
    nav.item(ui, &r)
}

/// The action bar, right-aligned, of large buttons; the last is the screen's primary action
/// (accent-filled; it takes the focus on a screen that opens with nothing else to focus). The
/// index of the one pressed. Screens with a long list use [`Split`] instead.
pub fn actions(ui: &mut Ui, nav: &mut Nav, labels: &[&str]) -> Option<usize> {
    actions_focus(ui, nav, labels, labels.len() - 1)
}

/// [`actions`], with the button `focus` taking the focus on open (a destructive confirm
/// focuses Cancel).
pub fn actions_focus(ui: &mut Ui, nav: &mut Nav, labels: &[&str], focus: usize) -> Option<usize> {
    let width = |l: &&str| button_width(ui, l) + S1;
    let (total, last) = (labels.iter().map(width).sum::<f32>(), labels.len() - 1);
    nav.autofocus(nav.next_index() + focus);
    ui.add_space(S1);
    let row = |ui: &mut Ui| {
        ui.add_space((ui.available_width() - total).max(0.0));
        let hits = labels
            .iter()
            .enumerate()
            .map(|(i, l)| button(ui, nav, l, vec2(180.0, BUTTON), i == last));
        hits.collect::<Vec<_>>().iter().position(|h| *h)
    };
    // Too wide for the window (several long labels in a small window): onto two rows rather
    // than past the right edge.
    match total <= ui.available_width() {
        true => ui.horizontal(row).inner,
        false => ui.horizontal_wrapped(row).inner,
    }
}

/// A ⚠ warning line.
pub fn badge(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(format!("⚠ {text}")).size(HINT).color(WARNING));
}

/// One control in the hint bar: the button and what it does here.
pub type Hint = (&'static str, &'static str);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palettes_have_unique_names_and_switch_the_colours() {
        let mut names: Vec<_> = PALETTES.iter().map(|p| p.name).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), PALETTES.len());
        set_palette(2);
        assert_eq!(palette().name, PALETTES[2].name);
        assert_eq!(focus_color(), PALETTES[2].focus);
        set_palette(PALETTES.len());
        assert_eq!(palette().name, PALETTES[0].name, "the index wraps");
    }
}
