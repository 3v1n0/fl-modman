# PS9 Ignite Soccer V15 Ultra F1

- Author: SL King. Thread: [evoweb](https://evoweb.uk/threads/%F0%9F%91%91-ps9-ignite-soccer-v15-ultra-basefile-fx21-sim33-fl_2026-2027-cpy-steam.107318/)
  (download links on MEGA).
- Type: gameplay overhaul: a modified game exe, an animation cpk, a gameplay livecpk and two Lua modules. FL27:
  **verified** (FL 2027 1.2 on the ROG Ally, Bazzite).
- The exe is a modified `FL_2027.exe` from a third party: only install it if you trust the source. It replaces the
  1.2 exe (kept in `originals/` for undo); mods pinned to another exe with `exe = "..."` are switched off.

## Original instructions

Install the latest basefile exe (FX21 for FL2027 1.2), put `dt13_all.cpk` in the `data` folder, install the LiveCPK
pack and add to `sider.ini`: `cpk.root = ".\livecpk\FL26_GAMEPLAY"`, `lua.module = "AI_Tweaks.lua"`,
`lua.module = "referee_strictness.lua"`, `lua.module = "LongShots.lua"`. The thread also says to remove
`dt18_all.cpk`.

## Mapping

- `hide = ["@data/dt18_all.cpk"]` removes `dt18_all.cpk` while the mod is on; the original comes back when it is off.
- `LongShots.lua` is not in the LiveCPK pack, so its line is left out (Sider would fail to load it).
- The LiveCPK pack has 16 variants; this manifest uses the author's own, `0- PS9 Ignite Soccer Special V1 -0 How i
  play`. Another variant with the same `livecpk/` and `modules/` layout works with the same manifest.

## Archive layout and import

Three archives, assembled into one folder by hand (the import takes one archive or folder):

```text
ps9-ignite-soccer/
  FL_2027.exe        from "SLKing PS9 Ignite Soccer FX21 for FL2027 1.2.zip"
  dt13_all.cpk       from "PS9 Ignite Soccer V15 Ultra F1.zip"
  livecpk/           from "LiveCPK All Versions No Speedserver.zip", folder of the chosen variant
  modules/           same variant folder
```

```sh
fl-modman import ps9-ignite-soccer --manifest catalog/ps9-ignite-soccer/mod.toml
```

A folder of loose files is staged under `game/`, so the `from` paths start with `game/`.
