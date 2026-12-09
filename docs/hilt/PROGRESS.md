# Engineering progress ledger

## 3 December 2026 working-tree verification

Desktop HEAD `92242ba` and nested core HEAD `bc95a32` both had local changes. The [implementation audit](../Hilt-implementation-audit.xlsx) covers all 12 master phases, eight earlier milestones, the feature matrix, source inventory and catalog declarations.

| Check | Result |
| --- | --- |
| Frontend production build | TypeScript and Vite passed. |
| Reporting service tests | All 12 passed locally. |
| Rust workspace, locked and offline, with real_game skipped | Desktop library stopped the run with 81 passed, two failed and 17 ignored. Both failures reproduced individually. |
| Core, run separately with the same flags | Default Windows temp path produced 134 passes, one failure and one ignored. Setting TEMP and TMP to the checkout's target/audit-fixtures directory produced 135 passes, one ignored and one real-game test filtered out. |

The Hollow Knight installation fixture expects 11 catalog entries and finds 12. It exits before checking the installed DLL. Estimated download progress returns 101 as its estimated total at 150 bytes received against an initial estimate of 100. The save-observation fixture checks an absolute path for the word Temp, including its parent directory. The observed candidates satisfied the expected directory list on both runs.

Open verification includes a real-game restoration run, native Library/full-screen/controller checks and installer lifecycle testing for this working tree. Prior packaging and performance measurements retain their original dates.

## 2026-11-27 Â· Working-tree baseline

Base commit f3b6ade on main with pre-existing changes across the desktop host, frontend and packaging. Results apply to that working tree. Scope of this checkpoint is the build/test baseline and architecture record. No application changes.

| Command | Exit | Evidence |
| --- | --- | --- |
| npm.cmd run build | 0 | TypeScript check and Vite 8.3.8 production bundle. JS 436.65 kB, CSS 62.58 kB before compression. |
| cargo test --workspace --locked --offline --no-run | 0 | Debug MSVC test build, 84 seconds. LNK4075 reports MANIFESTINPUT ignored with MANIFEST:NO. |
| cargo test --workspace --locked --offline -- --skip real_game | 0 | Desktop library 66 passed, 14 ignored. Core 71 passed, 1 ignored. One real-game integration test filtered out. |

README describes RE Engine installation and restoration. Source inventory and proposed migration constraints are in ARCHITECTURE.md. Fixture rollback has a passing test. Real-game compatibility, release packaging, runtime performance and security assurance remain unverified.

## Research and next gate

Initial primary references reviewed on 2026-11-27 include the [Vortex repository](https://github.com/Nexus-Mods/Vortex), [USVFS](https://github.com/ModOrganizer2/usvfs) for process-local file mapping and the [OpenIV package specification](https://github.com/OpenIV-Team/OpenIV-PackageFormat) for OIV parsing. These are comparison leads. No third-party component selected for integration.

Next Phase 0 work in order: capture pinned source revisions and license evidence in the tool comparison, map provider operations and access requirements, verify packaging and measure the isolated desktop runtime using the benchmark protocol. Complete the per-game compatibility matrix and reconcile the findings before opening Phase 1.

## 2026-11-27 Â· Upstream, compatibility and packaging audit

Prior baseline commit: 1839925. Deliverables: UPSTREAM.md and COMPATIBILITY.md. Captured 16 default-branch revisions and queried each pinned revision's license endpoint. Fourteen returned a license file. FrostyToolsuite and the OIV format repository returned HTTP 404 for that endpoint. Distribution rights remain unresolved for those components.

The live feed test passed (one test, 79 filtered). It exercised read-only listing requests. No download or authenticated account action was tested.

Desktop isolation remains an open prerequisite for the benchmark. src-tauri/src/lib.rs loads the Windows user's Hilt data and starts the download worker during setup. The worker can resume persisted jobs. WindowsSandbox.exe is absent on this workstation. Use a disposable Windows user/session or introduce a tested per-process profile root for all startup workers before benchmarking a clean profile. No desktop launch, installation, game mutation or runtime measurement was performed in this checkpoint.

Release packaging: the first npm.cmd run tauri -- build failed (exit 1) when Cargo attempted to replace target/release/hilt.exe, which was open in two desktop processes. Repeating the same command with CARGO_TARGET_DIR=target/phase0-packaging succeeded (exit 0, release compilation 10m 31s, x64 NSIS bundle 3.90 MiB). Linker warning LNK4075 remains. The installer was built only. Architecture record now includes proposed registry constraints, prioritized backlog and a threat model with source-level evidence.

## Download queue ownership fix

Audit commit cfc1597. Fix commit 66bd707. Two ordinary Hilt processes were running from the same release executable. A second process that failed to acquire manager.lock retained a read-only queue for its lifetime. The desktop now registers Tauri's single-instance plugin before startup workers and restores the main window on a forwarded launch. The queue still enforces its exclusive file lock.

Verification on Windows: cargo test --workspace --locked --offline -- --skip real_game exited 0 (137 passed, 15 ignored, one real-game test filtered). The isolated release build exited 0 and produced a 3.91 MiB NSIS bundle. Two launches of the built executable each delivered WM_COPYDATA to a simulated first-instance window and exited 0. The smoke test verifies forwarding and duplicate exit. Visual focus and a full game download were not exercised. Existing sessions continued running the earlier executable.

## 2026-11-29 - Integration of HILT_MASTER_IMPLEMENTATION.md; Phase 1 slice 1 (bounded extraction)

Spec re-read in full. It is already tracked in the repo root, so the plan was integrated by continuing the existing ledger instead of restarting Phase 0.

Status against the spec:

| Spec phase | State | Evidence |
| --- | --- | --- |
| 0 Audit and research | Mostly done, gate still open | Baseline, UPSTREAM.md, COMPATIBILITY.md, ARCHITECTURE.md, threat model (entries above). Open: isolated desktop benchmark (needs a per-process profile root or a disposable Windows user), per-game matrix for RE2, GTA V, Skyrim SE and Cyberpunk is mostly unresearched, provider feasibility matrix. |
| 1 Discovery and packages | Started | Steam/Epic readers in core/src/detect.rs exist (audit coverage still to do). Archive safety slice below. RAR, OIV and manifest schema not started. |
| 2 Transactional deployment | Not started on the new design | Existing deploy.rs has in-memory rollback with fixture test. SQLite registry, journal and CAS are not built. |
| 3 to 11 | Not started | Existing unrelated work (controllers, Big Picture, overlay, downloads, cheats) predates or sits outside the spec phases. |

Slice: core/src/archive.rs now takes a Limits budget (default 50,000 files, 8 GiB per file, 32 GiB total, depth 40). Bytes are counted as they are written, not from sizes the archive declares. Any failure removes every file and folder that call created. ZIP symlink entries are rejected.

Verification: cargo test -p hilt-core --locked --offline archive exit 0, 7 passed (5 new: entry count, size bomb by per-file and total budget, depth, 7z budget, ZIP symlink). cargo test --workspace --locked --offline -- --skip real_game exit 0: desktop 66 passed 15 ignored, core 76 passed 1 ignored, real-game test filtered out. Code change is NOT committed: the whole core/ crate is excluded by .gitignore line 9 ("kept out of this repo (pushed separately or secret)"), so core/src/archive.rs is an uncommitted working-tree edit. The hash c2f9c15 printed earlier was the unrelated previous commit. Needs a decision on where core/ is versioned before further core work can be committed.

Not covered: Windows junction/reparse points on extraction targets, case-colliding entry names, RAR, and a streaming 7z size check before decompression (7z limits are enforced while writing). Default limits are untuned guesses, not measured. No real archive from a provider was tried.

Next eligible substeps: (a) discovery fixtures and edition ambiguity tests, (b) case-collision and reparse-point checks in extraction, (c) dry-run plan and versioned journal for deploy.rs (Phase 2 start; ledger says it needs fault injection at each durable step).


## 2026-11-29 - Correction and slice 2 (extraction hardening)

Correction to the entry above: core/ is its own git repository (remote hilt-core, branch master), which is why the outer .gitignore lists it. Commits for core work go there, not in this repo. Commit b2ae3fb in hilt-core: bounded extraction (7 tests). Commit 2fe6b9c in hilt-core: case-only duplicate entries and junction targets rejected (2 more tests). cargo test -p hilt-core --locked --offline archive exit 0, 9 passed. The core repo has other uncommitted work from earlier sessions (catalog, reshade, looks, memory, process); it was left alone.

## 2026-11-29 - MVP: dry-run plan, write-ahead install journal, crash recovery

Scope: the smallest slice of spec Phase 2 that makes install safe. Not the full Phase 2 design (no SQLite registry, no content-addressed store, no uninstall journal, no disk-space check).

Behavior (core/src/deploy.rs, hilt-core commit eb4168b):
- plan(): dry run returning file count, bytes, folders to create, conflicts and blockers. Changes nothing.
- install(): backs up every file it will replace (SHA-256 recorded), writes _journal.json atomically, then writes files. Any failure undoes via the same code path as recovery.
- recover(state): if the saved state already lists the journal's mod, the install committed and the journal is dropped. Otherwise it is undone: originals restored only if the backup hash still matches (a changed backup is reported and left alone), new files and new folders removed. Safe to run twice. Garbage journal: error, nothing changed.
- Commit point is the caller saving DeployState. uninstall() removes its own mod's leftover journal so it can never be mistaken for an unfinished install.
- App: recover_installs command runs at startup (skipped for a running game) and toasts the result (app commit 70e37b4).

Verification: cargo test -p hilt-core --locked --offline exit 0, 85 passed 1 ignored. cargo test --workspace --locked --offline -- --skip real_game exit 0 (desktop 66 passed 15 ignored). tsc --noEmit exit 0. New tests: crash injected (panic, so no in-process cleanup) before each of 3 file writes gives a byte-identical folder; crash after all writes but before state save; committed journal dropped; tampered backup not copied over; garbage journal; stale journal after uninstall; dry run changes nothing. Pinned exe rebuilt (update-pin exit 0, 10.8 MB) and Hilt started.

Not verified: a real process kill (the tests simulate it with a panic), real-game install with the new journal (the real_game test was skipped), the startup toast in the running app, uninstall interrupted mid-way (it can be re-run; no journal yet), disk-full and permission-error fault injection, power loss (the journal write is atomic-rename but not fsync-proven), concurrent writers.

Next eligible: uninstall journal, disk-space precondition, discovery fixtures, RAR/OIV inspection, SQLite registry.


## 2026-12-05 Uninstall journal

core src/deploy.rs: uninstall copies every file it may touch, writes _uninstall.json, and is undone on error or by recover() unless the saved state no longer lists the mod. New test crash_during_uninstall_is_undone_exactly. cargo test -p hilt-core --offline: 137 passed, 1 failed (saves::observes_what_changed_while_the_game_ran, previously recorded), 1 ignored. Not verified: real process kill, real game, desktop tests (--locked fails on the uncommitted Cargo.lock).

Next eligible: disk-space precondition, discovery fixtures, RAR/OIV inspection, SQLite registry. Open: the startup toast wording should also cover an undone uninstall.


## 2026-12-05 Lock, space check, test fixes

core ada5d5a: one change per game (file lock), free-space check before install, save-observation test no longer trips on the system Temp path. Outer repo, uncommitted: shown_total returned less than bytes received (downloads.rs); Hollow Knight tests expect 12 cheats (cheats.rs).

cargo test --workspace --offline -- --skip real_game: exit 0, desktop 85 passed 17 ignored, core 140 passed 1 ignored. tsc --noEmit exit 0.

Not verified: disk really full, process kill, permission errors, real game. Lock does not cover delete of library files or REFramework settings.


## 2026-12-05 Manifest v1

core f2e4663: src/manifest.rs, strict COPY-only manifest resolved by ID. cargo test -p hilt-core --offline: 142 passed, 1 ignored. Not wired into the app. Pre/postconditions, optional choices, provenance and version migration not defined yet.


## 2026-12-05 Fingerprint and mock game

core adbc46f: src/fingerprint.rs (build = exe SHA-256, PE arch, engine, candidate exes) and tests/mock_game.rs (archive, manifest, install, uninstall, refused after update). 145 + 1 passed. Neither module is wired into the app. process::stop test was flaky once (process list lagged the exit); test now polls.

## 2026-12-05 Archive inventory

core src/inventory.rs: signature detection and listing for ZIP and 7z; RAR and unknown refused. 148 + 1 passed. Not wired into the app. OIV not handled.

## 2026-12-05 Pre-import program warning

Uncommitted in outer repo: inspect_archives command, api.inspectArchives, modal in installFlow. Web build and workspace tests exit 0. Dialog not seen in the running app.

## 2026-12-05 Adapter rules

core src/adapter.rs: Onimusha write allowlist. Core tests pass. Not called by the app install path.

## 2026-12-05 Kill and locked-file tests

core 32eec78: undo skips files never replaced; real abort and held-open file tests. 152 + 1 passed. real_game test has been skipping (needs HILT_E2E_GAME and HILT_E2E_ARCHIVE; Onimusha not found on this PC today). Release exe built to target\release, not launched.

## 2026-12-05 Hollow Knight copy test

core tests/real_copy.rs passed on a copy of the Hollow Knight folder (1761 files, 20 over 64 MB left out): replace BepInEx/LogOutput.log and add a plugin file, remove, every file and folder hash identical. Game not launched.

## 2026-12-05 BepInEx placement

A bare plugin DLL went to the game root. core for_bepinex plus app plan_mod (app.rs, uncommitted) place it in BepInEx/plugins/<mod>. Hollow Knight adapter added. Workspace tests exit 0. Modding API (non-BepInEx) mods not handled. Game not launched.

## 2026-12-05 Structure for later phases

core 84403bc: depgraph, profiles, store, provider, planner, recipe, agent. cargo test -p hilt-core --offline: 161 passed, 1 ignored, plus integration tests. None is called by the app. Missing: SQLite registry, any network or AI provider, MCP server, recipe cache, adapters beyond Onimusha and Hollow Knight, cancellation. Owner asked to leave on-screen testing and debugging until the whole build is done.
