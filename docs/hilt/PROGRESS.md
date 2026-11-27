# Phase 0 execution ledger

## 2026-11-27 · Working-tree baseline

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

## 2026-11-27 · Upstream, compatibility and packaging audit

Prior baseline commit: 1839925. Deliverables: UPSTREAM.md and COMPATIBILITY.md. Captured 16 default-branch revisions and queried each pinned revision's license endpoint. Fourteen returned a license file. FrostyToolsuite and the OIV format repository returned HTTP 404 for that endpoint. Distribution rights remain unresolved for those components.

The live feed test passed (one test, 79 filtered). It exercised read-only listing requests. No download or authenticated account action was tested.

Desktop isolation remains an open prerequisite for the benchmark. src-tauri/src/lib.rs loads the Windows user's Hilt data and starts the download worker during setup. The worker can resume persisted jobs. WindowsSandbox.exe is absent on this workstation. Use a disposable Windows user/session or introduce a tested per-process profile root for all startup workers before benchmarking a clean profile. No desktop launch, installation, game mutation or runtime measurement was performed in this checkpoint.

Release packaging: the first npm.cmd run tauri -- build failed (exit 1) when Cargo attempted to replace target/release/hilt.exe, which was open in two desktop processes. Repeating the same command with CARGO_TARGET_DIR=target/phase0-packaging succeeded (exit 0, release compilation 10m 31s, x64 NSIS bundle 3.90 MiB). Linker warning LNK4075 remains. The installer was built only. Architecture record now includes proposed registry constraints, prioritized backlog and a threat model with source-level evidence.

## Download queue ownership fix

Audit commit cfc1597. Fix commit 66bd707. Two ordinary Hilt processes were running from the same release executable. A second process that failed to acquire manager.lock retained a read-only queue for its lifetime. The desktop now registers Tauri's single-instance plugin before startup workers and restores the main window on a forwarded launch. The queue still enforces its exclusive file lock.

Verification on Windows: cargo test --workspace --locked --offline -- --skip real_game exited 0 (137 passed, 15 ignored, one real-game test filtered). The isolated release build exited 0 and produced a 3.91 MiB NSIS bundle. Two launches of the built executable each delivered WM_COPYDATA to a simulated first-instance window and exited 0. The smoke test verifies forwarding and duplicate exit. Visual focus and a full game download were not exercised. Existing sessions continued running the earlier executable.
