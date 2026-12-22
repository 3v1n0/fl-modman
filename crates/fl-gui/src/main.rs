//! `fl-modman-gui`: the gamepad-first egui front end (grilling Q3, Q16). It calls fl-core
//! directly; long operations run on background threads.

// No console window behind the GUI on Windows.
#![cfg_attr(windows, windows_subsystem = "windows")]

mod add;
mod app;
mod formation;
mod history;
mod input;
mod logs;
mod mods;
mod nav;
mod pick;
mod settings;
mod storage;
mod theme;
mod ui;
mod updates;
mod widgets;

use std::path::PathBuf;

use eframe::egui::ViewportBuilder;

const USAGE: &str = "usage: fl-modman-gui [--windowed|--fullscreen] [-w|--workspace <dir>]

Window: fullscreen in Steam's Gaming Mode (gamescope) or Big Picture, else a maximized window.
Workspace: -w, else $FL_MODMAN, else <game>/../fl-modman for the picked game.
Scale: FL_MODMAN_SCALE (pixels per point, default 1.6).";

fn main() -> eframe::Result<()> {
    fl_core::update::remove_leftovers();
    let mut ws = std::env::var_os("FL_MODMAN").map(PathBuf::from);
    let (mut args, mut fullscreen) = (std::env::args().skip(1), None);
    while let Some(a) = args.next() {
        match (a.as_str(), args.len()) {
            ("--windowed", _) => fullscreen = Some(false),
            ("--fullscreen", _) => fullscreen = Some(true),
            ("-w" | "--workspace", 1..) => ws = args.next().map(PathBuf::from),
            _ => {
                println!("{USAGE}");
                return Ok(());
            }
        }
    }
    let scale = std::env::var("FL_MODMAN_SCALE")
        .ok()
        .and_then(|s| s.parse().ok());
    let scale = scale.filter(|s| (0.5..=4.0).contains(s)).unwrap_or(1.6);
    let fullscreen = fullscreen.unwrap_or_else(|| steam_ui(|k| std::env::var_os(k)));
    let mut viewport = ViewportBuilder::default()
        .with_title("fl-modman")
        .with_fullscreen(fullscreen)
        .with_maximized(!fullscreen);
    // A starting size only for a window: on Windows it made a fullscreen start keep that size.
    if !fullscreen {
        viewport = viewport.with_inner_size([1200.0, 750.0]);
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    eframe::run_native(
        "fl-modman",
        options,
        Box::new(move |cc| {
            ui::install(&cc.egui_ctx);
            if fullscreen {
                // Asked again once the window exists: Windows ignores it at creation.
                cc.egui_ctx
                    .send_viewport_cmd(eframe::egui::ViewportCommand::Fullscreen(true));
            }
            Ok(Box::new(app::App::new(cc.egui_ctx.clone(), ws, scale)))
        }),
    )
}

/// Steam's controller-first UI is showing: Gaming Mode runs games under gamescope, and the
/// gamepad UI / Big Picture mark what they launch with `SteamGamepadUI=1` or `SteamTenfoot=1`.
fn steam_ui(var: impl Fn(&str) -> Option<std::ffi::OsString>) -> bool {
    var("GAMESCOPE_WAYLAND_DISPLAY").is_some()
        || var("XDG_CURRENT_DESKTOP").is_some_and(|d| d.eq_ignore_ascii_case("gamescope"))
        || ["SteamGamepadUI", "SteamTenfoot"]
            .iter()
            .any(|k| var(k).is_some_and(|v| v == "1"))
}

#[cfg(test)]
mod tests {
    use super::steam_ui;

    fn with(vars: &[(&str, &str)]) -> bool {
        steam_ui(|k| vars.iter().find(|v| v.0 == k).map(|v| v.1.into()))
    }

    #[test]
    fn fullscreen_only_under_steam_ui() {
        assert!(with(&[("GAMESCOPE_WAYLAND_DISPLAY", "gamescope-0")]));
        assert!(with(&[("XDG_CURRENT_DESKTOP", "gamescope")]));
        assert!(with(&[("SteamTenfoot", "1")]));
        assert!(with(&[("SteamGamepadUI", "1")]));
        assert!(!with(&[]));
        assert!(!with(&[("XDG_CURRENT_DESKTOP", "KDE"), ("SteamDeck", "1")]));
        assert!(!with(&[("SteamTenfoot", "0")]));
    }
}
