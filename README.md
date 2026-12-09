<div align="center">

# Hilt

**Game library, mod manager and cheats for Windows. One app, free and open source.**

[![Release](https://img.shields.io/github/v/release/nilanshpratapanand/hilt?label=release)](https://github.com/nilanshpratapanand/hilt/releases/latest)
[![License](https://img.shields.io/badge/license-Apache--2.0-blue)](LICENSE)
![Platform](https://img.shields.io/badge/platform-Windows%2010%2F11-informational)

[Download](https://github.com/nilanshpratapanand/hilt/releases/latest) ·
[Quick start](#quick-start) ·
[Features](#features) ·
[Add cheats](#add-cheats-for-a-game) ·
[Build from source](#build-from-source) ·
[Contributing](CONTRIBUTING.md)

</div>

![A game page in Hilt with frameworks, settings and mods](docs/images/game-page.png)

Hilt finds the games on your PC and keeps their mods and cheats in one place. Turn a mod on and Hilt copies its files into the game and records each one. Turn it off and those files come out and whatever they replaced is put back.

![Cheats page with toggles, hotkeys and live values](docs/images/cheats.png)

## Download

Get the latest installer or portable exe from the [Releases page](https://github.com/nilanshpratapanand/hilt/releases/latest). Each release has a `SHA256SUMS.txt` so you can check your download.

| File | What it is |
|---|---|
| `Hilt-<version>-setup.exe` | Installer |
| `Hilt-<version>-portable.exe` | Runs without installing |
| `SHA256SUMS.txt` | Hashes to check the files |

Windows 10 or 11 with WebView2 (already on most PCs). The builds aren't code-signed yet, so SmartScreen may warn you the first time: choose **More info**, then **Run anyway**. See [docs/RELEASING.md](docs/RELEASING.md) for how to check the hash.

## Quick start

1. Open Hilt and go to **Library**. It scans Steam, Epic, GOG, Ubisoft and your drives. A game that isn't found can be added with **Add game** and its `.exe`.
2. Select the game. Its page shows the frameworks it needs (for example REFramework or BepInEx) and installs them for you.
3. **Install mod**: pick a `.zip`, `.7z` or folder, or drag it onto the window. Switch it on.
4. Open **Cheats** for the game, press **Play**, and use the switches or the hotkeys (F1 to F8 and so on) while you play.
5. Switch a mod off any time to put the original files back.

Examples:

- Onimusha: Way of the Sword: install REFramework from the game page, then toggle God Mode, Unlimited Health or Max Oni Power with F1 to F8.
- Hollow Knight: Hilt installs its own BepInEx plugin and the cheats appear on the game page.
- A game with no cheat list yet: engine packs add basics such as game speed and FOV for RE Engine games, and a few options for RPG Maker MV and MZ games.

## Features

**Library**
- Finds installed games from Steam, Epic, GOG, Ubisoft, Xbox Game Bar and a drive scan, and skips games with anti-cheat.
- Cover art, hero images and the official name come from Steam.
- Works with mouse, keyboard or controller. F11 goes full screen.

**Mods**
- Add mods from `.zip`, `.7z` or a folder, with on/off per mod and a record of every installed file.
- Warns when two mods touch the same file or when a file belongs to Vortex. It never blocks you.
- Knows RE Engine folders: `reframework/` plugins and scripts, PAK mods in `pak_mods/`, loose `natives/` files and proxy DLLs.
- Switches REFramework's Loose File Loader and PAK folder settings for you.
- ReShade install and presets in the Looks tab.

**Cheats**
- Hilt's own cheats for Hollow Knight, Onimusha, Resident Evil 4 and Sekiro, with toggles, number boxes, sliders and buttons.
- Engine packs for RE Engine, Unity (BepInEx) and RPG Maker games.
- A searchable cheat library page, and trainers downloaded from their original sites when you click, with a hash check.
- Anyone can add games, see [below](#add-cheats-for-a-game). Online games and anti-cheat games are refused.

**Around the game**
- In-game overlay and desktop bar, plus an FPS counter.
- Controller setup (x360ce) and a controller mapper.
- Save backups and cloud-folder save snapshots.
- A download manager with source feeds you add yourself, see [docs/DOWNLOADS.md](docs/DOWNLOADS.md).

Some of these are newer than others. [docs/FEATURES.md](docs/FEATURES.md) lists what is working and what is still partial.

## Add cheats for a game

Cheats are plain files in `catalog/games/<game-id>/`. You don't need to touch the Rust or UI code. A cheat looks like this:

```toml
[[cheat]]
id = "god_mode"
name = "God Mode"
category = "Player"
control = "toggle"        # toggle, number, slider or button
hotkey = "F1"
help = "Enemies and hazards can't hurt you."
status = "untested"       # verified only after you played it
notes = "How it works and the game version you tested."
```

Copy `catalog/_template/`, fill it in, run `python scripts/validate_catalog.py`, and open a pull request. The full steps and rules are in [CONTRIBUTING.md](CONTRIBUTING.md), and the field list is in [catalog/README.md](catalog/README.md). Want a game added but can't write it yourself? [Open a request](https://github.com/nilanshpratapanand/hilt/issues/new?template=request-cheats.md).

## Build from source

You need Node 20.19+ (or 22.12+), Rust for Windows (MSVC), WebView2, and for the overlay the MSVC C++ tools, the Windows SDK and the .NET Framework C# compiler.

```
git clone https://github.com/nilanshpratapanand/hilt.git
cd hilt
npm install
npm run tauri build
```

The exe is in `target/release/hilt.exe` and the installer in `target/release/bundle/nsis/`. For development run `npm run tauri dev`. `npm run build` type-checks and builds the frontend.

Tests:

```
cargo test -p hilt-core
python scripts/validate_catalog.py
```

To run the end-to-end test on a real game (it only touches a temp copy):

```
$env:HILT_E2E_GAME="C:\path\to\game"; $env:HILT_E2E_ARCHIVE="C:\path\to\mod.zip"
cargo test -p hilt-core --test real_game -- --nocapture
```

## Releases

Releases are built with `scripts/release.ps1` and published on the [Releases page](https://github.com/nilanshpratapanand/hilt/releases). The steps are in [docs/RELEASING.md](docs/RELEASING.md).

## Where your files are

Hilt keeps its data in `%APPDATA%\Hilt`: one folder per game with your mod library, a record of every installed file and backups of files a mod replaced. These are not save-game backups, so keep your own copy of your saves.

## Project layout

| Folder | What is in it |
|---|---|
| `src/` | Frontend (TypeScript) |
| `src-tauri/` | Desktop app (Rust, Tauri) and the overlay |
| `core/` | Shared Rust library: discovery, archives, deploy and restore |
| `catalog/` | Per-game cheat data and engine definitions |
| `packs/` | Cheat plugins and scripts |
| `server/` | Cloudflare Worker for community fixes |
| `website/` | The public site |
| `docs/` | Guides, plans and the feature matrix, start at [docs/PROJECT.md](docs/PROJECT.md) |

## License

Apache License 2.0, see [LICENSE](LICENSE). If you redistribute this code, keep the [NOTICE](NOTICE) file, which credits Nilansh Pratap Anand. `third_party/x360ce` is a patched copy of x360ce under LGPL-3.0, see `third_party/x360ce/HILT-PATCHES.md`.

Hilt is for single-player games. Don't use mods or cheats in online games; many ban modified files.
