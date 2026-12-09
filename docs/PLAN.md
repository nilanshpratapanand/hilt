# Hilt — mod manager plan

For the 3 December 2026 working-tree assessment, see the [implementation audit workbook](Hilt-implementation-audit.xlsx). It maps the master phases and roadmap milestones to source evidence, open work and test results.

Working name: **Hilt**. A Windows mod manager with Wand's layout and feel, built first for
Onimusha: Way of the Sword and designed to add more RE Engine games later.

## 1. What I found on your PC (18 Nov 2026)

| Thing | What it really is |
|---|---|
| `Desktop\Onimusha-Way-of-the-Sword-AnkerGames\...\OnimushaWotS.exe` | RE Engine game, AnkerGames build. Steam emulator config (`steam_settings`), app id 2638890. Not a Steam install, so Steam-path detection fails. |
| `...\Modmanager.exe` | **Fluffy Mod Manager v3.084**, deployed by Vortex. Its log says: `Mod managing disabled: Could not find OnimushaWotS.exe` — it can't find your game because it only looks in Steam/GOG paths. |
| `...\Games\Onimusha5\Mods\Give Me Everything ... 1.7.0.zip` | A REFramework plugin mod (`reframework/plugins/GiveMeEverything.dll`). It is sitting there **not installed** — `reframework/plugins` is empty. |
| `dinput8.dll` + `reframework/` | REFramework nightly 01415 (Vortex-managed). Working: the log shows it hooked DX12. |
| `dxgi.dll` + `ReShade.ini` | ReShade is installed. |
| `_storage_\` | The AnkerGames build loads its DLLs from here (REFramework log: `VEH allowed for ...\_storage_\dinput8.dll`). Root DLLs and `_storage_` copies are identical. Any mod that adds a root DLL must go in both places. |
| `Desktop\Onimusha Way of the Sword Trainer - FLiNG.exe` | **Not a FLiNG trainer.** Version info says `WeMod-Setup.exe`, WeMod LLC, v11.0.0.0; it downloads and installs Wand. That's why Wand appeared in `AppData\Local\Wand` four minutes after this file was downloaded. |
| `AppData\Local\Wand\` | Wand 12.73.0, an Electron app (`app.asar`). Its cheats are Wand's own trainers, run by the Wand app. |

## 2. What a mod manager can and can't do

- **Can:** install and remove file-based mods cleanly (REFramework plugins and Lua scripts, PAK mods,
  loose `natives` files, ReShade presets), show them as Off/On rows like Wand, warn about conflicts,
  launch the game, and launch Wand or real trainers alongside it.
- **Can't:** reproduce Wand's cheats by itself. Those come from Wand's trainers. In-game cheat features
  come from REFramework mods (e.g. *Give Me Everything*), which Hilt installs and toggles.
- Later research item: Hilt-owned toggles through a REFramework Lua bridge (Hilt writes a JSON file,
  a Lua script applies it in game). REFramework already dumped the game's types to `Enums_Internal.hpp`,
  so it's possible, but it needs in-game testing per cheat. No promises until it's proven.

## 3. How RE Engine mods get loaded (verified in REFramework source)

| Archive contains | Install target | Condition |
|---|---|---|
| `reframework/...` (plugins `.dll`, `autorun/*.lua`, `data/`) | `<game>\reframework\...` | REFramework installed |
| `*.pak` | `<game>\pak_mods\<mod>\*.pak` | REFramework setting `IntegrityCheckBypass_LoadPakDirectory` (on in your config). Source: `CUSTOM_PAK_DIRECTORY_PATH = "pak_mods"`, scanned recursively, extension must be lowercase `.pak`. **Must be tested in game before shipping** (no pak log lines seen yet). |
| `natives/...` loose files | `<game>\natives\...` | REFramework `LooseFileLoader_Enabled=true` (currently **false** in `re2_fw_config.txt`). Hilt offers a one-click switch. |
| root `*.dll` (e.g. `dinput8.dll`, `dxgi.dll`) | `<game>\` **and** `<game>\_storage_\` if that folder exists | — |
| `modinfo.ini` + `screenshot.png/jpg` | metadata only | Fluffy format: `name, version, author, description, screenshot, category, addonfor` |

Archives often wrap these in an extra folder (`ModName\reframework\...`). Hilt strips wrapper folders
until it finds a known root. If an archive has several folders that each have their own `modinfo.ini`,
they are options and Hilt asks which one to install.

## 4. UI — Wand's layout, Hilt's own identity

Same structure as Wand's game page (from your screenshot); own name, wordmark and accent, no Wand logos.

```
┌ top bar: wordmark · ← → · ⌂ · [ Search ] ······························· ─ □ ✕ ┐
├ sidebar ─────────────┬ main ──────────────────────────────────────┬ right ─────┤
│ [cover] Game ▾  ⋯    │ [cover]  Onimusha: Way of the Sword         │ Mod card   │
│ ▸ Mods      (active) │ [ Install mod ] [ Play ▸ ] [ ▾ ]   ☆ ⋯      │ preview,   │
│ ▸ Framework          │ ┌ REFramework mods ────────────────── ⌃ ┐   │ author,    │
│ ▸ Tools              │ │ ⚡ Give Me Everything  ⓘ  [Off|On] DLL│   │ files,     │
│ ▸ Library            │ │ ⚡ ...                                 │   │ conflicts  │
│ ─────                │ └────────────────────────────────────────┘   │            │
│ MY GAMES  1          │ ┌ PAK mods ───────────────────────── ⌃ ┐   │            │
│  · Onimusha          │ └────────────────────────────────────────┘   │            │
└──────────────────────┴──────────────────────────────────────────────┴────────────┘
```

Design tokens: near-black base `#111214`, panels `#18191c`, row hover `#202226`, hairlines
`rgba(255,255,255,.06)`, text `#f4f5f6` / muted `#8a8f98`, pill radius 999px, card radius 14px,
accent lime `#c8f031` (green→teal gradient on the highlighted row, like Wand's), warning amber
`#f5c542`. Font: Plus Jakarta Sans (bundled, no network). Off/On segmented toggle, key/type chip
on the right of each row, collapsible sections with uppercase muted headers.

## 5. Architecture

- **Shell:** Tauri v2 (Rust + WebView2). Small exe, native file access, WebView2 157 is already
  installed. Front end: Vite + TypeScript, no UI framework.
- **Rust core** (`core/src/`, crate `hilt-core`, no UI code so it tests on any OS):
  - `games.rs` — known-game table (exe name), detection, framework status, Fluffy art/archives.
  - `library.rs` — import archive/folder → extract to library folder, read `modinfo.ini`, find preview.
  - `analyze.rs` — find mod roots, classify (REFramework / PAK / natives / root DLL), map targets.
  - `deploy.rs` — install/uninstall with layered ownership, backups, created-folder tracking; warn-only conflict check.
  - `archive.rs`, `modinfo.rs`, `refconfig.rs`, `vortex.rs`, `paths.rs`.
- **App layer** (`src-tauri/src/app.rs`): Tauri commands, game profiles, launch. Phase 2 adds `tools.rs`
  (Wand / trainers launched with the game).
- **Data** in `%APPDATA%\Hilt\`:
  `settings.json`, `games\<id>\library\<mod-id>\` (extracted files), `games\<id>\state.json`
  (installed mods, every file written with its size, folders Hilt created), `games\<id>\backups\`
  (originals Hilt overwrote).
- **Deploy by copying**, not hardlinks: Vortex already hardlinks files here; copies keep Hilt
  independent. Uninstall removes exactly the files in the manifest and restores backups.
- **Conflicts are warn-only**: if two mods write the same path, or a file is Vortex-managed
  (`vortex.deployment.*.json`), Hilt shows a warning and still lets you install.
- **Archives:** `.zip` and `.7z` built in (Rust crates). `.rar` via your installed 7-Zip in a later phase.

## 6. Build phases (each one tested before the next starts)

| Phase | Feature | How it's verified |
|---|---|---|
| 0 | Scaffold Tauri app, Wand-style shell (top bar, sidebar, game header, sections) | Release build runs on your PC; screenshot review |
| 1 | Add game (auto-detect Onimusha from known paths + manual pick), import zip/7z, classify, install/uninstall with manifest + backups, Off/On rows, warn-only conflicts | Rust unit tests on fixture archives; install/uninstall *Give Me Everything* into a **test copy** of the game folder and diff before/after |
| 2 | Tools section (launch Wand / trainers with the game), launch options. Play and the status panel already shipped in Phase 1 | Launch game from Hilt; REFramework log shows plugin loaded |
| 3 | PAK mods via `pak_mods`, natives via Loose File Loader switch | Install one PAK mod, launch, confirm in REFramework log + in game |
| 4 | Right-side mod card (preview, description, files, conflicts), search, profiles | UI review |
| 5 | Game discovery: Steam/GOG/Epic + drive scan (uses Everything if installed), more RE Engine games | Detects Onimusha on Desktop without manual pick |
| 6 | Watch Downloads for new mod archives; `.rar` support; optional Nexus `nxm://` links | Drop an archive → appears in library |
| 7 | Installer (NSIS) + app icon + update check | Clean install on your PC |

Research-only (no dates): Hilt-owned cheat toggles via a REFramework Lua bridge.

### Status (18 Nov 2026)
- **Phase 0 done.** Release build `target\release\hilt.exe` (5.2 MB) runs on the LOQ. UI checked
  through WebView2 DevTools captures (`tools/cdp.mjs`).
- **Phase 1 done.** 23 unit tests + 1 real-game test pass on Windows. The real-game test copies the
  Onimusha folder (small files) to a temp folder, installs *Give Me Everything* 1.7.0, checks every
  file, removes it, and checks files **and folders** are identical. The same flow was then clicked
  through the real UI on a throwaway copy.
- Bug found by the UI test and fixed: turning a mod off left an empty `reframework/data` folder.
  Hilt now records the folders it creates and removes only those.
- Next: Phase 2 (Play + Tools for Wand/trainers), then Phase 3, which needs one in-game test of a
  PAK mod from `pak_mods`.

## 7. Cheats (built 18 Nov 2026)

Hilt's own cheats, not Wand's. Wand's trainers and Pro features are its paid product and are not
copied or unlocked. Built by reverse engineering the game with REFramework:

1. `catalog/games/onimusha-wots/probe.lua` (read-only) dumped 889 classes from the class names in REFramework's
   `Enums_Internal.hpp`, then the live player object once a save was loaded.
2. Verified access path: `app.PlayerManager:getControllingPlayer()` → `cPlayerManageInfo`
   → `CharacterEntity` (`app.cPlayerCharacterEntity`), `Character` (`app.PlayerCharacter`),
   `_ContextHolder._ContextCore` (`app.cPlayerContextParam`).
3. `catalog/games/onimusha-wots/cheats.lua` (embedded in Hilt, installed to `reframework/autorun`) reads
   `reframework/data/hilt/cheats.ini`, applies cheats, handles F1–F8, and reports to
   `cheats_status.json` (hook status, live gauge values, hit counters). Hilt's Cheats page reads that.

| Cheat | How | Verified in game |
|---|---|---|
| God Mode / Ignore Hits (F1) | `cPlayerApplyDamage.isApplyDamage` → false | hook ok, awaiting hit test |
| Unlimited Health (F2) | `CharacterBase.addHealth` DAMAGE → 0 for the player, `checkHealthLeaveOne` → true, heal after hits | v1: can't die ✔, HP still dropped ✘ → v2 adds the `addHealth` hook, awaiting test |
| Unlimited Rikido (F3) | `RikidoSupporter._Guage._CurrentValue = _MaxValue` | readback 1130/1130 |
| Max Oni Power (F4) | `cPlayerContextParam.setOniEnergyToMax()` | readback 1210/1210 ✔ |
| Unlimited Oni Form (F5) | `setOniChangeEnergy(max, false)` | readback pending |
| Ultimate Always Ready (F6) | `set_OniUltimateAttackEnergy(max)` | readback pending |
| Max Skill Gauge (F7) | `Skill5Manager.set_Gauge(getGaugeMax())` | readback pending |
| Oni Vision Range ×2 (F8) | doubles `OniEyeActivationSupporter._Param` ranges, restores on off | readback 15 → 30 ✔ |

Hilt → game and hotkey → Hilt sync both verified live.

Still to build from Wand's list: Fast Bow Charge, Unlimited Buff Duration, Health Multiplier,
Auto Absorb Souls, Always Oni Form, Rikido Regeneration Multiplier, inventory cheats.

## 8. Vortex integration (next)

Researched in Vortex's source (`src/main/src/Application.ts`, `cli.ts`, `vortex-api/docs/EVENTS.md`):
- `--get/--set/--del` open Vortex's LevelDB directly, so they only work while Vortex is closed.
- `--install-archive <path>` is forwarded to a running Vortex.
- No CLI for enable/disable/deploy. So: a small **Hilt Bridge** Vortex extension
  (`%APPDATA%\Vortex\plugins\hilt-bridge`) with a token-protected localhost server. It reads
  `persistent.mods.onimushawayofthesword` and the active profile's `modState`, dispatches
  `SET_MOD_ENABLED(profileId, modId, enable)`, emits `mods-enabled` + `deploy-mods`, and
  `start-install(archivePath)`. Hilt shows Vortex's mods in its own UI and drives Vortex's
  deploy, so the two never fight over files.

## 9. Rules for the repo
- No AI attribution anywhere (no co-author lines, no "generated with").
- Plain README, no filler sections.
