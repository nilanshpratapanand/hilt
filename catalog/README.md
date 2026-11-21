# Cheat catalog

Data that tells Hilt which games it has cheats for and how to run them. Hilt embeds this folder
at build time, so adding a game here needs no Rust or UI code.

```
engines/<engine-id>/engine.toml   how cheats run on that engine (framework, folders)
games/<game-id>/game.toml         name, exe names, engine, anti-cheat, script
games/<game-id>/cheats.toml       the cheat list shown in Hilt
games/<game-id>/cheats.lua        the script that applies them in game
```

## cheats.toml fields

| Field | Meaning |
|---|---|
| `id` | Must also appear in the script as `id = "<id>"` |
| `name`, `help` | Shown in Hilt |
| `category` | Section on the cheat page, e.g. `Player`, `Inventory`, `World` |
| `control` | `toggle` (sliders come later) |
| `hotkey` | Must also appear in the script as `key = "<hotkey>"`, unique per game |
| `status` | `verified` (checked in game, see `notes`) or `untested` |
| `tested_builds` | Game build fingerprints it was verified on (empty until A6 lands) |
| `readout` | Optional live value from the status file: `gauge`, `counter` or `number` |

Hilt checks all of this when it starts (and in `cargo test`), so a broken entry fails the build's
tests instead of showing a broken page.

Online games and games with anti-cheat are never added. Cheat tables written by other people
are not copied in here.
