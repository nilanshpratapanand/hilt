# Hilt feature matrix

Reference comparison dated 19 Nov 2026. Implementation statuses reviewed 3 Dec 2026. The [audit workbook](Hilt-implementation-audit.xlsx) lists source evidence for each row. Every feature found in the three reference apps is listed, including the
ones Hilt will deliberately skip. Evidence: **O** observed on this PC, **D** documented by the
vendor, **I** inferred, **U** unverified (see [INVESTIGATION.md](INVESTIGATION.md)).

Hilt status: **working**, **partial**, **absent**, **unverified**.
Priority: **core**, **optional module** (loaded only when used), **later**, **omitted** (with reason).
Acceptance criteria live with each milestone in [ROADMAP.md](ROADMAP.md).

Coverage is incomplete. Wand's JS bundles, trainer internals and runtime behaviour weren't
inspected, Cheat Engine isn't installed here, and the Vortex column is mostly documented behaviour.
This matrix doesn't claim full parity with any of them.

## A. Wand / WeMod

| ID | Feature | Reference & evidence | Hilt now | Hilt plan (simpler workflow) | Cost / upkeep | Priority |
|---|---|---|---|---|---|---|
| A1 | Find installed games across stores | "Get on $platform", "Install for free", store installer errors (O, strings) | Partial: multi-store discovery, cached scans, live progress and cancel are wired. | Read Steam/Epic/GOG/Xbox library files, then match a data table of known exes. No full-disk scan by default; an opt-in folder scan instead. | Low CPU; the known-game table needs upkeep | core, M4 |
| A2 | Add a game by its exe | "Add game .exe", drag the file (O) | Implemented: manual game executable picker. | Keep. Also accept `.lnk` shortcuts. | — | core |
| A3 | Search, favourites, recent, game lists | `app_search`, `favorite_button`, `sidebar_game_lists` (O) | Partial: multi-game title search and mod filters. Recent and pinned lists lack acceptance evidence. | Library search plus a recently-played row. Favourites as a pin. | Low | core, M4 |
| A4 | Game page | `title_header`, `trainer_meta` (O) | Implemented: game details with launch, stop and mod management. | Becomes the home of Play with my setup (ROADMAP §3–4). | — | core, M1 |
| A5 | Launch, attach, detect the game process | "must be launched by Wand" vs "launched outside of Wand" (O) | Partial: launch and running-state polling with executable-path checks. | Hilt keeps the handle of the process it starts (no polling). For store-launched games it watches by full exe path, only during a Play session. | Low | core, M1 |
| A6 | Compatibility checks (arch, game build) | `x64_expected`, "needs to be tested", "Copy game version" (O) | Partial: recorded player verdicts include game builds, fix reports fingerprint builds and assist manifests accept tested_builds. General mod compatibility gating remains open. | Fingerprint the exe (size, PE version, SHA-256 of the first 1 MB). Each cheat or mod set records which fingerprints it was tested on, and Hilt shows tested / untested / unknown. | Low; needs per-build test records | core, M1 |
| A7 | Cheat toggles | 46 `trainer_cheats_list` strings (O) | Partial: four game-specific assist catalogs with mixed verification status. | Finish verifying the 8, then add the rest of Wand's Onimusha list as game-specific Lua. | Per game, per update | core, M7 |
| A8 | Numeric controls (sliders, steppers) | Increase / Decrease actions; "Precision Controls" is Pro (O) | Implemented: typed number and slider controls exist in catalog and frontend. | Stepper or slider rows where an adapter exposes a value (e.g. health multiplier). Free. | Per cheat | core, M7 |
| A9 | Hotkeys: rebind, reset, global / per-game off | `mod_controls`, `trainer_hotkey` (O) | Partial: catalog-defined keys and a hotkeys switch exist. User rebinding remains unverified. | Click the key chip to rebind; reset to defaults; per-game off. | Low | core, M7 |
| A10 | Remember cheats between sessions ("Save mods"), reset values | `save_cheats_toggle`, "Reset mod values" (O) | Partial: per-game assist state persists. A universal reset-to-defaults action remains unverified. | Part of the game's saved setup. "Reset" restores defaults. | Low | core, M1 |
| A11 | Trainer catalogue, queue, requests, email notify | `unavailable_game`, `queue`, `trainer_notify` (O); needs a hosted service and a creator team (I) | Partial: a local portable assist catalog exists. A hosted request queue and email notifications were omitted in the roadmap. | **Omitted.** Hilt is local and has no content team. It shows "Cheats available / not available for this game" from its own adapter data. | Would need servers + staff | omitted |
| A12 | Trainer download, update and failure messages | Trainers downloaded to `%APPDATA%\Wand\App\trainers` (O); AV / firewall / activation errors (O) | Partial: catalog payloads are embedded and per-game installation state exists. Signed remote assist updates remain unverified. | Adapters ship inside Hilt or as signed data files. Every failure gets a named cause and one action (Fix, Retry, Restore, Get help). | Medium | core, M1 + M7 |
| A13 | In-game overlay | `overlay_game_x64.dll`, Win+G (O) | Implemented: native game HUD and overlay settings. Full-screen game compatibility needs runtime checks. | Keep using REFramework UI for RE Engine games. A generic overlay injects into every game and needs anti-cheat care. | High risk + upkeep | later, optional |
| A14 | Phone remote | `remote_button`, local port 1206 (O, I) | Deferred: no paired mobile remote route identified. | Later: a LAN page served only while toggled on, protected by a pairing code. | Medium | later, optional |
| A15 | Maps, live location, teleport, pins | `overlay_map_compass`, `teleport_education`, `live_location` (O) | Deferred: no general map, location or pin interface identified. | Needs per-game map data and coordinate hooks. Revisit only for a game with an open map source. | High content cost | later |
| A16 | Guides, boss guides, build planner, mission explorer, save editor | `game_guide`, `elden_ring_boss_guide`, `game_tools` (O) | Partial: the fix model supports written guides. No integrated boss guide, mission explorer or build planner identified. | Link to user-chosen external guides; no hosted content. | — | later |
| A17 | Clipping, highlights, video library | Bundled OBS / ffmpeg, ~60 MB (O) | Omitted from core in the original roadmap. No video capture or highlights page identified. | **Omitted from core**: it would add most of Hilt's size. "Open Windows Game Bar / OBS" shortcut instead. | Very high size | omitted (core) |
| A18 | Collections of games and mods | `game_collection`, `mod_collection_tabs` (O) | Open: the library has filters. User-defined game tags and portable mod loadouts lack a demonstrated workflow. | Mod side is covered by profiles (B10). Game tags later. | Low | later |
| A19 | AI assistant, support assistant | `assistant_*`, `support_assistant` (O) | Hosted assistant omitted from the original matrix. Optional BYOK supervision is proposed in master phase 6. | **Omitted**: hosted model cost. | Ongoing cost | omitted |
| A20 | Accessibility (high contrast, focus dot / crosshair overlay) | `accessibility_menu` (O) | Partial: keyboard and controller focus navigation exist. Accessibility acceptance remains open. | App: ARIA roles, full keyboard use, reduced motion, contrast check (M1). Crosshair overlay depends on A13. | Low | core (app), later (overlay) |
| A21 | Settings: theme, language, release channel, notifications | `settings_dialog` (124 strings) (O) | Partial: overlay settings are implemented. Global language, channel and update controls remain unverified. | Small settings page: data folder, hotkeys, updates, start with Windows (off). | Low | core, M4 |
| A22 | Account, Pro, daily time limit, boosts, rewards, ads | `time_limit_expired_dialog`, `pro_*`, `ad-view.js` (O) | Local management is available. The public site describes paid Plus as a proposal. Account billing and rewards lack shipped evidence. | **Omitted.** Hilt is free with no account and no ads. | — | omitted |
| A23 | Offline use | Trainer download needs network (O) | Partial: local library and mod deployment work offline. Remote feeds, downloads and reporting use the network. | Keep. Network only for update checks, and those can be turned off. | — | core |
| A24 | App updates | Squirrel + `api.wemod.com` (O) | Open: NSIS bundling is configured. A signed automatic updater was not identified. | Tauri updater against GitHub Releases, signed. Check on launch at most once a day. | Low | core, M8 |
| A25 | Session stats, streaks, NPS, polls, feedback dialogs | (O) | Player feedback exists for fixes and assists. Streaks, NPS and engagement dashboards were omitted in the roadmap. | **Omitted**: no telemetry. A "Report a problem" button copies a local diagnostics zip. | — | omitted |
| A26 | Game URL protocol (`wemod://titles/…`) | Squirrel log (O) | Open: in-app web downloads are captured. No registered game-launch URI protocol identified in desktop configuration. | `hilt://` only once there's something to link to (e.g. nxm handling). | Low | later |

## B. Vortex

| ID | Feature | Reference & evidence | Hilt now | Hilt plan | Cost / upkeep | Priority |
|---|---|---|---|---|---|---|
| B1 | Game support via game extensions | (D) | Partial: RE-oriented file analysis plus separate data-driven assist engine descriptors. | Data-driven game adapters (folders, mod roots, framework checks) as small TOML files. No plugin system. | Per game | core, M3 |
| B2 | Downloads, `nxm://` links | (D) | Partial: source browsing and download queue exist. nxm package handling remains unverified. | Watch the Downloads folder for new archives. `nxm://` only after reading the current Nexus API terms. | Medium | later, M8 |
| B3 | Import local archives | (D) | Implemented: local ZIP, 7z and folder imports. Direct RAR mod import is unsupported. | Add `.rar` through the user's 7-Zip if present. | Low | core, M8 |
| B4 | Install, enable / disable, remove | (D) | Implemented: library, install, disable and removal paths exist. | Keep. | — | core |
| B5 | Staging + deployment (hardlink / symlink / move), purge | (D) | Implemented in part: copy deployment, backups and layered restore. | Keep copying (independent of Vortex's hardlinks). Add "Restore game files" to remove all Hilt-deployed files. | Low | core, M1 |
| B6 | Recovery from interrupted operations | (D, general) | Partial: install journal, recovery and startup hook exist. Uninstall journaling remains open. | Write-ahead journal per operation, resumed or undone on next start. | Low | core, M1 |
| B7 | File conflicts and rules | (D) | Partial: conflicts detected and layers restored. Persistent per-file conflict rules remain open. | Remember the user's choice per file ("A wins over B"), applied silently next time. New conflicts ask once. | Low | core, M2 |
| B8 | Mod dependencies | (D) | Partial: framework setup and detection exist. General dependency graph and version solving remain open. | Mods declare needs (REFramework, Loose File Loader, PAK folder). Preflight fixes or explains each. | Low | core, M1 (framework) + M2 |
| B9 | Plugin load order (Bethesda `.esp` / `.esm`) | (D) | Open for the Skyrim adapter. No Bethesda load-order manager identified. | Only when a game that needs it is added. | High per game | later |
| B10 | Profiles | (D) | Open: named mod loadouts and switching were not identified. Controller mapping profiles are separate. | A setup = enabled mods + options + cheat values + launch options. Switching shows the diff, then applies it. | Low | core, M2 |
| B11 | Collections / mod lists | Collections browser in 2.x (D) | Open: cross-PC loadout restoration appears in the proposed Plus plan. Current cloud-folder backups cover saves. | Export/import a profile as one file listing mods and hashes (no redistribution of mod files). | Low | later |
| B12 | Installer formats (FOMOD; Fluffy options) | (D); Fluffy `modinfo.ini` (O) | Partial: Fluffy metadata and archive analysis exist. No FOMOD selection interpreter identified. | FOMOD when a FOMOD-using game is added. | Medium | later |
| B13 | Extensions API | (D) | Omitted in the original roadmap. The master spec separately proposes typed recipe and agent interfaces. | **Omitted** for now: game adapters cover the need without running third-party code. | — | omitted |
| B14 | External tools (launch tools with the game) | (D) | Open: game launch and specific tool integrations exist. No user-defined before/after launch sequence identified. | Tools list per game; optional "start before / after game". | Low | core, M2 |
| B15 | Mod update checks | Nexus API (D) | Open: feeds list provider cards. No installed-mod version reconciliation workflow identified. | Later, with B2. | Medium | later |
| B16 | Save-game backups | (D, some games) | Implemented: manual save backup and restore, plus separate cloud-folder snapshot workflows. | Optional zip of the save folder before Play, known per game. | Low | optional, M3 |
| B17 | Coexisting with Vortex | (O: 14 Vortex files in Onimusha) | Partial: Vortex ownership detection. Interactive bridge lacks implementation evidence. | Hilt Bridge extension shows and toggles Vortex mods in Hilt's UI (PLAN.md §8). | Medium | core, M2 |

## C. Cheat Engine (memory tools)

All of this lives in an **optional module**: a separate helper process that only exists while the
Memory tools page is open. Used only on single-player/offline games and Hilt's own test process.

| ID | Feature | Reference & evidence | Hilt now | Hilt plan | Cost / upkeep | Priority |
|---|---|---|---|---|---|---|
| C1 | Process picker, architecture match | (D) | No general user-facing implementation of this workbench feature identified. The app contains a per-game assist runtime. | List processes with icon, arch and a "probably protected" warning. Helper matches the target's architecture, as Wand's x86/x64 TrainerHost does (O). | Low | optional, M5 |
| C2 | Exact-value scan | (D) | No general user-facing implementation of this workbench feature identified. The app contains a per-game assist runtime. | One field with a type dropdown. Results stream in with a count. | Medium | optional, M5 |
| C3 | Unknown initial value; changed / unchanged / increased / decreased | (D) | No general user-facing implementation of this workbench feature identified. The app contains a per-game assist runtime. | Same panel, "Next scan" buttons with plain names. | Medium | optional, M5 |
| C4 | Data types | (D) | No general user-facing implementation of this workbench feature identified. The app contains a per-game assist runtime. | M5: i8/16/32/64, f32, f64. M6: strings, byte patterns (AOB with `??` wildcards). | Low | optional, M5–M6 |
| C5 | Memory region filters | (D) | No general user-facing implementation of this workbench feature identified. The app contains a per-game assist runtime. | Writable private memory by default; toggles for module images and executable memory. | Low | optional, M5 |
| C6 | Address list, edit, freeze | (D) | No general user-facing implementation of this workbench feature identified. The app contains a per-game assist runtime. | Pin results to a list; edit value; freeze (re-write every 100 ms only while frozen entries exist). | Low | optional, M5 |
| C7 | Pointer scan / pointer maps | (D) | No general user-facing implementation of this workbench feature identified. The app contains a per-game assist runtime. | Bounded depth and offset; runs as a cancellable job. | High | optional, later |
| C8 | Memory viewer (hex) | (D) | No general user-facing implementation of this workbench feature identified. The app contains a per-game assist runtime. | Read-only hex view first. | Medium | optional, M6 |
| C9 | Disassembler | (D) | No general user-facing implementation of this workbench feature identified. The app contains a per-game assist runtime. | Read-only view with an MIT-licensed decoder (license checked before adding). | Medium | optional, later |
| C10 | Debugger ("find what writes to this address") | VEH debugger (D) | No general user-facing implementation of this workbench feature identified. The app contains a per-game assist runtime. | Later at the earliest. Intrusive, and triggers anti-cheat. | High risk | later |
| C11 | Structure dissect | (D) | No general user-facing implementation of this workbench feature identified. The app contains a per-game assist runtime. | Typed view of a region with saved field names. | Medium | optional, M6 |
| C12 | Cheat table (`.CT`) import / export | (D); Wand ships CELib for CE scripts (O) | No general user-facing implementation of this workbench feature identified. The app contains a per-game assist runtime. | Read addresses, descriptions and types as data. Scripts are shown as text and **never run on import**. | Medium | optional, M6 |
| C13 | Lua and auto-assembler scripting | (D) | Omitted from the generic memory workbench in the original plan. | **Omitted**: arbitrary code execution and a large compatibility surface. | — | omitted |
| C14 | Build stand-alone trainers | (D) | Omitted from the generic memory workbench in the original plan. | **Omitted.** Hilt itself is the trainer UI. | — | omitted |
| C15 | Speedhack, Mono/.NET/Java inspection, kernel driver | (D) | Omitted from the generic memory workbench in the original plan. | **Omitted.** A kernel driver is a security risk; the others are niche. | — | omitted |

## D. Hilt-specific

| ID | Feature | Hilt now | Plan | Priority |
|---|---|---|---|---|
| D1 | Play with my setup (one click) | Partial: game launch, dry-run planning and recovery exist. One coordinated preflight-to-restore acceptance run remains open. | ROADMAP §3, §7 | core, M1 |
| D2 | REFramework settings switches | Implemented: REFramework configuration switches. | Becomes an automatic preflight fix | core |
| D3 | `_storage_` mirroring for AnkerGames-style builds | Implemented: storage mirroring in mod analysis. | Keep | core |
| D4 | AnyPS5-ported games as library entries | Open: custom executables can be registered. No AnyPS5-specific adapter or acceptance result identified. | Treat as a custom exe once AnyPS5 has releases | later |
