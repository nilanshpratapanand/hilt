# Hilt cheat system — research and design

For the 3 December 2026 working-tree assessment, see the [implementation audit workbook](Hilt-implementation-audit.xlsx). It maps the master phases and roadmap milestones to source evidence, open work and test results.

Written 21 Nov 2026. Builds on the cheat library plan (catalog format, engine packs, safety rules)
and ROADMAP.md (M5–M7). Nothing here copies Wand's trainers or code. Wand's public cheat lists and
the way its app is put together are used as reference only.

## 1. What Wand offers, measured

Source: every public game page on wemod.com (`/cheats/<game>-trainers`, listed in its sitemap,
allowed by its robots.txt), fetched 21 Nov 2026 at about 3 pages a second. Raw data and scripts are
in `research-local/wand/` (git-ignored, never published).

| Number | Value |
|---|---|
| Game pages | 3,642 (Wand's site says 4,669, which includes games with no cheats yet) |
| Games with cheats | 3,583 |
| Cheats in total | 49,546 (21,285 distinct names) |
| Cheats per game | median 10, average 13.8, most 202 |

Categories Wand uses, by number of games: Player 3,228 · Game 2,211 · Inventory 1,965 · Stats
1,821 · Enemies 1,182 · Weapons 952 · Physics 782 · Challenge 309 · Vehicles 215 · Teleport 213.

Most common cheats (number of games): Unlimited Health 1,761 · Game Speed 1,422 · One-Hit Kills 728
· Unlimited Ammo 673 · Unlimited Stamina 656 · Unlimited Money 531 · God Mode 411 · No Reload 408 ·
Super Speed 375 · Damage Multiplier 361 · Unlimited Items 337 · Edit Money 258 · Movement Speed
Multiplier 241 · XP Multiplier 235 · Jump Height Multiplier 210 · No Recoil 204.

**What kind of control each cheat is** (from the first word of its name):

| Pattern | Share | Control |
|---|---|---|
| Unlimited / Infinite X | 24% | toggle |
| Edit / Set X | 12% | number |
| X Multiplier, Game Speed | 12% | slider |
| No X / Disable X | 6% | toggle |
| Add / Give / Refill X, Teleport | 9% | button |
| Super / One-hit / Instant / Freeze | 11% | toggle |
| Game-specific (Unlock All, Free Shopping, Reveal Map …) | 24% | mostly toggle or button |

**What the cheats change** (share of games that have at least one): health 72% · movement and speed
63% · money 52% · damage 45% · items 45% · stamina/energy 43% · XP and levels 36% · ammo 33% · time
of day 20% · vehicles 17%.

So about three quarters of all cheats are a few dozen ideas (unlimited health, money, ammo, speed,
damage, XP …) repeated per game. The other quarter is game-specific.

## 2. How Wand's app runs cheats

Read from Wand 12.73.0's own app bundle on this PC (static reading plus REA
`analyze-javascript-application`; nothing was run or changed).

- **A cheat is a variable.** Each one has `uuid`, `type`, `target` (variable name), `args`
  (`min`/`max`/`step` or an `options` list), `hotkeys`, `description` and `instructions`. The app
  only ever calls `setValue(target, value)`; the trainer decides what that variable does.
- **Seven control types:** toggle, button, number, slider, selection (dropdown), scalar (pick one of
  fixed numbers, e.g. 0.5×/1×/2×) and incremental (+/- steps).
- **Around the values:** save values between sessions, reset all values, pin favourites, rebind and
  clear hotkeys, timers that switch a cheat off after a while, and "activate on load" cheats.
- **Runtime:** one helper process per architecture (`TrainerHost_x64/x86.exe`, started with the
  game's PID) loads the downloaded per-game trainer DLL. Values travel over named pipes
  (`\\.\pipe\WeMod\Trainer_<time>_In/Out/Log`) as small binary messages (type, request id, variable
  name, a double). A second library runs Cheat Engine–style scripts.
- **Unreal games ("Labs"):** Wand installs UE4SS and a Lua runtime of its own (`WandRuntime`) next
  to a native pipe mod. Each game has a manifest (UE4SS version, architecture, entry DLL, required
  files, exe names). The runtime removes `io`, `os`, `package` and `debug` from Lua, only loads
  source (no bytecode), only loads mod files from its own folder, and runs every request on the
  game thread through a queue. A session file holds a random token the app must present.
- **Not taken:** the downloaded trainer DLLs, Cheat Engine script running, code that hides threads
  or uses a decoy DLL to avoid detection, Pro gating, time limits, telemetry.

## 3. Hilt's design

### 3.1 Cheat model (catalog `cheats.toml`)

Every cheat keeps today's fields (`id`, `name`, `category`, `hotkey`, `help`, `status`,
`tested_builds`, `readout`) and gains:

| Field | Values |
|---|---|
| `control` | `toggle` · `button` · `number` · `slider` · `select` |
| `args` | `min`, `max`, `step`, `default`, `unit` for number/slider; `options` for select |
| `archetype` | optional standard id from §3.2, e.g. `health.unlimited` |
| `on_load` | cheat may switch on when the game starts |

Wand's scalar maps to `select` with numeric options; incremental maps to a number control with
+/- buttons. Five controls cover every Wand type.

### 3.2 Standard cheat ids (archetypes)

One name, one icon, one help text, one default control for each common cheat, so every game shows
them the same way and the UI, hotkeys and tests are shared:

`health.unlimited` · `health.god` · `health.max` · `health.refill` · `defense.multiplier` ·
`stamina.unlimited` · `energy.unlimited` · `ammo.unlimited` · `ammo.no_reload` · `ammo.refill` ·
`weapon.no_recoil` · `weapon.fire_rate` · `damage.multiplier` · `damage.one_hit` ·
`money.edit` · `money.multiplier` · `xp.multiplier` · `xp.add` · `items.unlimited` ·
`craft.free` · `move.speed` · `move.jump` · `move.fly` · `move.noclip` · `game.speed` ·
`camera.fov` · `camera.free` · `time.freeze` · `teleport.save` · `teleport.load` ·
`needs.none` (hunger, thirst) · `challenge.one_life`.

Game-specific cheats (Auto Parry, Pesetas Multiplier, Always Issen …) keep their own ids.

### 3.3 Where each cheat comes from

| Layer | Implements | Example |
|---|---|---|
| Engine pack | Archetypes that work the same way in every game on that engine | `game.speed`, `camera.fov`, `camera.free` on RE Engine; plus `move.fly`, `move.noclip`, `health.god` through Unreal's CheatManager |
| Game adapter | The rest, per game | RE4: `health.unlimited`, `money.edit` (pesetas), Auto Parry |
| `.CT` import | Entries from a community table the user brings | any game with a table |
| Memory tools | Values the user finds and freezes | any single-player game |

When a game has no adapter, Hilt still lists it with the engine pack's cheats.

### 3.4 Runtime

- **Now (RE Engine):** keep the Lua script inside REFramework. Replace `cheats.ini` (on/off only)
  with `values.json` holding a value per cheat, so sliders and numbers work. The script re-reads it
  when its timestamp changes and keeps writing `cheats_status.json`.
- **Later:** a named pipe with a session token, like Wand's, needs a small native plugin per
  framework (REFramework plugin, UE4SS C++ mod). Only worth it if file latency is a real problem;
  measure first.
- **Script safety (all engines):** the same rules Wand's Unreal runtime uses — no `io`/`os`/
  `package`/`debug`, source only, load only Hilt's own files, run cheat work on the game thread.
- **Never:** downloaded native trainers, hiding from anti-cheat, injecting into games with
  anti-cheat (those are refused, as today).

### 3.5 UI

Categories in Wand's order (Player, Inventory, Weapons, Enemies, Stats, Physics, Game, Challenge,
Vehicles, Teleport). Rows show the control (toggle, slider with value, number box, button, dropdown),
hotkey chip and tested/untested. Plus: reset all values, pin, rebind, remember values (already
partly there through `cheats.ini`). Timers and on-load come later.

## 4. Build order

1. **Cheat model v2:** `control`, `args`, `archetype`; `values.json`; slider/number/button/select
   rows; migrate Onimusha's 11 cheats (all toggles today, so no behaviour change). Tests for the
   catalog validator and the Lua side (`tools/lua-smoke`).
2. **Auto-detect:** Steam/Epic/GOG library scan, engine check, anti-cheat check; every game listed
   with what Hilt can do for it.
3. **RE Engine pack:** install REFramework from Hilt; `game.speed`, `camera.fov`, `camera.free`
   for every RE Engine game.
4. **RE4 adapter:** probe pass, then the archetypes RE4 has (health, ammo, pesetas, speed, damage,
   one-hit, no reload, no recoil) one at a time, each tested by you in game.
5. Onimusha's missing ones as sliders: Health Multiplier, Rikido Regeneration, Timing Window.
6. Unreal pack (UE4SS), Unity pack (BepInEx), `.CT` import, memory tools — as in the cheat library plan.

RE4's full public list (57 cheats) and Onimusha's (39) are in `research-local/wand/` as the
checklist for steps 4 and 5.

## 5. Wand's catalog file (added 21 Nov 2026)

`storage-cdn.wemod.com/catalog.json` (saved in `research-local/`, git-ignored) is the index Wand's
app downloads: 3,693 titles, 6,541 store versions, 4,669 with a trainer. Per store version it has the
store and its id (`steam:2050650` for RE4), the exe path inside the game folder (`re4.exe`), cheat
count, the trainer's creator, and `supportedVersions`. No cheat code is in it.

- **Build check:** `supportedVersions` are the build timestamps in each game exe's PE header. Your
  RE4 `re4.exe` is stamped 5 Mar 2026, which is in Wand's list (its newest). Hilt adds the PE
  timestamp to its fingerprint (A6): it's a 4-byte read, so the "is this build tested" check is
  instant.
- **Store coverage:** Steam 3,650 versions, GOG 1,068, Microsoft Store 796, Epic 735, EA 203,
  Ubisoft 54. Hilt's auto-detect reads Steam first, then GOG, Epic and the Microsoft Store.
- **Upkeep:** 87 games updated in a week, 316 in a month. Game patches break cheats all the time,
  which is why Hilt's self-check and per-build records matter.
- Hilt's own detection uses the store manifests on the user's PC, not this file. Store ids and exe
  paths for Hilt's catalog are entered per game as adapters are written.

## 6. Built (21 Nov 2026, evening)

- **Scan progress + Cancel:** live "N folders · N games" line, Cancel stops the drive scan; a
  cancelled scan isn't cached.
- **REFramework from Hilt:** Game status → Install REFramework downloads the latest
  `REFramework.zip` from praydog's REFramework-nightly releases (checked against GitHub's SHA-256
  when published, cached in `downloads/`), or uses a zip you pick. Only `dinput8.dll` is copied, as
  REFramework's readme says for non-VR. It goes through `Deployer` under id
  `_framework_reframework`, so an existing `dinput8.dll` is backed up and Remove puts it back.
  Real download tested: nightly-01441, 23 MB DLL. Not yet installed into a game by Hilt.
- **RE Engine pack** (`catalog/engines/re-engine/pack/`): Game Speed 2x, Slow Motion 0.5x, Wider
  View (+15 FOV). Any RE Engine game without its own list gets it (RE4 now). Each cheat checks in
  game that its engine call exists and reads the value back; FOV also notices if the game resets
  it every frame. `tools/lua-smoke/run_pack.lua` passes 16 checks (with and without the speed
  call). All three are **untested in game**.
- Release exe 6.8 MB (was 5.3 MB; +HTTPS client). core 40 tests, app 5 (+1 network test on
  request), `tsc` clean. Screenshots in `shots/2026-11-21/`.
- Open: four stuck `re4.exe` processes were running since the morning, so Hilt shows RE4 as
  running; Onimusha's folder is gone but it's still in the library (no "folder missing" state yet).

## 7. Cheat controls v2 (21 Nov 2026, night)

- `control` = `toggle` · `number` · `slider` · `button`, with `args { min, max, step, default, unit }`
  for numbers and sliders. Catalog validation fails the tests for missing or bad args, args on a
  toggle/button, or a missing hotkey on a toggle/button.
- `cheats.ini` holds values. Hilt clamps and snaps every value (`set_cheat_value`); buttons are a
  counter. Number/slider hotkeys step up, Shift + key steps down (like Wand's up/down keys).
- UI: -/+ number box, slider with live value label (value sent on release), Apply button, key
  chips `+F1` / `−⇧F1`. Polling doesn't redraw while a box is being edited.
- RE Engine pack moved to **Game Speed** slider (0.1–5×) and **Change FOV** number (−30…+60°).
  lua-smoke 21 checks pass; core 41 tests, app 6; screenshots `shots/2026-11-21/8-*`, `9-*`.

## 8. RE4 cheats, first 12 (21 Nov 2026, night)

- Probe v2 (`catalog/games/re4/probe.lua`): this REFramework has no `sdk.get_tdb`, so the probe
  starts from guessed class names and follows every referenced class matching cheat topics.
  Found 248 classes, 7 live singletons. Key ones: `chainsaw.CharacterManager.getPlayerContextRef()`
  → `CharacterContext.get_HitPoint()` → `chainsaw.HitPoint` (Current/DefaultHitPoint, Invincible,
  NoDamage, NoDeath, addDamage); `chainsaw.Item` (reduceCount, reduceDurability);
  `chainsaw.InventoryManager` (CurrPTAS, setPTAS).
- `catalog/games/re4/`: God Mode / Ignore Hits, Unlimited Health, Edit Max Health, Unlimited Knife
  Durability, Edit Pesetas, Unlimited Items, Unlimited Ammo, One-Hit Kills, Damage Multiplier,
  Defense Multiplier, Game Speed, Change FOV (F1–F12). Hilt matches the catalog by `re4.exe` in the
  folder, so games added by detection get their list.
- Mock test `tools/lua-smoke/run_re4.lua`: 30 checks pass. App tests 7, core 41.
- **In game (build 5 Mar 2026), first session:** all hooks attached (damage, items, knife), no
  errors; 490 knife-wear calls skipped, 2 ammo reductions skipped while shooting, damage values
  seen in the hook (180), HP readout 990/1260. Still marked untested until seen on screen.
- Fixed: the game pauses by setting global speed to 0; Game Speed no longer overrides a pause.
- Remaining from Wand's RE4 list (45): Melee Anytime, Auto Parry, Unlimited Armor, Pesetas
  Multiplier, Spinels, tokens, tickets, Easy Crafting, Max Stack Size, Free Merchant Items, Crafting
  Output Multiplier, Add Weapons, Refill Ammo, No Recoil, No Reload, Super Accuracy, Fire Rate,
  Easy Kills, Game tab items, Mercenaries, Movement Speed, No Clip, Challenge mods.

## 9. ReShade "Looks" tab (21 Nov 2026, night)

- `core/src/reshade.rs`: presets = .ini with `Techniques=` (game folder + `reshade-presets/`);
  effects parsed from `Technique@File.fx`; missing .fx checked against `EffectSearchPaths` +
  `reshade-shaders/Shaders`; import of a single .ini or a .zip/.7z (presets to `reshade-presets/`,
  bundled Shaders/Textures added only when the file doesn't exist); `use_preset` rewrites only
  `PresetPath` (and adds the shader search path if missing); install pulls `ReShade64/32.dll` out of
  a ReShade_Setup.exe (it's a zip) and deploys it as `dxgi.dll` under `_framework_reshade`, so
  whatever DLL was there comes back on Remove. Tested on the real ReShade 6.7.3 setup (5,157,144 B).
- App: `reshade_state/import/use/install/remove`, `open_nexus` (nexusmods.com links only; game's
  `nexus_domain` in the catalog, RE4 = residentevil42023, opens its popular-mods list).
- UI: Looks tab per game (presets with In use / Use, "needs N shaders" warning, Add preset…, Find
  presets on Nexus, drag-and-drop .ini/.zip/.7z), ReShade card with Remove when Hilt installed it.
- Not done: picking shader packs by name (e.g. iMMERSE, qUINT) when a preset says what's missing;
  Nexus browsing inside Hilt.
