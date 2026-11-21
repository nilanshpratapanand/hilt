# Hilt investigation — 19 Nov 2026

What Hilt is today, what Wand, Vortex and Cheat Engine actually do, and what was measured. The plan
built on this is in [ROADMAP.md](ROADMAP.md), and the feature-by-feature list is in
[FEATURES.md](FEATURES.md). The earlier design doc, [PLAN.md](PLAN.md), is unchanged and still
describes the RE Engine install rules and the cheat work.

Evidence labels used in all three docs:

- **Observed**: seen directly on this PC (files, version info, logs, measurements, screenshots).
- **Documented**: stated in an official source (linked at the bottom).
- **Inferred**: a conclusion from observed evidence, with the reasoning given.
- **Unverified**: not inspected, or couldn't be inspected. The reason is given.

Machine: Lenovo LOQ, AMD Ryzen 5 7235HS (8 logical cores), 23.7 GB RAM, Windows 11 Home 25H2,
WebView2 157.0.4341.60, Rust 1.98.0, Node 24.18.0.

## 1. Hilt's current state (verified)

### Where it is and how it's built

| Item | Finding |
|---|---|
| Location | `C:\Users\Nilansh\Desktop\Projects\hilt`. `build.log` still names the old path `Desktop\hilt`, so the folder has moved since the last release build. |
| Version control | **Not a git repository.** No history, no way to review or revert a change. |
| Agent notes | No `AGENTS.md` or `CLAUDE.md`. Docs are `README.md` and `docs/PLAN.md`. |
| Shell | Tauri 2.12 (Rust, edition 2024) + WebView2. Window is frameless, 1360×860 default, 1100×680 minimum. |
| Front end | Vite 8 + TypeScript 7, no UI framework. `src/main.ts` (1,013 lines) builds the UI from HTML strings (`innerHTML` in 18 places). Lucide icons, bundled Plus Jakarta Sans. |
| Core | Workspace crate `hilt-core` (no UI code): `games`, `library`, `analyze`, `deploy`, `archive`, `modinfo`, `refconfig`, `vortex`, `paths`. |
| App layer | `src-tauri/src/app.rs` (21 Tauri commands), `cheats.rs` (embedded REFramework Lua script). |
| Release profile | LTO, `opt-level = "s"`, stripped, `panic = "abort"`. `hilt.exe` is 5,260,800 bytes. Front-end bundle 138 KB (JS 55 KB, CSS 23.5 KB, fonts). |
| Installer | NSIS target is configured, but there is no `bundle` folder, so **no installer has been built**. |
| Data | `%APPDATA%\Hilt\settings.json` holds one game (Onimusha, AnkerGames build on the Desktop). Per-game library, `state.json` and backups are created when mods are imported. |

### Features and their real status

| Feature | Status | Notes |
|---|---|---|
| Add game by exe, auto-detect Onimusha (Steam libraries + Desktop roots) | Working | One known game in the table. |
| Import `.zip` / `.7z` / folder, drag and drop | Working | `.rar` not supported. |
| Classify RE Engine mods (REFramework, PAK, natives, root DLL + `_storage_`) | Working | 6 unit tests. PAK loading from `pak_mods` is **not yet confirmed in game** (PLAN.md §3). |
| Install / uninstall with manifest, backups, created-folder tracking | Working | Restores folder exactly in tests. See crash-safety gap below. |
| Fluffy `modinfo.ini` options | Working | User picks an option before install. |
| Warn-only conflicts, incl. Vortex-managed files | Working | Detects 14 Vortex-managed files in Onimusha. |
| REFramework settings switches (Loose File Loader, PAK folder) | Working | Refuses while the game runs. |
| Launch game | Partial | Spawns the exe. No setup check, no tracking of the launched process. |
| Cheats page (8 Onimusha cheats via Hilt's Lua script, F1–F8, live readback) | Partial | Hooks load. Several cheats are still "readback pending" or "awaiting hit test" (PLAN.md §7). |
| Vortex mods shown in Hilt | Absent | Sidebar says "Mods 0" while Vortex manages 14 files. Bridge designed in PLAN.md §8, not built. |
| Profiles, Play-with-setup, game discovery beyond Onimusha, memory tools, installer, updates | Absent | |

### Tests

`cargo test --workspace` on 19 Nov: **24 passed, 0 failed** (23 in `hilt-core`, 1 in `cheats.rs`).
The real-game test (`core/tests/real_game.rs`) **was skipped**: it returns early unless
`HILT_E2E_GAME` and `HILT_E2E_ARCHIVE` are set, and cargo still reports that as "ok". PLAN.md says
it passed on 18 Nov, but that wasn't re-run today. No front-end tests exist.

### Design language (from `src/styles.css`, the source of truth)

| Token | Value | Token | Value |
|---|---|---|---|
| `--bg` | `#0e0f11` | `--text` | `#f3f4f6` |
| `--bg-side` | `#131416` | `--muted` | `#8b9099` |
| `--panel` / `-2` / `-3` | `#18191c` / `#1e2023` / `#26282c` | `--dim` | `#5f646d` |
| `--line` / `-2` | white 7% / 12% | `--accent` | `#c8f031` (lime) |
| `--teal` | `#1fc7b6` | `--warn` / `--bad` / `--good` | `#f5c542` / `#ff6b6b` / `#7ddc6f` |
| `--r-card` / `--r-row` | 16px / 12px | `--ease` | `cubic-bezier(.2,.8,.2,1)` |

Patterns: top bar with back/forward, home and a search pill; left sidebar with a game card (Cheats,
Mods, Game folder) and a game list; a game header with cover, Install mod / Play split button;
collapsible sections of rows with an Off|On segmented control and a key chip; a right column with
Game status and Cheat engine cards. Pill radius 999px. PLAN.md lists slightly different hex values
(`#111214`), and the CSS wins.

Screens checked at 1360×860 and 1100×680 through DevTools capture: the layout holds at both sizes.
Below 1240px the right column moves under the main column, so at the minimum size Game status and
the REFramework switches are only reachable by scrolling.

### Technical debt and risks found in the code

1. **No git.** Nothing is reviewable or revertable. Fix before any implementation.
2. **Install isn't crash-safe.** `Deployer::install` rolls back in memory on error, and
   `state.json` is written only after success. If Hilt is killed or the PC loses power mid-install,
   copied files and backups stay in the game folder with no record, and Hilt can't undo them.
3. **No per-game lock.** Commands load `state.json`, change it and save it. Two overlapping
   commands could overwrite each other. The UI's `S.busy` guard is the only protection.
4. **Blocking file work inside async commands.** All commands are `async fn` doing synchronous
   disk I/O on Tauri's async runtime. The UI thread isn't blocked, but long jobs can't report
   progress or be cancelled.
5. **Every view rescans everything.** `build_game_view` re-lists the library, re-analyzes every mod
   and re-parses Vortex manifests on each view and toggle. Fine with one mod, but the cost grows
   with total file count.
6. **Cover art goes over IPC as base64.** `game_art` sends wallpaper (≤ 8 MB) and logo (≤ 4 MB) as
   data URLs, which costs memory and delays the first paint.
7. **Polling.** The Cheats page polls `cheat_state` every 1.5 s, paused only when the window is
   hidden. Each poll also runs `frameworks()`, which re-parses Vortex manifests.
8. **Process check by name.** `is_running` spawns `tasklist` and matches the exe *name*, so any
   process with the same name blocks mod changes.
9. **Accessibility gaps.** `:focus-visible` is styled, but there is only one `aria-*`/`role`
   attribute in the UI code, no `prefers-reduced-motion` handling, and an infinite pulse animation.

## 2. Reference applications

### 2.1 Wand / WeMod (observed on this PC, 19 Nov 2026)

**What the two paths are.** They are **one application**, not two. Wand is WeMod's rebrand
(observed: product "Wand", company "WeMod LLC", a `wand_brand_transition_dialog` string group, and
both `%APPDATA%\WeMod` and `%APPDATA%\Wand` profiles).

| File | Size | Version info | Role |
|---|---|---|---|
| `Local\Wand\Wand.exe` | 523,576 | Wand 12.73.0, WeMod | Squirrel launcher stub. Starts the real app in `app-12.73.0`. |
| `Local\Wand\WeMod.exe` | 245,560 | "Wand-Migrator", Wand.App.Migrator 1.0.0.0, WeMod LLC | WeMod → Wand migration shim (inferred from name and description). |
| `Local\Wand\Update.exe` | 1,933,112 | none | Squirrel updater. Log: checks `api.wemod.com/client/channels/stable`. |
| `app-12.73.0\Wand.exe` | 246,006,584 | Wand 12.73.0, original name `electron.exe` | The Electron app. |
| `app-12.73.0\WeMod.exe` | 55,608 | not inspected | Unverified (probably a compatibility shim). |
| `packages\Wand-12.73.0-full.nupkg` | 277,945,817 | | Full update package. |

The Squirrel log shows the first launch came from a `wemod://titles/110498` link, so the website
opens game pages in the app through a URL protocol.

**Inside the app** (read from the `app.asar` index without extracting or running anything):
963 files, 197 MB including unpacked natives. There are two parallel renderer bundles, `app-*` and
`overlay-*`, so the in-game overlay is a second web UI. The `en-US.json` string table holds 2,138
strings in about 230 feature groups, which serves as the feature inventory.

**Native components** (`app.asar.unpacked\static\unpacked`), all checked binaries Authenticode-signed
by WeMod LLC:

| Component | Evidence | What it tells Hilt |
|---|---|---|
| `trainerlib\TrainerHost_x64.exe` / `_x86.exe` ("Wand Trainer Host") | Observed | Trainers run in a **separate host process, one per architecture**. The strings `x64_expected` / `x86_expected` confirm the arch match. |
| `TrainerLib_x64/x86.dll` 6.0.0.0, "Provides APIs that power WeMod trainers" | Observed | Shared trainer runtime. |
| `CELib_x64/x86.dll` 6.0.0.0, "Provides CE script compatibility to WeMod trainers" | Observed | Wand runs Cheat-Engine-style scripts inside its own runtime. |
| Plugins: TrainerLib, ContractRuntime, InputCapture, LuaExecutor, Overlay, UnityCodeReader, CodeDecompiler | Observed (names) | Hotkeys, Lua, Unity introspection and the overlay are separate modules. Internals unverified. |
| `tophat_service_x64/x86.dll` 2.9.0 "TopHat Service" | Observed | Role unverified. |
| Per-game trainers `%APPDATA%\Wand\App\trainers\Trainer_47140_7ec4e6fad0.dll` (2,016,056 B), also in the WeMod profile | Observed | **Trainers aren't shipped with the app.** Each game's trainer is downloaded on demand. The `kcd.log` beside it suggests title 47140 is Kingdom Come (inferred). |
| `overlay\overlay_game.dll` / `_x64.dll` 1.0.20 + `overlay_addon.node` | Observed | Overlay is an injected DLL (Win+G, per the strings). |
| `capture\` libobs, ffmpeg, x264, `we-graphics-hook64.dll`, ~60 MB | Observed | Clipping/highlights use a bundled OBS engine. `static/data/autoclip_ranked.json` is 3.2 MB. |
| `auxiliary\WandAuxiliaryService.exe` 12.0.0, `GameLauncher.exe`, `System.Management.Automation.dll` | Observed | Helper for launching games, with PowerShell hosting. No Windows service is registered right now. Exact role unverified. |
| `%APPDATA%\Wand\service-ports.json`: `wand_desktop` on localhost port 1206 | Observed | Local server, probably used by the Remote mobile app (inferred from the `remote_*` strings). |
| `preload\ad-view.js`, `rewarded-ad-view.js`, `analytics-frame.js` | Observed | Ads and analytics are built in. |

**Workflows confirmed by the string table** (observed text, not runtime behaviour):

- *Launch*: "These mods require the game to be launched by Wand", "The game must be launched outside
  of Wand before pressing Play", "Launch outside Wand", "Launch without mods". Wand supports both
  launch-then-inject and attach-to-running, chosen per trainer.
- *Failure handling*: elevation denied, anti-virus quarantined files ("Fix" / "Reinstall Now"),
  firewall, wrong architecture, "your game version might not be compatible", activation failed.
  Each has its own message and action, which is a good model for Hilt's error design.
- *Version handling*: "$game was updated on $platform and needs to be tested", "Some mods are being
  updated", "Copy game version". Compatibility is tracked per game build by their team.
- *Controls*: toggles, Apply / Increase / Decrease / Previous / Next actions, custom keybinds,
  "Reset all keybinds", "Reset mod values", "Save mods" (re-apply on next launch), global and
  per-game hotkey disable. Sliders ("Precision Controls") are a paid feature.
- *Content*: upcoming-games queue, boosts/voting, "notify me" email, creators. Trainers come from a
  hosted service and a creator team.
- *Extras*: overlay, remote phone app, maps with live location, teleport and pins, game guides,
  boss guides, game tools (Build Planner, Mission Explorer, Save Editor), AI assistant, videos and
  auto-clipping, collections, accessibility (focus dot / crosshair overlay, high contrast).
- *Monetisation*: free plan with a daily time limit ("You've reached the 1 hour daily limit"),
  Pro, boosts, rewards, ads.

**Not inspected:** the JS bundles (IPC channel names, API endpoints, routes), trainer DLL internals,
the auxiliary service, and runtime behaviour. Wand wasn't launched. REA's Electron analysis was the
planned route for the JS bundles, but this PC's permission policy blocked running the REA package
(see §2.4). Nothing here claims parity for those areas.

### 2.2 Vortex

- **Observed on this PC:** `%APPDATA%\Vortex` exists (it includes a `baldursgate3` folder).
  Onimusha has Vortex deployment manifests listing 14 files (REFramework). The Vortex install
  folder and version were **not found** in `Program Files`, so the local version is unverified.
- **Documented:** GPL-3.0. The latest release seen is 2.9.0 (Nov 2026). Recent releases added health
  checks, an external-mod install flow, a collections browser and load-order speedups.
- **From PLAN.md §8 (source read on 18 Nov, not re-read today):** `--install-archive` forwards to a
  running Vortex. `--get/--set` only work while Vortex is closed. There is no CLI for
  enable/disable/deploy, hence the planned Hilt Bridge extension.
- Everything else in the Vortex column of FEATURES.md (staging, purge, rules, load order, FOMOD,
  profiles, collections) is general documented Vortex behaviour, not checked on this PC.

### 2.3 Cheat Engine

- **Not installed on this PC**, so nothing here was observed locally.
- **Documented:** 7.7 released end of May 2026, the first official build with Linux. Source repo
  `cheat-engine/cheat-engine` describes "a development environment focused on modding games and
  applications for personal use", with Lua, auto-assembler code (`{$luacode}`, `{$C}`), D3D overlay,
  Mono/.NET and Java inspection, a VEH debugger, speedhack, and an optional kernel driver.
- **License: unverified.** The repo page shown doesn't state one. Hilt won't reuse Cheat Engine
  code. It implements its own scanner, and `.CT` import reads the table as data only.
- Wand ships `CELib` for "CE script compatibility", which shows CE tables are the de-facto content
  format worth reading.

### 2.4 REA (Reverse Engineer Anything)

- Found a source checkout of `rea-agents` 6.8.0 at `Desktop\Projects\Harrowmere\rea-rea-agents-6.8.0`.
  Its skill file (`.agents/skills/reverse-engineer-anything/SKILL.md`, v49) was read. REA's MCP
  server is **not registered** in this session, there's no `rea` CLI on PATH, and no native engine
  (Ghidra, Hopper, IDA) is installed.
- Per the skill, the right route for Wand was `analyze-javascript-application` on `app.asar`, which
  needs no native engine. Running it via `npx rea-agents` **was blocked by the PC's permission
  policy**, so REA analysis was not performed. Instead, the ASAR index and two text files were read
  with a small read-only script (`hilt-research\asar-index.mjs`).
- Native analysis of trainer DLLs needs Ghidra, Hopper or IDA, and isn't needed for Hilt's design.

### 2.5 AnyPS5 (what it is)

An open-source project (`github.com/boykopovar/AnyPS5`, GPL-2.0-only) that relinks PS5 game
executables into native Windows and Linux programs instead of emulating the console. The user must
supply the decrypted game files, which means a jailbroken PS5. The GitHub repo lists no release, and
press reports describe v0.1.x builds with a handful of games reaching playable. It has no mod,
plugin or launcher API.

**For Hilt:** nothing to integrate now. A sensible later step is letting a user add an AnyPS5-ported
executable as a game like any other custom exe. It stays a roadmap note, not a dependency.

## 3. Performance baseline (measured 19 Nov 2026)

Release build `target\release\hilt.exe` from 18 Nov, Onimusha selected (opens on the Cheats tab, 3
cheats on, 0 mods), WebView2 157. Scripts: `Desktop\Projects\hilt-research\measure.ps1` and
`paint.ps1`, 3 runs each. All runs are **warm** (files cached). Cold start wasn't measured because
that needs a reboot.

| Metric | Result | Method |
|---|---|---|
| Process start → native window | 79–113 ms | `MainWindowHandle` poll |
| Process start → WebView navigation start | 574–589 ms | `performance.timeOrigin` − process start time |
| Navigation → first contentful paint | 236–328 ms | Paint timing via DevTools. DOM is ready at ~50 ms, so the gap is waiting for IPC data. |
| **Process start → first content** | **810–915 ms** | Sum of the two above |
| Processes in tree | 7 (`hilt.exe` + 6 `msedgewebview2.exe`) | WMI parent chain |
| Memory, 5 s after start | 414–443 MB working set, 269–320 MB private | Sum over the tree |
| `hilt.exe` alone | 28 MB working set | |
| Largest WebView2 processes | 111, 105, 91, 37, 21, 19 MB | |
| Idle CPU over 30 s (Cheats tab, polling active) | 844 ms CPU = 0.35% of 8 cores | `TotalProcessorTime` delta over the tree |
| Release exe / front-end bundle | 5.26 MB / 138 KB | File size |

**Not measured yet:** cold start, installer size (none built), UI response during deploys, large
libraries (no fixture), anything in-game. The polling cost wasn't separated from WebView2's own
idle work.

## 4. Sources (accessed 19 Nov 2026)

- Local: `C:\Users\Nilansh\AppData\Local\Wand` (Wand 12.73.0), `%APPDATA%\Wand`, `%APPDATA%\WeMod`,
  `%APPDATA%\Vortex`, the Hilt repo, REA 6.8.0 checkout. Research copies are kept outside the repo
  in `C:\Users\Nilansh\Desktop\Projects\hilt-research\` (ASAR file list, string table, scripts,
  screenshots).
- AnyPS5 repository: https://github.com/boykopovar/AnyPS5
- AnyPS5 coverage: https://www.tomshardware.com/video-games/playstation/open-source-anyps5-dumps-emulation-to-run-playstation-5-console-games-natively-on-pc-amd-zen-2-architecture-enables-proton-like-binary-translation-for-windows-and-linux and https://pasqualepillitteri.it/en/news/24952/anyps5-five-playable-ps5-games-pc-minecraft
- Cheat Engine source: https://github.com/cheat-engine/cheat-engine
- Cheat Engine 7.7 with Linux: https://www.gamingonlinux.com/2026/06/cheat-engine-now-has-a-linux-version-released/page=1/
- Vortex repository and license: https://github.com/Nexus-Mods/Vortex
- Vortex 2.9.0 release notes: https://newreleases.io/project/github/Nexus-Mods/Vortex/release/v2.9.0
- Vortex 2.5.0 release notes: https://newreleases.io/project/github/Nexus-Mods/Vortex/release/v2.5.0
- REA: https://github.com/morluto/rea (skill read from the local 6.8.0 checkout)
