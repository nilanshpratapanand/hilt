# Hilt roadmap — architecture, flows, budgets, milestones

For the 3 December 2026 working-tree assessment, see the [implementation audit workbook](Hilt-implementation-audit.xlsx). It maps the master phases and roadmap milestones to source evidence, open work and test results.

Written 19 Nov 2026 from the evidence in [INVESTIGATION.md](INVESTIGATION.md). Feature IDs (A5, B6,
C2 …) refer to [FEATURES.md](FEATURES.md). Numbers marked *target* are goals, not results.

## 1. Direction in one paragraph

Keep the stack. Tauri + Rust core + plain TypeScript already gives a 5.3 MB exe, a 28 MB host
process and about 0.8 s to first content (warm). Most of the ~415 MB total is WebView2 itself. A
framework change wouldn't remove that cost; it would only throw away working code. What needs
fixing is reliability (crash-safe deploys, locking, no git) and a few avoidable costs (polling,
base64 art, rescanning on every view). Then build the one-click Play flow for Onimusha, finish the
Vortex bridge and profiles, and widen to more games. Memory tools come after that as a separate,
optional helper process. Content (cheats per game build, adapters) is treated as its own ongoing
job, not something the engine provides for free.

## 2. Architecture

```
 hilt.exe (Tauri, always running while open)
 ├─ UI (WebView2): main.ts views, no framework
 ├─ app layer (src-tauri): commands, job runner, play sessions, events → UI
 └─ hilt-core (pure Rust, tested on fixtures)
      games · fingerprint · library · analyze · deploy · journal · setup · rules · vortex
 Optional, started on demand, exits when not needed:
 ├─ hilt-mem-x64.exe / hilt-mem-x86.exe   memory tools helper (M5)
 └─ Vortex "Hilt Bridge" extension         only if Vortex is installed and the user enables it (M2)
 In the game (already exists): reframework/autorun/hilt_cheats.lua  ⇄  reframework/data/hilt/*.ini|json
```

| Decision | Why (benefit or measured limit) |
|---|---|
| **Keep Tauri + `hilt-core` + plain TS** | Measured: 5.26 MB exe, 28 MB host, 0.81–0.92 s warm to first content, 0.35% idle CPU. WebView2 is ~390 MB of the ~415 MB, and any web UI pays that. The current UI has one game page and short lists, so a UI framework adds nothing yet. Re-check when the library page needs virtualised lists (M4). |
| **Journal before every file change** (`core/src/journal.rs`) | Fixes the measured gap: rollback is in memory only. An append-only `journal.json` per operation (fsync'd) lets Hilt finish or undo after a crash. |
| **One lock per game + `spawn_blocking` jobs** | Today `state.json` is load-modify-save with no lock, and disk work runs inside async commands. A `JobRunner` with a per-game mutex, at most 2 concurrent jobs, a cancel flag checked between files, and progress over a Tauri `Channel` gives progress, cancel and no races. |
| **No background service** | Hilt only works while its window is open. Launch tracking uses the process handle Hilt already gets when it starts the game, so there's no polling. Store-launched games are watched by full path only during a Play session. |
| **Poll only while playing** | The 1.5 s cheat poll currently runs whenever the Cheats tab is visible, and re-parses Vortex manifests each time. In M1 it runs only while a Play session is live and reads only `cheats_status.json`. |
| **Cache with explicit invalidation** | `games/<id>/index.json` stores each mod's analysis keyed by library folder mtime and size, and Vortex manifest data keyed by file mtime. Views read the cache, and a rescan happens only when a key changes. |
| **Art over the asset protocol, not base64** | Removes up to 12 MB of base64 per game from IPC and the first paint. Thumbnails get resized once and cached (M4). |
| **Game adapters as data, not plugins** | One TOML file per game: exe names, mod roots, framework checks, save folder, known build fingerprints. That covers B1 without running third-party code. |
| **Memory tools in a separate helper process** | Crash isolation (a bad read can't take down the UI). Architecture match (x86 games need an x86 reader, and Wand ships separate x86/x64 TrainerHost processes for the same reason). Elevation for that helper only, when a target needs it. Zero cost when unused. |
| **Settings in JSON files, no database** | One game, tens of mods. Atomic writes already exist (`paths::write_atomic`). Switch to SQLite only if the measured library load exceeds the M4 budget at 200 games / 2,000 mods. |
| **Network: update check only** | Everything else is local. No account, no telemetry. A hosted service is introduced only if content distribution needs one, with its cost written down first. |

**Content is a separate problem.** Three different things need upkeep, and none comes from the
engine:

1. **Cheats per game build.** Hilt's Lua cheats depend on the game's internal type names, which can
   change with updates. Each cheat records the build fingerprints it was verified on. Unknown
   builds show "untested" instead of failing silently.
2. **Mod formats and deploy rules per game.** These live in game adapter files, starting with RE
   Engine and widening one family at a time.
3. **Cheat tables (`.CT`).** These are community content. Hilt reads their addresses as data and
   never runs their scripts on import.

## 3. What one click means

"Play with my setup" on the game page does, in order:

1. **Identify:** exe exists; fingerprint (size + PE version + SHA-256 of the first 1 MiB) compared
   with the last good build and with the builds each enabled cheat was tested on.
2. **Validate:** game not already running; REFramework present if any mod or cheat needs it;
   required REFramework settings on (Loose File Loader for `natives`, PAK folder for `.pak`);
   library files of every enabled mod present; free disk space ≥ 1.1 × bytes to write;
   deployed files still match their manifest (`deploy::verify` already exists).
3. **Conflict rules:** apply saved "A wins over B" choices; only a *new* conflict stops the flow.
4. **Checkpoint:** open a journal entry; back up any file about to be replaced.
5. **Deploy:** repair or install only what differs from the setup.
6. **Launch or attach:** start the exe and keep its handle. If it's already running, attach to the
   session instead.
7. **Cheats:** write `cheats.ini` with only the cheats marked tested for this build (or all, if the
   user chose "Play anyway" for this build). Read `cheats_status.json` until hooks report ready.
8. **Result:** a status line ("Playing · 3 mods · 3 cheats active") or one error with one action.

Every step reports progress. Steps 2–5 can be cancelled. Cancel finishes the current file, then
undoes the journal. Steps 6–7 can't be undone, because a launched game is just closed by the user.
**Restoring files is not the same as undoing gameplay:** "Restore game files" puts back the
original files, but any save made with cheats on stays as it is. The UI says this in plain words.

Things the user sees **once**, then never again for the same situation:
- "Onimusha was updated. Cheats haven't been tested on this version." [Play anyway] [Play without cheats], remembered per build.
- "Two mods change the same file." Pick a winner, remembered per file pair.
- "Loose File Loader is off but a natives mod needs it." Fixed automatically with a note, unless the game is running.

## 4. Proposed UI (in Hilt's existing style)

Same tokens, same top bar, sidebar and game header. The Play button becomes the setup's front door,
and recovery appears where the user already looks.

```
┌ header ────────────────────────────────────────────────────────────────────────┐
│ [cover] Onimusha: Way of the Sword                                             │
│ [ Install mod ] [ ▶ Play with my setup | ▾ ]   3 mods · 3 cheats · tested ✓     │
└────────────────────────────────────────────────────────────────────────────────┘
 ▾ menu: Play without mods · Play without cheats · Restore game files · Open folder

 While running (replaces the live-pill row, aria-live="polite"):
┌ Getting ready ────────────────────────────────────────────── [ Cancel ] ┐
│ ✓ Game found · build 1.0.3 (tested)                                      │
│ ✓ REFramework ready                                                      │
│ ● Repairing 1 file changed outside Hilt …  ███████░░░  2 / 3             │
│ ○ Launch                                                                 │
│ ○ Cheats                                                                 │
└──────────────────────────────────────────────────────────────────────────┘
 After: "Playing · 3 mods · 3 cheats active"  [ Stop cheats ]   (lime dot)

 Recovery banner (only after an interrupted operation, amber, top of game page):
┌ ! Hilt was closed while installing "Give Me Everything".  [ Finish ] [ Undo ] ┐
```

- **Advanced tools stay out of the routine path.** "Memory tools" is a sidebar item under Library,
  and its page loads the helper only when opened. Game status and REFramework switches stay in the
  right column.
- **At 1100×680** the Play panel sits above the cheat list, so it's visible without scrolling.
- **Accessibility (M1):** roles and labels for the Off|On segmented controls (`role="switch"`,
  `aria-checked`), `aria-live` for Play progress and toasts, `prefers-reduced-motion` turns off the
  pulse and pop animations, every action reachable by Tab, Enter/Space and Esc. Contrast is checked
  with a script: muted text `#8b9099` on `#18191c` must reach 4.5:1 for small text.
- **Verification:** DevTools screenshots (`tools/cdp.mjs`) at 1360×860 and 1100×680 for every new
  state (idle, preparing, error, playing, recovery), reviewed before a milestone is called done.

Memory tools page (M5), same row and segment style:

```
 Process [ OnimushaWotS.exe · x64 ▾ ]   ⚠ Use on single-player games only
 Value [ 1130      ] Type [ 4-byte int ▾ ]   [ First scan ]  [ Next scan ▾ ]  [ Cancel ]
 Found 2,341 · scanned 1.9 GB in 1.4 s
 ┌ Results ─────────────────┐  ┌ Saved addresses ───────────────────────────────┐
 │ 0x1F3A…  1130  →  [ Pin ] │  │ Rikido   0x1F3A…  1130  [ Freeze ]  [ Edit ]    │
 └──────────────────────────┘  └────────────────────────────────────────────────┘
```

## 5. Performance budgets

Hardware and method as in INVESTIGATION.md §3: Ryzen 5 7235HS, release build, Onimusha, WebView2 157,
`hilt-research\measure.ps1` and `paint.ps1` (moved into `tools/` in M1). Optional modules are measured
both unused and in use.

| Metric | Measured baseline | Budget (*target*) | Checked in |
|---|---|---|---|
| Warm start → first content | 810–915 ms | ≤ 750 ms | every milestone |
| Cold start → first content | not measured | measure in M1, then ≤ 2.0 s | M1 |
| Total memory (Hilt + WebView2), memory tools unused | 414–443 MB WS | ≤ 450 MB | every milestone |
| `hilt.exe` alone | 28 MB | ≤ 40 MB | every milestone |
| Memory helper, page closed / open | n/a | 0 MB / ≤ 60 MB + scan results | M5 |
| Idle CPU, game not running | 0.35% of 8 cores (Cheats tab, polling) | ≤ 0.1% | M1 |
| Idle CPU, game running, Play session live | not measured | ≤ 0.5% | M1 |
| Background network | none observed by design | zero, except one update check per day | M8 |
| Click → visible feedback | not measured | ≤ 50 ms | M1 |
| Play preflight (≤ 20 mods, no repairs) | n/a | ≤ 300 ms | M1 |
| Cancel → rolled back (between files) | n/a | ≤ 200 ms + rollback time | M1 |
| Library open, 200 games / 2,000 mods fixture | no fixture | ≤ 300 ms, scrolling without dropped frames | M4 |
| First exact scan, 2 GB writable memory | n/a | ≤ 3 s; cancel ≤ 200 ms; helper peak ≤ 300 MB | M5 (provisional until measured on a test target) |
| Installer (NSIS) / update download | none built | ≤ 8 MB / ≤ 8 MB | M8 |
| Frame-time impact of Hilt while playing | not measured | no measurable change in avg or 1% low (PresentMon, 3 runs) | M1, M7 |
| Overlay overhead | no overlay | n/a until an overlay exists | — |

## 6. Milestones

Effort is relative: S (days), M (about a week), L (several weeks). Each milestone ends with tests,
the performance checks above, real screenshots and an update to FEATURES.md.

### M1 — Safe "Play with my setup" for Onimusha (detailed in §7). Effort: L

### M2 — Profiles, conflict rules, tools, Vortex bridge. Effort: L
- **User outcome:** switch between named setups (e.g. "Story" vs "Testing"); Vortex's mods show and
  toggle inside Hilt; tools like Wand start with the game.
- **Includes:** B10, B7 (saved rules), B8 (declared needs), B14, B17. **Deferred:** B11 export, B15.
- **Files:** new `core/src/setup.rs`, `core/src/rules.rs`; `app.rs`; new `vortex-bridge/` extension
  folder (JS, GPL-3.0 compatible since it runs inside Vortex); `main.ts`.
- **Steps:** setup model → diff/apply using M1's journal → rules store → bridge extension with a
  token-protected localhost endpoint, started only when Vortex runs → tools list.
- **Recovery:** profile switch = one journaled operation; Vortex-owned files are never written by
  Hilt, only toggled through Vortex.
- **Tests:** profile switch fixtures in both directions are byte-identical; bridge contract test
  against a recorded Vortex state; bridge down → Hilt shows Vortex mods read-only.
- **Uncertainty:** Vortex's internal action names can change between 2.x releases. Pin them and
  check them on each Vortex update.
- **Done when:** switching profiles on a disposable copy restores exact folder state; toggling a
  Vortex mod from Hilt shows up in Vortex after its deploy.

### M3 — Second game and confirmed PAK / natives loading. Effort: M
- **User outcome:** a second RE Engine game works end to end; PAK and natives mods confirmed in game.
- **Includes:** B1 adapters as TOML, B16 optional save backup, the in-game PAK test from PLAN.md §3.
- **Files:** `core/src/games.rs` → `adapters/*.toml` + loader; `analyze.rs` reads roots from the adapter.
- **Done when:** Onimusha and the second game pass the same E2E suite on temp copies, and the
  REFramework log shows a PAK mod loaded from `pak_mods`.
- **Uncertainty:** which second game (open question 2).

### M4 — Library: discovery, search, settings, art. Effort: M
- **User outcome:** Hilt finds installed games on first run; fast library with search and recent games.
- **Includes:** A1, A3, A21, art via the asset protocol, virtualised list.
- **Done when:** detects Steam, Epic and GOG test fixtures plus the Desktop Onimusha; a 200-game /
  2,000-mod fixture meets the §5 budget; first paint no longer waits on art.

### M5 — Memory tools v1 (optional module). Effort: L
- **User outcome:** find and freeze a value in a single-player game without leaving Hilt.
- **Includes:** C1–C3, C4 (numbers), C5, C6. **Deferred:** strings/AOB, viewer, pointers.
- **Files:** new crate `mem/` (Windows `OpenProcess` / `VirtualQueryEx` / `ReadProcessMemory` /
  `WriteProcessMemory` via the `windows` crate, MIT/Apache); helper bins x64 and x86; stdin/stdout
  JSON protocol; `app.rs` starts and stops the helper.
- **Safety:** attach only on user action; warn on processes with known anti-cheat modules;
  elevation requested only for the helper and only when access is denied.
- **Tests:** a small test target exe (`tools/memtarget`) holding known values that change on
  command; scan accuracy, cancel latency and peak memory measured on it; then one offline game.
- **Done when:** the §5 scan budget is met on the test target; helper exits within 1 s of closing
  the page; Hilt's idle numbers are unchanged with the module unused.

### M6 — Memory tools v2 and `.CT` import. Effort: L
- C4 strings/AOB, C8 hex viewer, C11 structures, C12 import (data only, scripts shown as text,
  nothing executed). **Done when:** a set of public `.CT` files imports with a report of which
  entries are usable, and an automated test asserts no script path is ever executed.

### M7 — Cheat content and controls. Effort: M per game
- Finish verifying the 8 Onimusha cheats; add sliders (A8), rebinding (A9), per-build test records
  (A6); add the rest of Wand's Onimusha list where it can be done safely.
- **Done when:** each cheat is marked verified in game on a named build, with the test written down.

### M8 — Downloads, `.rar`, installer, updates. Effort: M
- B2 Downloads watch, B3 `.rar` through 7-Zip, A24 signed updates, NSIS installer within budget.

### Later or never
Overlay (A13), phone remote (A14), maps (A15), guides (A16), collections (A18), pointer scans and
disassembler (C7, C9), debugger (C10), AnyPS5 entries (D4). Omitted, with reasons in FEATURES.md:
A11, A17 (core), A19, A22, A25, B13, C13, C14, C15.

## 7. First milestone in full: M1 — Safe "Play with my setup" (Onimusha only)

**User-visible outcome.** One button checks the game, repairs or installs the mods, launches the
game and switches on the cheats that are tested for this build. It shows exactly what happened, and
it can always put the game folder back. If Hilt is closed mid-install, it offers to finish or undo
on the next start.

**Included:** A4, A5, A6, A10, A12 (error design), A20 (app accessibility), B5 (Restore game
files), B6, B8 (framework needs), D1. **Deferred:** profiles (one implicit setup = the current
toggles), saved conflict rules, Vortex bridge, other games, art fix.

**Steps, in order:**
1. `git init`, commit the current tree as it is, and add `tools/measure.ps1` and `tools/paint.ps1`.
   Record the baseline in `docs/perf/2026-11-19.md`.
2. `core/src/journal.rs`: write-ahead journal (operation id, planned file list, backup paths,
   per-file done marks, fsync'd). `deploy.rs` writes through it, so `install` and `uninstall`
   become resumable. Add a test-only fault-injection hook that aborts after N files.
3. `src-tauri/src/jobs.rs`: per-game mutex, `spawn_blocking`, cancel flag, progress over a Tauri
   `Channel`. Move `set_mod_enabled`, `delete_mod` and `import_mods` onto it.
4. `core/src/fingerprint.rs` + per-cheat tested-builds list in `cheats.rs`; store
   `last_good_fingerprint` and the user's per-build choices in `games/<id>/setup.json`.
5. `core/src/session.rs`: pure preflight that returns a plan (checks, fixes, repairs, prompts),
   tested without a real game.
6. `src-tauri/src/play.rs`: run the plan as a job → launch → keep the `Child` handle on a waiting
   thread → emit `playing` / `stopped` → read `cheats_status.json` only while playing. Replace the
   name-based `tasklist` check with a full-path check.
7. Commands: `play_plan`, `play_start`, `play_cancel`, `recovery_status`, `recovery_apply`,
   `restore_game_files`. Remove the always-on 1.5 s poll from `main.ts`.
8. UI: split Play button and menu, Play panel, recovery banner, one-time prompts, ARIA roles,
   reduced motion, Play panel placed above the list at narrow widths.
9. Verify: tests, the E2E run with `HILT_E2E_GAME` / `HILT_E2E_ARCHIVE` on a temp copy, performance
   scripts, screenshots, one real launch of Onimusha from Hilt.

**Compatibility and recovery notes.** Vortex-managed files are never written. If a planned write
hits one, Play stops with a message. Files Vortex re-deploys over Hilt's are reported as "changed
outside Hilt" and repaired only if the user agrees once. The `_storage_` mirroring keeps working
because it lives in `analyze.rs` targets.

**Acceptance criteria (all must pass):**
1. The repo is under git with the pre-M1 tree as the first commit.
2. On an unchanged build, Play goes from click to the game process starting in ≤ 1.5 s (preflight
   ≤ 300 ms with ≤ 20 mods). Hilt shows "Stopped" within 2 s of the game exiting, without polling
   the process list.
3. A changed exe (fixture) gives exactly one prompt; the choice is remembered for that fingerprint,
   and the next Play shows no prompt.
4. A deployed file changed or deleted outside Hilt is listed and repaired before launch (fixture test).
5. Missing REFramework blocks Play with a message and an action. A needed REFramework setting that's
   off is switched on automatically with a note.
6. Killing Hilt mid-install (fault hook in a child process) leads to a recovery banner on next
   start. **Undo** leaves the folder byte- and folder-identical to the snapshot, and **Finish**
   completes the install. Both are automated tests.
7. **Restore game files** on a disposable copy returns it exactly to the pre-Hilt snapshot; Vortex
   files are untouched.
8. Cancel during deploy stops after the current file and rolls back within the §5 budget; folder identical.
9. Insufficient space (threshold fixture) and a read-only target file each give a named error, with
   nothing half-applied.
10. Pressing Play while the game is already running attaches to it and never launches a second copy.
11. Idle CPU with the game not running is ≤ 0.1% of 8 cores over 30 s; memory within +5% of baseline.
12. The whole flow works by keyboard alone; progress is announced (`aria-live`); reduced motion is
    respected; screenshots of each state at 1360×860 and 1100×680 are reviewed.
13. The existing 24 tests still pass, the new tests pass, and the real-game E2E run is executed (not
    skipped) with its output saved.

**Key uncertainties:** whether REFramework's own files are ever rewritten by the game launcher
(would show up as constant "changed outside Hilt"); how long `cheats_status.json` takes to appear
after launch on a cold save load.

## 8. Open questions that block a decision

1. **REA on your PC.** Running `npx rea-agents` (it downloads the REA package) was blocked by your
   PC's permission policy. Allowing it would let me analyze Wand's JS bundles for IPC routes and
   exact flows. M1 doesn't need it, so this only matters before copying more Wand workflows.
2. **Second game for M3.** It must be a single-player RE Engine game you own and can test offline.
   This blocks M3 only.
