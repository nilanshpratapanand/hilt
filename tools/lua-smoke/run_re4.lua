-- Smoke test for catalog/games/re4/cheats.lua against a fake RE4.
dofile("mock.lua")

local HOOKS_BY = {}
sdk.hook = function(m, pre, post) HOOKS_BY[m] = pre end
SPEED = 1.0
APP = {}
sdk.get_native_singleton = function(n) if n == "via.Application" then return APP end end
sdk.call_native_func = function(_, _, name, v)
  if name == "get_GlobalSpeed" then return SPEED end
  if name == "set_GlobalSpeed" then SPEED = v end
end
sdk.get_primary_camera = function() return nil end

local function hitpoint(cur, max)
  return OBJ("chainsaw.HitPoint", {}, {
    get_CurrentHitPoint = function(s) return s._f.cur end, set_CurrentHitPoint = function(s, v) s._f.cur = v end,
    get_DefaultHitPoint = function(s) return s._f.max end, set_DefaultHitPoint = function(s, v) s._f.max = v end,
    set_Invincible = function(s, v) s._f.inv = v end, set_NoDeath = function(s, v) s._f.nodeath = v end,
  })
end
LEON_HP = hitpoint() LEON_HP._f.cur = 800 LEON_HP._f.max = 1000
ENEMY_HP = hitpoint() ENEMY_HP._f.cur = 300 ENEMY_HP._f.max = 300
SHOOTING = false
local ctx = OBJ("chainsaw.PlayerBaseContext", {}, {
  get_HitPoint = function() return LEON_HP end,
  get_IsShooting = function() return SHOOTING end,
  get_IsReloading = function() return false end,
  get_IsPullTrigger = function() return false end,
})
PTAS = 1200
SINGLETONS = {
  ["chainsaw.CharacterManager"] = OBJ("cm", {}, { getPlayerContextRef = function() return ctx end }),
  ["chainsaw.InventoryManager"] = OBJ("inv", {}, {
    get_CurrPTAS = function() return PTAS end, setPTAS = function(_, v) PTAS = v end }),
}

dofile(SCRIPT)

local function frames(n) for _ = 1, n do CLOCK = CLOCK + 0.6; FRAME() end end
-- Hilt always writes every cheat; anything not given here is at its default.
local DEFAULTS = { god_mode = "0", inf_health = "0", max_health = "0", inf_knife = "0", set_pesetas = "0",
  inf_items = "0", inf_ammo = "0", one_hit = "0", damage_mult = "1", defense_mult = "1", game_speed = "1", fov_add = "0" }
local KEEP = {}
local function setcfg(t)
  for k, v in pairs(t) do KEEP[k] = v end
  if t.reset then KEEP = {} end
  local lines = {}
  for k, v in pairs(DEFAULTS) do lines[#lines + 1] = k .. "=" .. (t[k] or v) end
  FILES["hilt/cheats.ini"] = table.concat(lines, "\n") .. "\n"
end
local function status() return FILES["hilt/cheats_status.json"] or "" end
local function check(c, msg) if not c then error("FAIL: " .. msg .. "\n" .. status()) end print("ok  " .. msg) end
local function damage(hp, n)
  local args = { nil, hp, n }
  local r = HOOKS_BY["chainsaw.HitPoint.addDamage"](args)
  local v = type(args[3]) == "table" and args[3].ptr or args[3]
  return r, v
end
local function reduce() return HOOKS_BY["chainsaw.Item.reduceCount"]({}) end

frames(2)
check(status():find('"damage":"ok"', 1, true) and status():find('"items":"ok"', 1, true) and status():find('"knife":"ok"', 1, true), "all three hooks attach")
check(status():find('"in_game":true', 1, true), "player found")

local r, v = damage(LEON_HP, 50)
check(r == nil and v == 50, "cheats off: damage unchanged")
check(reduce() == nil, "cheats off: items used normally")

setcfg({ god_mode = "1" }) frames(2)
check(damage(LEON_HP, 50) == 1, "God Mode skips damage to Leon")
check(LEON_HP._f.inv == true, "God Mode sets the game's Invincible flag")
r, v = damage(ENEMY_HP, 50)
check(r == nil and v == 50, "God Mode leaves enemy damage alone")

setcfg({ inf_health = "1" }) frames(2)
check(LEON_HP._f.inv == false, "God Mode off clears Invincible")
check(LEON_HP._f.cur == 1000 and LEON_HP._f.nodeath == true, "Unlimited Health refills HP and sets NoDeath")
check(status():find('"health":"ok"', 1, true), "health self-check ok")

setcfg({ max_health = "5000" }) frames(2)
check(LEON_HP._f.max == 5000 and LEON_HP._f.cur == 5000, "Edit Max Health 5000")
setcfg({ max_health = "0" }) frames(2)
check(LEON_HP._f.max == 1000, "max health back to the game's value at 0")

setcfg({ damage_mult = "2" }) frames(2)
r, v = damage(ENEMY_HP, 50)
check(v == 100, "Damage Multiplier 2x on enemies")
r, v = damage(LEON_HP, 50)
check(v == 50, "Damage Multiplier doesn't touch damage to Leon")

setcfg({ one_hit = "1" }) frames(2)
r, v = damage(ENEMY_HP, 5)
check(v == 999999, "One-Hit Kills")

setcfg({ defense_mult = "2" }) frames(2)
r, v = damage(LEON_HP, 50)
check(v == 25, "Defense Multiplier 2x halves damage taken")

setcfg({ inf_ammo = "1" }) frames(2)
SHOOTING = true
check(reduce() == 1, "Unlimited Ammo: no ammo used while shooting")
SHOOTING = false
check(reduce() == nil, "Unlimited Ammo: other items still used")
setcfg({ inf_items = "1" }) frames(2)
check(reduce() == 1, "Unlimited Items: nothing used")
setcfg({ inf_knife = "1" }) frames(2)
check(HOOKS_BY["chainsaw.Item.reduceDurability"]({}) == 1, "Unlimited Knife Durability")

setcfg({ set_pesetas = "0" }) frames(2)
check(PTAS == 1200, "Edit Pesetas at 0 leaves pesetas alone")
setcfg({ set_pesetas = "50000" }) frames(2)
check(PTAS == 50000 and status():find('"pesetas":50000', 1, true), "Edit Pesetas sets 50000")
PTAS = 41000 frames(3)
check(PTAS == 41000, "spending later isn't overwritten")

setcfg({ damage_mult = "1" }) frames(2)
KEYS[0x78] = true frames(1) KEYS[0x78] = false frames(1)
check(FILES["hilt/cheats.ini"]:find("damage_mult=1.5", 1, true), "F9 steps Damage Multiplier up by 0.5")
KEYS[0x10] = true KEYS[0x78] = true frames(1) KEYS[0x78] = false frames(1) KEYS[0x10] = nil
check(FILES["hilt/cheats.ini"]:find("damage_mult=1\n", 1, true), "Shift+F9 steps it back down")
KEYS[0x70] = true frames(1) KEYS[0x70] = false frames(1)
check(FILES["hilt/cheats.ini"]:find("god_mode=1", 1, true), "F1 toggles God Mode")
setcfg({ game_speed = "2" }) frames(2)
check(SPEED == 2, "Game Speed 2x")
SPEED = 0 frames(3)
check(SPEED == 0, "pause menu (speed 0) not overridden")
SPEED = 1 setcfg({ game_speed = "1" }) frames(2)
check(not status():find('"errors":{"', 1, true), "no errors reported")
print("ALL OK")
