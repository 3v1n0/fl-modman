# GUI (slice 3)

`fl-modman-gui` (`crates/fl-gui`) is the user-facing front end (grilling Q3, Q16, Q17): egui/eframe, gamepad-first,
English only. It calls `fl-core` directly; every long operation (detect, init, load, plan, apply, import, rollback,
recover, accept-drift, restore, conflict analysis) runs on a background thread behind a spinner. Errors go to a
dismissable banner, wrapped to the screen width (the action column stays in view); an import error names the archive
by its file name, not its folder.

## Run

```sh
cargo build --release -p fl-gui
target/release/fl-modman-gui                 # fullscreen in Gaming Mode / Big Picture, else a maximized window
target/release/fl-modman-gui --windowed      # force a window (--fullscreen forces fullscreen)
target/release/fl-modman-gui -w <workspace>  # or FL_MODMAN=<workspace>
FL_MODMAN_SCALE=1.4 target/release/fl-modman-gui   # pixels per point (default 1.6, 7" 1080p screen)
```

Workspace: `-w`, else `$FL_MODMAN`, else `<game>/../fl-modman` for the picked game (the CLI rules). Without `-w`
or `$FL_MODMAN` the app runs detection and opens the workspace directly when exactly one detected install has
one; otherwise it shows **Pick game**.

## Controls

| Gamepad | Keyboard | Action |
|---|---|---|
| D-pad / left stick | arrows | move the focus (stick dead zone 0.5; repeat after 400 ms, then every 150 ms) |
| A | Enter | activate |
| B | Escape / Backspace | back, cancel, dismiss the banner, up one folder |
| — | Space | toggle the focused mod (A does it on My mods) |
| X | F | My mods: show all, only the switched-on or only the switched-off mods; Logs viewer: only error lines / all lines |
| LT / RT | [ / ] | a page of rows up or down (Logs viewer: scroll a page) |
| L3 | G | next background photograph (kept for the next start) |
| Y | M | move mode: Up/Down carry the mod, A/B/Y drop it |
| Start | S | on My mods: apply (the confirm lists what goes off, on and moved); elsewhere: jump between a long list and its action column (Right from a list row and Left from a button also jump, unless the row uses Left/Right itself, e.g. a stepper) |
| L1 / R1 | Q / E, PageUp / PageDown | previous / next tab |

Mouse and touch use the widgets directly; drag a mod by its ☰ handle to reorder. The hint bar at the
bottom lists the controls of the current screen (`[A]`, `[B]`… as text: the bundled fonts have no circled
letters).

## Design system (`ui.rs`)

Handheld-first: a 7" 1080p screen at arm's length, dark theme. Screens use only these tokens and components.

| Token | Value |
|---|---|
| Spacing | `S1` 8, `S2` 16, `S3` 24, `S4` 32 |
| Text | `TITLE` 26, `BODY` 20, `HINT` 16 |
| Palettes | Matchday (default), Gold Cup, Derby, Pitch, Graphite: panels, plates, the chalkboard and the focus colour; picked in Game settings > Look with the background, kept in `$XDG_CONFIG_HOME/fl-modman/` (`%APPDATA%` on Windows) |
| Colours | navy glass over a stadium photograph (`theme.rs`, credits in `assets/backgrounds/CREDITS.md`); white primary pill, lime focus, kind colours livecpk blue, lua green, stadium amber, download red, loose grey |
| Type | Barlow (body), Barlow SemiBold (labels), Barlow Semi Condensed Bold (heads, tabs, numbers); bundled, OFL |
| Radius | 10, pills on buttons and tabs |
| Focus ring | 3 px lime outline, the only focus indicator (hover and press look like rest) |

Components: **Card** (titled box), **Row** (label left, meta right, ⚠ badge lines, optional lead such as the
toggle; `hot` = accent tint for the mod being moved / the picked generation), **Toggle** (ON/OFF pill),
**Stepper** (`◀ value ▶`, `*` while pending), **Button** via the action bar (`actions`: right-aligned, the last
label is the primary, accent-filled; on a screen that opens with only buttons it takes the focus), **Split**
(a long list scrolled on its own on the left and a fixed action column on the right, buttons stacked from the
top, the last the primary; used by My mods, drift, Add mod's preview and folder browser, History, Settings and
Storage, so the buttons stay in view however long the list), **Badge** (⚠ warning line), **HintBar** (fixed
bottom panel; `▶/[Start] Actions` when the screen has an action column). Layout: one primary action per
screen, bottom-right above the hint bar on short screens (confirm, interrupted apply, team id, Pick game) and
in the action column on list screens; the list registers before the column, so Down past the last row also
reaches it; scrolled content in `body` / `Split::body` (focusing the first item scrolls it to the top, so a
summary above the first row stays reachable); no text explaining controls; long lists collapsed (the "Already
installed (base)" card opens with A, one row per item).

## Screens

1. **Pick game** (no workspace): detected installs paired with their prefixes, "Choose another folder…" and
   "Choose a Wine prefix…" (in-app browser), "Scan again". The choice is always confirmed, then init scans the game.
2. **My mods**: the ordered list (the lower mod wins) as rows with ON/OFF, type and file count, move mode / drag,
   ⚠ "X overrides N file(s) of Y" badges, the collapsed "Already installed (base)" card, and **Apply changes** → plan summary (directory links are reported as `Link N folder(s)` instead of their files) → confirm → apply. An interrupted generation shows Finish / Roll
   back; drift shows the changed files with Accept as new base / Restore.
3. **Add mod**: browse to a zip/7z/rar or folder → import → preview (type, root, files, conflicts, and a ⚠ line when the install was guessed or a green line when the catalog knows the file) → Keep or
   Discard. An archive the built-in catalog knows is imported with its release's manifest and the preview names it
   (row "Mod": name and version); a version that is already installed, or another version of a mod that is on,
   stays in the browser with the reason on the banner (switch the old one off in My mods, then add the file again). Keep stays on Add mod in the same folder with "Added <id>."; the picker's folder is kept for the next start
   in `$XDG_CONFIG_HOME/fl-modman/add-folder` (`%APPDATA%` on Windows), Downloads or home when it is gone. The parts of a Sider layout (`livecpk/<name>/`, `modules/`, `content/` in one folder) import together without a question. Other ambiguous roots are picked from a list; when none holds
   another and they are of different kinds (a livecpk folder and a Lua module) or are livecpk folders with distinct names (a pack of balls or kits), and none replaces the same game files as another, "Both (one mod)" or "All (one mod)" comes first and imports them together. A whole Sider layout is one row (`EN`, "Livecpk + Lua"). Folders that replace the same files are variants: their rows say "replaces the same files as another: pick one" and no "All" is offered; a stadium asks its team from a list by name
   ("Inter (119) - Giuseppe Meazza", from the comments of the base `map_teams.txt` rows, sorted by name), or "Type a
   team id" for the numeric picker. Kits whose files name no team open the same picker ("These are kits: which team wears them?"). Teams the folder's name points at come first, marked "matches the folder's
   name". "Pick by league" opens the leagues of the bundled team table, then the
   teams of the one picked ("Pisa (4241) - Serie A Enilive"). When the team has no row in `map_teams.txt` and the mod
   has no `bg/stNNN` folder, a three-digit picker asks which stadium slot the mod replaces.
4. **History**: generations newest first (note, age, mods); A on a row or "Go back to this" (the last focused
   row) rolls back after a confirm.
5. **Game settings**: the `settings.dat` fields (Left/Right or A cycle a value; the UDP port uses the numeric
   picker), then **Rendering (in-game options)** from `GRAPHICS000000` (preset first; changing any other field shows
   the preset as `custom` at once, choosing a preset sets every field). One Save writes both files, each with a
   backup, after a confirm, refused while the game runs; plus the Proton launch-options diagnostic (read only).
   The **Updates** card (after Look, `updates.rs`) shows where this copy stands ("You have X · up to date",
   "You have X · Y is available", "Y is installed · restart to use it", "You have X · checking…", or the plain
   error), the "Check for new versions at start" stepper (default on) and always at least one row, so the focus
   never falls onto the next card: **Checking…** (muted, does nothing) during a check, **Check now** (30 s; the
   check at start takes 5 s at most), **Update now to Y** with **Check now** under it, or **Restart now** once
   installed. A newer release found by a check opens the question "A new version is available" (**Later** /
   **Update now**, starting on Later) once per version (**Later** is remembered; the card still offers it), only
   when the player is in the middle of nothing (no job, question, interrupted apply, drift screen, move mode,
   digit picker, folder browser or Add mod screen), and it takes no input for 0.7 s. The download is a job with
   "About 12 MB. Nothing changes until it is complete." that B (or its Cancel button) cancels ("Update cancelled.
   Nothing was changed."); a window close is refused until the job ends and cancels the download. Then
   "fl-modman Y is installed" (**Later** / **Restart now**, no input for 0.7 s after the job), which warns about
   unsaved Game settings edits when there are any; the job does
   not reload the screen, so they are still there after **Later**. A copy that cannot update itself, or a release
   it cannot install, shows `fl-modman Y is available: <releases page>` on the banner (unless a message is
   showing) and, for the release, on the card.
6. **Storage**: measured on a background thread when the tab opens and after Free, never per frame
   (`Workspace::usage`, stat only). On Windows, a ⚠ line when the workspace and the game are on different
   filesystems (Unix symlinks work across filesystems); a compact Workspace card (two text lines: mods, only in
   the workspace, originals, history, staging leftovers, total; what can be freed in its title), then one focusable
   row per mod: id, state (applied / on, not applied yet / off, still in the game / off), size
   and bytes shared with the game (Unix symlinks and Windows `hardlink_ext` hardlinks; copied files and files a
   lower mod overrides are not), then orphan folders. Notes (a symlinked or missing mod folder, a broken mod, no
   game folder) show as ⚠ lines; if measuring failed the tab says so (open it again to retry). **Free X** (only when
   something is reclaimable) lists what goes in a confirm that opens on Cancel; Delete runs `remove_disabled` on
   exactly that list (`Act::Free`), reports what was freed and anything kept, and measures again.
7. **Logs** (after Storage): the game's logs now (`sider.log`, `ReShade.log`, `*.log` in the game root and in
   `SiderAddons` two folders down, `*.txt` in folders named `*log*`; size and age) and the saved sessions, newest
   first. A snapshot (`fl_core::logs::snapshot`) copies the logs into `<workspace>/logs/<UTC time>/` when they
   changed (size or mtime), keeping the newest 20, when the app opens a workspace and when this tab opens: Sider
   rewrites `sider.log` at every game start, so a crash's log survives only if fl-modman was opened before the
   game started again (the tab says so in one line). The game folder is only read. A on a row opens the viewer:
   the file's last 400 lines in monospace with its path, opened at the end; Up/Down scroll, LT/RT a page, X shows
   only lines with error, fail, exception, crash, traceback or warn (case-insensitive), B back to the list. On a
   narrow screen (1280x800 at the default scale) the tab titles shrink to fit the six tabs.

## Code

| File | Contents |
|---|---|
| `main.rs` | arguments, viewport, style |
| `app.rs` | workspace, jobs, tabs, banner, confirm dialog, frame loop |
| `input.rs` | gilrs + keyboard → actions, stick dead zone, auto-repeat |
| `nav.rs` | the focus layer every screen registers its widgets with |
| `ui.rs` | design tokens and components |
| `theme.rs` | fonts, backdrop photograph, score bug, pad glyphs, background choice |
| `formation.rs` | My mods board: unapplied changes, token fit, short names |
| `widgets.rs` | numeric picker, folder browser |
| `updates.rs` | the start-up release check, the Updates card, install job and restart |
| `pick.rs`, `mods.rs`, `add.rs`, `history.rs`, `settings.rs`, `storage.rs`, `logs.rs` | the seven screens |
