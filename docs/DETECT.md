# Game auto-detect — plan

Written 21 Nov 2026. Goal: Hilt finds every PC game on this machine, wherever it lives (store
library, Desktop, a copied folder, a second drive), and says what it can do for each one.

## Sources, cheapest first

| # | Source | Finds | Cost |
|---|---|---|---|
| 1 | Steam `appmanifest_*.acf` in every library from `libraryfolders.vdf` | Name, Steam app id, folder | ms |
| 2 | Epic manifests `C:\ProgramData\Epic\EpicGamesLauncher\Data\Manifests\*.item` | Name, folder, launch exe | ms |
| 3 | Registry: GOG (`GOG.com\Games`), Ubisoft (`Ubisoft\Launcher\Installs`) | Name, folder, exe | ms |
| 4 | Windows Game Bar list (`HKCU\System\GameConfigStore\Children\*\MatchedExeFullPath`) | Every exe Windows has recognised as a game when it ran | ms |
| 5 | Full scan of every fixed drive | Games with no launcher at all (copied folders, Desktop installs) | tens of seconds, background, cached |

## Recognising a game folder (used by the scan and to describe every result)

| Engine | Marker |
|---|---|
| RE Engine | `re_chunk_000.pak` |
| Unreal | `<Project>\Binaries\Win64\<Project>-Win64-Shipping.exe` (root is three levels up) |
| Unity (Mono / IL2CPP) | `UnityPlayer.dll` + `<Name>_Data\` (+ `GameAssembly.dll` = IL2CPP) |
| Other | `steam_api.dll` / `steam_api64.dll` next to an exe |

Also read per folder: Steam app id (`steam_appid.txt`, `steam_emu.ini`, `steam_settings\steam_appid.txt`),
anti-cheat (`EasyAntiCheat\`, `EasyAntiCheat_EOS*`, `BattlEye\`, `BEService*`, `GameGuard\`,
`XIGNCODE\`, `pb\` PunkBuster) and the main exe.

The scan skips Windows, Program Files\WindowsApps, ProgramData\Microsoft, recycle bin, system volume
info, `node_modules`, `.git`, Unity's `PlaybackEngines`, and never walks inside a folder it already
recognised as a game.

## Results

One list, deduplicated by folder, each entry with: name, folder, main exe, engine, sources, Steam
app id, anti-cheat. Cached in `detect.json`; the next start shows the cache at once and refreshes
1–4 (fast) every start, 5 only on first run or "Scan all drives" in the UI.

## Steps (each tested before the next)

1. `core/src/detect.rs`: engine, anti-cheat, app id, main exe, Steam and Epic manifests, folder
   scan with cancel and progress, merge. Fixture tests for each.
2. App: registry sources (GOG, Ubisoft, Game Bar) behind `cfg(windows)`, all fixed drives as scan
   roots, `detect_games` returns the new list. Real run on this PC: RE4 on the Desktop and
   Onimusha must both be found; scan time recorded.
3. UI: library list with engine and "cheats: full / engine pack / none / blocked (anti-cheat)".

## Status (21 Nov 2026)

- **Step 1 done.** `core/src/detect.rs` + 10 fixture tests (RE Engine, Unity Mono/IL2CPP, Unreal
  root from deep inside, Unreal editor ignored, EAC and BattlEye, Steam libraries and manifests,
  Epic manifests, backup folders and tool folders ignored, nested games not walked, cancel, merge).
- A folder counts as a game by Steam DLL alone only if it also holds ≥ 100 MB of data that isn't
  an exe, a DLL or a copy of the exe. This dropped two false hits on this PC (`Crack Backup\RUNE`,
  an NVIDIA streaming tool) and a 3 MB `DYING LIGHT BKP` folder.
- Real run on this PC (C: only, 270 GB used): **12 s** for the full scan after the one-listing-per-
  folder rewrite (149 s before; part of the gain is the OS cache from the first run). Found
  `RESIDENT EVIL 4` (RE Engine, Steam app 2050650 from `steam_emu.ini`, exe `re4.exe`). Steam is
  installed but has no games; Epic, GOG, Ubisoft and the Game Bar list are empty. Onimusha is no
  longer on this PC.
- **Step 2 done (untested in the running app).** `src-tauri/src/sources.rs`: Steam path from the
  registry, GOG, Ubisoft, Game Bar list (Unreal shipping exes mapped to their root), all drive
  letters. `detect_games(rescan)` runs off the UI thread, saves the scan to `detect.json` and
  reuses it until "Scan all drives" is pressed. Library panel shows engine, where each game was
  found and an anti-cheat tag. `tsc` clean, core 36 tests, app 3 tests.
- Update, 3 December 2026. The Library listens for `detect-progress` and offers Cancel. The host emits directory and match counts and handles `cancel_detect`. A cancelled scan returns partial results and skips the cache write. This audit checked the wiring in `src/main.ts` and `src-tauri/src/app.rs`.
