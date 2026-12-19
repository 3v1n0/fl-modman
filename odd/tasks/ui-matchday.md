# ui-matchday

Objective: port the approved HTML mock (`design/mocks/c4-combo`) to the egui GUI, then test on Linux and
Windows and publish. Branch `feat/ui-matchday` (from `feat/windows`). Delivery: ask-on-risk. Tests:
`cargo test --workspace`, Windows CI, manual runs on this PC (Linux) and the ROG Ally (Windows).

## Specs

- S1 Look of the approved mock: stadium photograph behind navy glass panels, score bug on top
  ("10 on 5 off Gen 23"), bottom tab dock with L1/R1, small pad-glyph legend; fonts Barlow and Barlow
  Semi Condensed (bundled, OFL). Owner: "mejoro pero se ve como copia descarada ... darle personalidad",
  then liked concepts 1 and 2 combined.
- S2 My mods: load order as broadcast strips (position block in the kind colour, grey when off), no on/off
  pill per row; filter All / On / Off ("un filtro de on y off"); centre board is a pitch: switched-on
  mods as tokens in lines by kind, switched-off on the bench ("poner como jugadores los que están en la
  cancha ... y el que va a entrar o un cambio o mandarlo a banca"); right: the substitution board of
  pending changes (off, on, moved) and Apply.
- S3 Controls: "el apply debe ser fácil de acceder que no me toque pasar por todo": Start applies from
  anywhere (confirm, A apply, B cancel); Right from the list reaches Apply, Left returns; left stick
  works like the D-pad ("los sticks dejaron de funcionar"); A switch, Y move, X filter, LB/RB screens,
  LT/RT a page, B at top level asks to quit.
- S4 Less text: token names only on the focused and changed tokens; helpers smaller ("mucho texto en
  pantalla", "los helpers de abajo un poco más pequeños").
- S5 Motion egui can do: a token slides between pitch and bench on a switch, the board caption fades on
  focus change, the confirm settles; none when reduced motion is asked for.
- S6 Backgrounds: several licensed stadium photos to choose ("podremos tener varias para escoger");
  credit shown; choice kept in the GUI settings; L3 cycles.
- S7 Fits 16:9 handhelds (1200x675 logical at scale 1.6) and 16:10 and desktop.
- S8 Other screens (Add mod, History, Game settings, Storage) take the new palette, fonts and panels;
  their layout stays.
- S10 The pitch scales with the list: "que el layout sea responsive el de la mitad si agregan muchos
  mods ... si tienes más de 20 o 40". Token size shrinks (34 px down to 18 px) until every line fits;
  past that each line and the bench end in a "+N" token; the list keeps its own scroll.
- S9 Test on Linux (this PC) and Windows (the Ally), then publish ("lo probamos en windows linux y vamos a
  publicarlo"); release itself needs the owner's go.

## Tasks

- [x] T1 S1 S7 S8: tokens, fonts, backdrop, glass panels, score bug, dock and legend (route: inline, 845ae48)
- [x] T2 S2 S4 S10: My mods strips, filter, pitch and bench, substitution board (route: inline, 845ae48)
- [x] T3 S3: controls: Start apply, Right/Left, stick, X filter, LT/RT, Quit (route: inline, 845ae48)
- [x] T4 S5: token slide and caption fade (route: inline, 845ae48); confirm settle and reduced motion pending
- [x] T5 S6: backgrounds, credits, saved choice, L3 (route: inline, ce1a478); a Settings picker pending
- [x] T6 S9: Linux here, Windows on the Ally, Bazzite Gaming Mode on the Ally; published v0.3.0 (359b869)

## Log

- L1 2026-12-19 owner: "como podemos reducir un poco más el texto... y los helpers de abajo un poco más
  pequeños... alguna animación para rust o así estamos dale con estas mejoras otra mini pasada y lo
  probamos en windows linux y vamos a publicarlo"; "en linux podríamos probarlo aquí no?"
- L2 Mock approved after iterations: design/mocks/c4-combo with pad.js, pitch.js, concept.js; photos and
  credits in design/assets.
- L3 Out of scope for now: Discard (the app saves the list as you go; there is no separate draft to
  discard), the gamepad overlay combo (branch wip/gamepad-overlay).
- L4 2026-12-19 owner: "y que el layout sea responsive el de la mitad si agregan muchos mods etc... no
  sé cómo asegurar eso si tienes más de 20 o 40" → S10, a pure fit function with tests at 15, 40, 80.
- L5 2026-12-19 Linux run on this PC (KDE Wayland, fixture game + 5 real mods): strips, filter, pitch,
  bench, substitution board and Apply (1) render; 25 GUI tests and the workspace suite pass.
- L6 2026-12-19 owner: overlaps on the pitch ("cuál se solapa con cuál ... en el mapa central"), file counts
  without more text, "N on the pitch / M in the game", base first and solid, bench names, palettes in
  Settings, README screenshots and a video. Done: arcs with file counts, counts, base strips, bench rows,
  five palettes (Game settings > Look), Windows fullscreen fix, media/*.webp + tour.webp from the Ally.
- L7 Found on a real archive: eFutsal.rar (RAR5, large dictionary) does not open with Windows tar; 7-Zip
  needed (README already says so).
- Next: owner's go to publish v0.3.0 (merge feat/windows and feat/ui-matchday to main, version bump,
  Windows zip + AppImage).
- L8 2026-12-19 Bazzite Gaming Mode run with the real workspace found two layout bugs (pitch lines over
  the counts, focus outline clipped); fixed (a5d53ed, 7acb99c). README screenshots from Bazzite except Add
  mod (private folder names). Tag v0.3.0 moved to 359b869 before publishing; v0.3.0 published as Latest.
