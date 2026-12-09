#!/usr/bin/env python3
"""Checks every game in catalog/games before a pull request is merged.
Run from the repo root:  python scripts/validate_catalog.py
"""
import sys, pathlib
try:
    import tomllib
except ModuleNotFoundError:
    import tomli as tomllib

ROOT = pathlib.Path(__file__).resolve().parent.parent / "catalog"
CONTROLS = {"toggle", "number", "slider", "button"}
STATUS = {"verified", "untested"}
errors = []

def err(game, msg):
    errors.append(f"{game}: {msg}")

engines = {p.name for p in (ROOT / "engines").iterdir() if p.is_dir()}
for gdir in sorted(p for p in (ROOT / "games").iterdir() if p.is_dir()):
    g = gdir.name
    try:
        game = tomllib.loads((gdir / "game.toml").read_text(encoding="utf-8"))
        cheats = tomllib.loads((gdir / "cheats.toml").read_text(encoding="utf-8"))
    except Exception as e:
        err(g, f"cannot read game.toml or cheats.toml: {e}")
        continue
    for k in ("id", "name", "engine", "exe", "anti_cheat"):
        if k not in game:
            err(g, f"game.toml is missing '{k}'")
    if game.get("id") != g:
        err(g, "game.toml id must match the folder name")
    if game.get("engine") not in engines:
        err(g, f"unknown engine '{game.get('engine')}'")
    if game.get("anti_cheat", "none") != "none":
        err(g, "games with anti-cheat are not accepted")
    script = game.get("script")
    if script and not (gdir / script).exists():
        err(g, f"script file '{script}' not found")
    ids, keys = set(), set()
    for c in cheats.get("cheat", []):
        cid = c.get("id", "?")
        for k in ("id", "name", "category", "control", "help", "status"):
            if k not in c:
                err(g, f"cheat '{cid}' is missing '{k}'")
        if c.get("control") not in CONTROLS:
            err(g, f"cheat '{cid}' has a bad control")
        if c.get("status") not in STATUS:
            err(g, f"cheat '{cid}' status must be verified or untested")
        if c.get("status") == "verified" and not c.get("notes"):
            err(g, f"cheat '{cid}' is verified but has no notes saying how it was checked")
        if cid in ids:
            err(g, f"duplicate id '{cid}'")
        ids.add(cid)
        hk = c.get("hotkey")
        if c.get("control") in ("toggle", "button") and not hk:
            err(g, f"cheat '{cid}' needs a hotkey")
        if hk:
            if hk in keys:
                err(g, f"hotkey {hk} is used twice")
            keys.add(hk)
        if c.get("control") in ("number", "slider"):
            a = c.get("args", {})
            if not all(x in a for x in ("min", "max", "step", "default")):
                err(g, f"cheat '{cid}' needs args min, max, step, default")
    if not cheats.get("cheat"):
        err(g, "cheats.toml has no cheats")

if errors:
    print("\n".join(errors))
    sys.exit(1)
print("catalog ok")
