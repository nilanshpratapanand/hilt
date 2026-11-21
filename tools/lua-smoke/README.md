# Lua smoke test

Runs a game's cheat script against a fake REFramework API (`mock.lua`) and checks the new cheats
turn on, turn off and restore values, and that hotkeys write back to `cheats.ini`. It proves the
script logic, not that the game's classes behave as expected; that still needs an in-game test.

Needs Lua 5.4, or Python with `pip install lupa`:

```
cd tools/lua-smoke
python -c "import lupa;L=lupa.LuaRuntime();L.globals().SCRIPT='../../catalog/games/onimusha-wots/cheats.lua';L.execute('dofile(\"run.lua\")')"
```

Prints `ALL OK` on success.

RE Engine pack (`run_pack.lua`), run twice: with the engine's speed call, and without it
(the script must report "no GlobalSpeed" instead of failing):

```
python -c "import lupa
for has in (True, False):
    L=lupa.LuaRuntime(); g=L.globals(); g.SCRIPT='../../catalog/engines/re-engine/pack/cheats.lua'; g.HAS_SPEED=has; L.execute('dofile(\"run_pack.lua\")')"
```
