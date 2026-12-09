# Adding cheats to Hilt

Anyone can add cheats for a game. A game's cheats are plain files in `catalog/games/<game-id>/`, and Hilt picks them up when it is built. You don't need to touch the Rust or UI code.

## Add a game or more cheats

1. Fork the repo and copy `catalog/_template/` to `catalog/games/<game-id>/`.
2. Fill in `game.toml` and `cheats.toml`. The field list is in [catalog/README.md](catalog/README.md).
3. Add the script or plugin that runs them (Lua, a BepInEx plugin, a REFramework script, depending on the engine). Look at `catalog/games/sekiro` and `catalog/games/hollow-knight` for working examples.
4. Play the game and test each cheat. Set `status = "verified"` only for cheats you actually checked, and write the game version in `notes`. Leave the rest as `untested`.
5. Run `python scripts/validate_catalog.py`. A pull request that fails this check can't be merged.
6. Open a pull request. Say which game version you tested on.

You can also open an issue to ask for cheats for a game, or to report a cheat that no longer works after a game update. Fixes for broken cheats are welcome too.

## Rules

- Single-player games only. Online games and games with anti-cheat (EAC, BattlEye, Vanguard and similar) are never added.
- Write your own cheats. Don't copy cheat tables, trainers or scripts made by other people, and don't add game files or decompiled game code.
- Your contribution is licensed under Apache-2.0, the same as the rest of the repo.
- A cheat must do what its name and help text say, and nothing else. No hidden network calls, no file access outside the game folder.

## Running the checks

```
python scripts/validate_catalog.py
cargo test -p hilt-core
```
