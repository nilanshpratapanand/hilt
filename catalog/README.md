# Cheat catalog

Data that tells Hilt which games it has cheats for and how to run them. Hilt embeds this folder
at build time, so adding a game here needs no Rust or UI code.

```
engines/<engine-id>/engine.toml   how cheats run on that engine (framework, folders)
engines/<engine-id>/pack/         cheats every game on that engine gets when it has no list of
                                  its own: pack.toml (name, script, install_as), cheats.toml, script
games/<game-id>/game.toml         name, exe names, engine, anti-cheat, script
games/<game-id>/cheats.toml       the cheat list shown in Hilt
games/<game-id>/cheats.lua        the script that applies them in game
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
| `tested_builds` | Game build fingerprints it was verified on (empty until A6 lands) |
| `readout` | Optional live value from the status file: `gauge`, `counter` or `number` |

Hilt checks all of this when it starts (and in `cargo test`), so a broken entry fails the build's
tests instead of showing a broken page.

Online games and games with anti-cheat are never added. Cheat tables written by other people
are not copied in here.
