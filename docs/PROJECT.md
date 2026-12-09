# Hilt project guide

Start with the [README](../README.md) for requirements, desktop setup, build output and test commands.

## Follow a user action

The main window starts in Library. Search and filters operate on the overview of registered games. The discovery panel lists installations that can be added. Selecting a card opens the game detail page, where the user can launch or stop the game and manage its mods. Full screen uses the same navigation and state. The native launch flag and single-instance event both enter Library.

| Work area | Start here | Responsibility |
| --- | --- | --- |
| Desktop screens | [main.ts](../src/main.ts), [styles.css](../src/styles.css) | Page state, history, sidebar, Library search and filters, game details and actions |
| Controller interaction | [padinput.ts](../src/padinput.ts), [padnav.ts](../src/padnav.ts), [padkeys.ts](../src/padkeys.ts), [controllers.ts](../src/controllers.ts) | Input events, spatial navigation, on-screen keyboard and controller setup |
| Native calls | [api.ts](../src/api.ts), [host](../src-tauri/src/lib.rs) | Follow the frontend invocation into its registered Rust command |
| Mod lifecycle | [core](../core/src) | Game discovery, archive analysis, library records, deployment and restoration |
| Downloads and game tools | [frontend modules](../src), [host modules](../src-tauri/src) | Downloads, fixes, saves, presets, assists and platform integration |
| Content and services | [catalog](../catalog), [packs](../packs), [fixes](../fixes), [server](../server/src), [website](../website) | Per-game data, integrations, service endpoints and public site |

`core/` is part of this repository, so one revision covers the desktop app and the shared library.

## Documentation index

| Question | Markdown reference |
| --- | --- |
| How does discovery work? | [Detection](DETECT.md) |
| How are game-specific features organized? | [Cheat system](CHEAT-SYSTEM.md), [catalog layout](../catalog/README.md), [fixes](../fixes/README.md), [Lua smoke tool](../tools/lua-smoke/README.md) |
| What features and plans have been recorded? | [Features](FEATURES.md), [original plan](PLAN.md), [roadmap](ROADMAP.md), [master specification](../HILT_MASTER_IMPLEMENTATION.md) |
| Where are engineering decisions and verification records? | [Architecture](hilt/ARCHITECTURE.md), [compatibility](hilt/COMPATIBILITY.md), [upstream notes](hilt/UPSTREAM.md), [progress ledger](hilt/PROGRESS.md) |
| Where are investigation results and operating plans? | [Investigation](INVESTIGATION.md), [multipart archive case](multipart-reproduction.md), [website launch plan](WEBSITE-LAUNCH.md) |

The roadmap, master specification and architecture proposals describe intended work. Check implementation and tests before treating an item as shipped. Vendored x360ce has its own [documentation](../third_party/x360ce/docs/Home.md).

## Checking a Library change

Run `npm run build`. In the native app, open Library with an empty collection and check the scan and manual executable picker. With registered games, check title search, both mod filters, cover selection, game actions and Back. Repeat navigation in full screen, then open Controllers and rescan. With a pad connected, check directional focus, A/B, Y search, shoulder navigation and Start. Launch with `--big-picture` while closed and while already running to exercise both native entry points.
