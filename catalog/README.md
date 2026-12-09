# Cheat catalog

**3 December 2026 inventory.** Game-specific manifests exist for Hollow Knight, Onimusha, Resident Evil 4 and Sekiro. The engine descriptors cover RE Engine, Unity/BepInEx, memory-backed assists and RPG Maker. A manifest selects its runtime payload. Hollow Knight uses a packaged plugin. Engine fallback packs are present for RE Engine and RPG Maker. Per-entry status records are in the [audit workbook](../docs/Hilt-implementation-audit.xlsx).

Data that tells Hilt which games it has cheats for and how to run them. Hilt embeds this folder
at build time, so adding a game here needs no Rust or UI code.

```
engines/<engine-id>/engine.toml   how cheats run on that engine (framework, folders)
engines/<engine-id>/pack/         cheats every game on that engine gets when it has no list of
                                  its own: pack.toml (name, script, install_as), cheats.toml, script
games/<game-id>/game.toml         name, exe names, engine, anti-cheat, script
games/<game-id>/cheats.toml       the cheat list shown in Hilt
games/<game-id>/<payload>         the script or packaged plugin selected by game.toml
```

## Values in cheats.ini

One `id=value` line per cheat: toggles `0`/`1`, numbers and sliders their value, buttons a counter
that goes up by one per press (the script acts once each time it changes).

## cheats.toml fields

| Field | Meaning |
|---|---|
| `id` | Must also appear in the script as `id = "<id>"` |
| `name`, `help` | Shown in Hilt |
| `category` | Section on the cheat page, e.g. `Player`, `Inventory`, `World` |
| `control` | `toggle` (on/off), `number` (-/+ box), `slider`, or `button` (one-shot, e.g. Refill Ammo) |
| `args` | Numbers and sliders only: `{ min, max, step, default, unit }`. Hilt clamps and snaps every value to these |
| `hotkey` | F1-F12, unique per game, and in the script as `key = "<hotkey>"`. Required for toggles and buttons. For numbers and sliders it's optional: the key steps up, Shift + key steps down |
| `status` | `verified` (checked in game, see `notes`) or `untested` |
| `tested_builds` | Game build fingerprints recorded for that entry, when supplied |
| `readout` | Optional live value from the status file: `gauge`, `counter` or `number` |

Hilt checks all of this when it starts (and in `cargo test`), so a broken entry fails the build's
tests instead of showing a broken page.

Online games and games with anti-cheat are never added. Cheat tables written by other people
are not copied in here.
