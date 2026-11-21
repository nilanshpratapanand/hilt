# Hilt

A Windows mod manager for RE Engine games, starting with Onimusha: Way of the Sword.

- Add mods from `.zip`, `.7z` or a folder (drag them onto the window).
- Turn each mod on or off. Hilt copies its files into the game when it's on and
  takes them out again when it's off, putting back anything it replaced.
- Warns when two mods touch the same file or when a file belongs to Vortex, but
  never blocks you.
- Knows where RE Engine mods go: `reframework/` plugins and scripts, PAK mods in
  `pak_mods/`, loose `natives/` files, and proxy DLLs (also copied into
  `_storage_/` on builds that load DLLs from there).
- Switches REFramework's Loose File Loader and PAK folder settings for you.

## Build

Needs Node 20+, Rust (MSVC) and WebView2.

```
npm install
npm run tauri build
```

The exe ends up in `target/release/hilt.exe`, the installer in
`target/release/bundle/nsis/`.

## Tests

```
cargo test -p hilt-core
```

To run the end-to-end test against a real game (it works on a temp copy and
never touches the real folder):

```
$env:HILT_E2E_GAME="C:\path\to\game"; $env:HILT_E2E_ARCHIVE="C:\path\to\mod.zip"
cargo test -p hilt-core --test real_game -- --nocapture
```

## Data

Everything Hilt keeps is in `%APPDATA%\Hilt`: one folder per game with the mod
library, a record of every file each mod installed, and backups of files mods
replaced.

See `docs/PLAN.md` for the design and the roadmap.
