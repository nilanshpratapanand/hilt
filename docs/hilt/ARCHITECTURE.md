# Phase 0 architecture record

## Discovery and deployment

Keep store discovery in core and pass registry-derived directories from the Windows host to the existing description function. Steam and Epic manifest readers already exist in core/src/detect.rs. Audit their coverage for duplicate installations, inaccessible roots and missing build IDs before adding another scanner.

Keep the TypeScript UI behind the Tauri command boundary. Introduce dry-run and validation at the Rust deployment boundary so UI actions and future provider integrations share the same checks. Existing DeployState version 1 tracks lowercase destination keys, mod layers and created directories. Original bytes live under per-mod backup paths. Migration must preserve layer order and backups, including for overlapping mods removed out of order.

## Proposed storage and failure boundaries

Give each installation an ID independent of game and store. Key file ownership by installation, canonical relative path and layer position. Reference immutable content blobs by digest from layers and journal entries. Associate transactions with one installation and persist each operation's expected prior and desired digest before changing bytes. Recovery must distinguish a completed write, an unapplied write and an external edit. Preserve the latter for user resolution. Defer garbage collection until recovery and reference retention are fixture-tested.

Treat downloaded manifests and archive paths as untrusted data. Validate destination containment at write time, including reparse points. Bound decompressed bytes and entry counts during extraction. Exercise cancellation, external edits and interrupted restoration on disposable fixtures. These are design requirements awaiting verification.

## Benchmark protocol

For the same release build, Windows version and empty disposable profile, measure launch to first interactive game list, process-tree private bytes and CPU over 60 seconds idle, and disk bytes before and after importing and removing a fixed archive. Record archive digest, file count, build revision, hardware and five individual runs, separating first-run from warm starts. Existing frontend asset sizes measure bundle output only.
