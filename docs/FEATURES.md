# Hilt feature matrix

Last updated 19 Nov 2026. Every feature found in the three reference apps is listed, including the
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
| A1 | Find installed games across stores | "Get on $platform", "Install for free", store installer errors (O, strings) | partial: Onimusha only, Steam libraries + Desktop | Read Steam/Epic/GOG/Xbox library files, then match a data table of known exes. No full-disk scan by default; an opt-in folder scan instead. | Low CPU; the known-game table needs upkeep | core, M4 |
| A2 | Add a game by its exe | "Add game .exe", drag the file (O) | working | Keep. Also accept `.lnk` shortcuts. | — | core |
| A3 | Search, favourites, recent, game lists | `app_search`, `favorite_button`, `sidebar_game_lists` (O) | partial: mod search box, single game | Library search plus a recently-played row. Favourites as a pin. | Low | core, M4 |
| A4 | Game page | `title_header`, `trainer_meta` (O) | working | Becomes the home of Play with my setup (ROADMAP §3–4). | — | core, M1 |
| A5 | Launch, attach, detect the game process | "must be launched by Wand" vs "launched outside of Wand" (O) | partial: spawn only, name-based `tasklist` check | Hilt keeps the handle of the process it starts (no polling). For store-launched games it watches by full exe path, only during a Play session. | Low | core, M1 |
| A6 | Compatibility checks (arch, game build) | `x64_expected`, "needs to be tested", "Copy game version" (O) | absent | Fingerprint the exe (size, PE version, SHA-256 of the first 1 MB). Each cheat or mod set records which fingerprints it was tested on, and Hilt shows tested / untested / unknown. | Low; needs per-build test records | core, M1 |
| A7 | Cheat toggles | 46 `trainer_cheats_list` strings (O) | partial: 8 Onimusha cheats, some not verified in game | Finish verifying the 8, then add the rest of Wand's Onimusha list as game-specific Lua. | Per game, per update | core, M7 |
| A8 | Numeric controls (sliders, steppers) | Increase / Decrease actions; "Precision Controls" is Pro (O) | absent | Stepper or slider rows where an adapter exposes a value (e.g. health multiplier). Free. | Per cheat | core, M7 |
| A9 | Hotkeys: rebind, reset, global / per-game off | `mod_controls`, `trainer_hotkey` (O) | partial: fixed F1–F8, master switch | Click the key chip to rebind; reset to defaults; per-game off. | Low | core, M7 |
| A10 | Remember cheats between sessions ("Save mods"), reset values | `save_cheats_toggle`, "Reset mod values" (O) | partial: `cheats.ini` persists | Part of the game's saved setup. "Reset" restores defaults. | Low | core, M1 |
| A11 | Trainer catalogue, queue, requests, email notify | `unavailable_game`, `queue`, `trainer_notify` (O); needs a hosted service and a creator team (I) | — | **Omitted.** Hilt is local and has no content team. It shows "Cheats available / not available for this game" from its own adapter data. | Would need servers + staff | omitted |
| A12 | Trainer download, update and failure messages | Trainers downloaded to `%APPDATA%\Wand\App\trainers` (O); AV / firewall / activation errors (O) | partial: detects an outdated cheat script | Adapters ship inside Hilt or as signed data files. Every failure gets a named cause and one action (Fix, Retry, Restore, Get help). | Medium | core, M1 + M7 |
| A13 | In-game overlay | `overlay_game_x64.dll`, Win+G (O) | absent: REFramework's own in-game menu (Insert) is used | Keep using REFramework UI for RE Engine games. A generic overlay injects into every game and needs anti-cheat care. | High risk + upkeep | later, optional |
| A14 | Phone remote | `remote_button`, local port 1206 (O, I) | absent | Later: a LAN page served only while toggled on, protected by a pairing code. | Medium | later, optional |
| A15 | Maps, live location, teleport, pins | `overlay_map_compass`, `teleport_education`, `live_location` (O) | absent | Needs per-game map data and coordinate hooks. Revisit only for a game with an open map source. | High content cost | later |
| A16 | Guides, boss guides, build planner, mission explorer, save editor | `game_guide`, `elden_ring_boss_guide`, `game_tools` (O) | absent | Link to user-chosen external guides; no hosted content. | — | later |
| A17 | Clipping, highlights, video library | Bundled OBS / ffmpeg, ~60 MB (O) | absent | **Omitted from core**: it would add most of Hilt's size. "Open Windows Game Bar / OBS" shortcut instead. | Very high size | omitted (core) |
| A18 | Collections of games and mods | `game_collection`, `mod_collection_tabs` (O) | absent | Mod side is covered by profiles (B10). Game tags later. | Low | later |
| A19 | AI assistant, support assistant | `assistant_*`, `support_assistant` (O) | — | **Omitted**: hosted model cost. | Ongoing cost | omitted |
| A20 | Accessibility (high contrast, focus dot / crosshair overlay) | `accessibility_menu` (O) | partial: focus ring only | App: ARIA roles, full keyboard use, reduced motion, contrast check (M1). Crosshair overlay depends on A13. | Low | core (app), later (overlay) |
| A21 | Settings: theme, language, release channel, notifications | `settings_dialog` (124 strings) (O) | absent | Small settings page: data folder, hotkeys, updates, start with Windows (off). | Low | core, M4 |
| A22 | Account, Pro, daily time limit, boosts, rewards, ads | `time_limit_expired_dialog`, `pro_*`, `ad-view.js` (O) | — | **Omitted.** Hilt is free with no account and no ads. | — | omitted |
| A23 | Offline use | Trainer download needs network (O) | working: fully local | Keep. Network only for update checks, and those can be turned off. | — | core |
| A24 | App updates | Squirrel + `api.wemod.com` (O) | absent | Tauri updater against GitHub Releases, signed. Check on launch at most once a day. | Low | core, M8 |
| A25 | Session stats, streaks, NPS, polls, feedback dialogs | (O) | — | **Omitted**: no telemetry. A "Report a problem" button copies a local diagnostics zip. | — | omitted |
| A26 | Game URL protocol (`wemod://titles/…`) | Squirrel log (O) | absent | `hilt://` only once there's something to link to (e.g. nxm handling). | Low | later |

## B. Vortex

| ID | Feature | Reference & evidence | Hilt now | Hilt plan | Cost / upkeep | Priority |
|---|---|---|---|---|---|---|
| B1 | Game support via game extensions | (D) | partial: one built-in RE Engine adapter | Data-driven game adapters (folders, mod roots, framework checks) as small TOML files. No plugin system. | Per game | core, M3 |
| B2 | Downloads, `nxm://` links | (D) | absent | Watch the Downloads folder for new archives. `nxm://` only after reading the current Nexus API terms. | Medium | later, M8 |
| B3 | Import local archives | (D) | working: zip, 7z, folder | Add `.rar` through the user's 7-Zip if present. | Low | core, M8 |
| B4 | Install, enable / disable, remove | (D) | working | Keep. | — | core |
| B5 | Staging + deployment (hardlink / symlink / move), purge | (D) | working: copy + backups; no purge-all | Keep copying (independent of Vortex's hardlinks). Add "Restore game files" to remove all Hilt-deployed files. | Low | core, M1 |
| B6 | Recovery from interrupted operations | (D, general) | **absent**: rollback only in memory | Write-ahead journal per operation, resumed or undone on next start. | Low | core, M1 |
| B7 | File conflicts and rules | (D) | partial: warn-only detection, no saved rules | Remember the user's choice per file ("A wins over B"), applied silently next time. New conflicts ask once. | Low | core, M2 |
| B8 | Mod dependencies | (D) | absent: REFramework presence shown only | Mods declare needs (REFramework, Loose File Loader, PAK folder). Preflight fixes or explains each. | Low | core, M1 (framework) + M2 |
| B9 | Plugin load order (Bethesda `.esp` / `.esm`) | (D) | n/a for RE Engine | Only when a game that needs it is added. | High per game | later |
| B10 | Profiles | (D) | absent | A setup = enabled mods + options + cheat values + launch options. Switching shows the diff, then applies it. | Low | core, M2 |
| B11 | Collections / mod lists | Collections browser in 2.x (D) | absent | Export/import a profile as one file listing mods and hashes (no redistribution of mod files). | Low | later |
| B12 | Installer formats (FOMOD; Fluffy options) | (D); Fluffy `modinfo.ini` (O) | partial: Fluffy options | FOMOD when a FOMOD-using game is added. | Medium | later |
| B13 | Extensions API | (D) | — | **Omitted** for now: game adapters cover the need without running third-party code. | — | omitted |
| B14 | External tools (launch tools with the game) | (D) | absent (PLAN Phase 2) | Tools list per game; optional "start before / after game". | Low | core, M2 |
| B15 | Mod update checks | Nexus API (D) | absent | Later, with B2. | Medium | later |
| B16 | Save-game backups | (D, some games) | absent | Optional zip of the save folder before Play, known per game. | Low | optional, M3 |
| B17 | Coexisting with Vortex | (O: 14 Vortex files in Onimusha) | partial: detects and warns | Hilt Bridge extension shows and toggles Vortex mods in Hilt's UI (PLAN.md §8). | Medium | core, M2 |

## C. Cheat Engine (memory tools)

All of this lives in an **optional module**: a separate helper process that only exists while the
Memory tools page is open. Used only on single-player/offline games and Hilt's own test process.

| ID | Feature | Reference & evidence | Hilt now | Hilt plan | Cost / upkeep | Priority |
|---|---|---|---|---|---|---|
| C1 | Process picker, architecture match | (D) | absent | List processes with icon, arch and a "probably protected" warning. Helper matches the target's architecture, as Wand's x86/x64 TrainerHost does (O). | Low | optional, M5 |
| C2 | Exact-value scan | (D) | absent | One field with a type dropdown. Results stream in with a count. | Medium | optional, M5 |
| C3 | Unknown initial value; changed / unchanged / increased / decreased | (D) | absent | Same panel, "Next scan" buttons with plain names. | Medium | optional, M5 |
| C4 | Data types | (D) | absent | M5: i8/16/32/64, f32, f64. M6: strings, byte patterns (AOB with `??` wildcards). | Low | optional, M5–M6 |
| C5 | Memory region filters | (D) | absent | Writable private memory by default; toggles for module images and executable memory. | Low | optional, M5 |
| C6 | Address list, edit, freeze | (D) | absent | Pin results to a list; edit value; freeze (re-write every 100 ms only while frozen entries exist). | Low | optional, M5 |
| C7 | Pointer scan / pointer maps | (D) | absent | Bounded depth and offset; runs as a cancellable job. | High | optional, later |
| C8 | Memory viewer (hex) | (D) | absent | Read-only hex view first. | Medium | optional, M6 |
| C9 | Disassembler | (D) | absent | Read-only view with an MIT-licensed decoder (license checked before adding). | Medium | optional, later |
| C10 | Debugger ("find what writes to this address") | VEH debugger (D) | absent | Later at the earliest. Intrusive, and triggers anti-cheat. | High risk | later |
| C11 | Structure dissect | (D) | absent | Typed view of a region with saved field names. | Medium | optional, M6 |
| C12 | Cheat table (`.CT`) import / export | (D); Wand ships CELib for CE scripts (O) | absent | Read addresses, descriptions and types as data. Scripts are shown as text and **never run on import**. | Medium | optional, M6 |
| C13 | Lua and auto-assembler scripting | (D) | absent | **Omitted**: arbitrary code execution and a large compatibility surface. | — | omitted |
| C14 | Build stand-alone trainers | (D) | absent | **Omitted.** Hilt itself is the trainer UI. | — | omitted |
| C15 | Speedhack, Mono/.NET/Java inspection, kernel driver | (D) | absent | **Omitted.** A kernel driver is a security risk; the others are niche. | — | omitted |

## D. Hilt-specific

| ID | Feature | Hilt now | Plan | Priority |
|---|---|---|---|---|
| D1 | Play with my setup (one click) | absent | ROADMAP §3, §7 | core, M1 |
| D2 | REFramework settings switches | working | Becomes an automatic preflight fix | core |
| D3 | `_storage_` mirroring for AnkerGames-style builds | working | Keep | core |
| D4 | AnyPS5-ported games as library entries | absent | Treat as a custom exe once AnyPS5 has releases | later |
