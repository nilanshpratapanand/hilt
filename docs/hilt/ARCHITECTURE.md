# Phase 0 architecture record

## Discovery and deployment

Keep store discovery in core and pass registry-derived directories from the Windows host to the existing description function. Steam and Epic manifest readers already exist in core/src/detect.rs. Audit their coverage for duplicate installations, inaccessible roots and missing build IDs before adding another scanner.

Keep the TypeScript UI behind the Tauri command boundary. Introduce dry-run and validation at the Rust deployment boundary so UI actions and future provider integrations share the same checks. Existing DeployState version 1 tracks lowercase destination keys, mod layers and created directories. Original bytes live under per-mod backup paths. Migration must preserve layer order and backups, including for overlapping mods removed out of order.

## Proposed storage and failure boundaries

Give each installation an ID independent of game and store. Key file ownership by installation, canonical relative path and layer position. Reference immutable content blobs by digest from layers and journal entries. Associate transactions with one installation and persist each operation's expected prior and desired digest before changing bytes. Recovery must distinguish a completed write, an unapplied write and an external edit. Preserve the latter for user resolution. Defer garbage collection until recovery and reference retention are fixture-tested.

Treat downloaded manifests and archive paths as untrusted data. Validate destination containment at write time, including reparse points. Bound decompressed bytes and entry counts during extraction. Exercise cancellation, external edits and interrupted restoration on disposable fixtures. These are design requirements awaiting verification.

## Benchmark protocol

For the same release build, Windows version and empty disposable profile, measure launch to first interactive game list, process-tree private bytes and CPU over 60 seconds idle, and disk bytes before and after importing and removing a fixed archive. Record archive digest, file count, build revision, hardware and five individual runs, separating first-run from warm starts. Existing frontend asset sizes measure bundle output only.

## Proposed registry constraints

| Entity | Identity and constraints | Responsibility |
| --- | --- | --- |
| installation | Stable ID and canonical root, with distinct observations for store, executable and build | Rediscovery must establish identity before binding an old deployment ledger to a moved folder. |
| package_version | Package ID, provider version ID when available, archive digest | Retain distinct bytes even when a provider reuses a display version. |
| profile_member | Profile ID, package version ID and precedence | Store enablement per profile. Prevent ambiguous precedence for competing destinations. |
| transaction | ID, installation ID, phase and requested profile revision | Allow one applying or recovering writer per installation. Recover pending work before admitting another writer. |
| journal_entry | Transaction ID and monotonically increasing ordinal | Record operation, canonical destination key, original existence, prior digest, intended digest and progress. Distinguish an absent original from an empty file. |
| owned_layer | Installation ID, destination key and position | Associate each layer with its package version and retained content. Preserve the prior winner when removing a middle layer. |
| blob | SHA-256 digest, byte length and storage location | Verify staged writes and retain content referenced by active layers, retained transactions and recovery records. |

A SQLite transaction can commit registry changes together. Filesystem writes require separate recovery steps. Persist and verify backup bytes before marking an operation ready to apply. After a crash, inspect the destination against both recorded digests. A third digest signals an external edit and requires an explicit resolution. Migration acceptance requires restoring a fixture imported from version 1, including a missing original, an empty original and overlapping mods.

## Prioritized engineering backlog

1. Verify isolated startup, working set, idle CPU and disk baselines. Capture host, build inputs and workload.
2. Establish store/edition discovery fixtures and per-store provenance. Unknown builds must remain selectable for inspection.
3. Add bounded archive inspection and shared path policy before introducing a new importer. core/src/archive.rs currently dispatches by filename extension, accepts ZIP and 7z, and explicitly rejects RAR.
4. Add dry-run validation and versioned journal migration. Require fault-injection coverage at each durable transition before enabling writes through new adapters.
5. Bring up the RE2 fixture adapter first. Record the executable build, DLC inventory and loader version separately for any real-game smoke test.

## Threat model and evidence gaps

| Trust boundary | Observed behavior | Required check before expanding support |
| --- | --- | --- |
| Archive to staging directory | ZIP and 7z paths pass through sanitize_rel. Both extractors stream to File::create with io::copy. Neither loop enforces a byte budget or a maximum file count. | Exercise a small configurable budget in a disposable fixture. Require a clean abort before deployment and verify partial staging is discarded. |
| Game folder to registry | Existing deployment records track file layers. External launchers, DLC and other managers can also modify destinations. | Compare actual bytes to the expected version before replace or restore. Preserve an externally edited destination and report the conflict. |
| Network listing to UI | Nexus returns JSON; GTA5-Mods selectors parse remote HTML. The latter checks the origin of detail links. | Exercise malformed responses, untrusted descriptions, empty lists and unexpected image origins. Keep metadata retrieval separate from package execution. |
| Persistent user state to startup workers | The desktop starts the overlay, extension preparation and a download worker on launch. | Benchmark with private per-user state and record worker activity, including WebView child processes. Verify an empty workload before starting idle measurements. |
| Add-on package to runtime | The intended formats include native plugins and scripts. A checksum only identifies the downloaded bytes. | Record origin and executable content in previews. Keep file inspection read-only and gate runtime compatibility claims on a separate game smoke test. |

The core manifest lists Rust 2024, zip, sevenz-rust2, serde, sha2, walkdir, mlua and Windows bindings. The workspace root has no tracked license file matching *LICENSE*. Record first-party distribution terms before making a public redistribution decision.
