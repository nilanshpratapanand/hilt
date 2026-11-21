-- Smoke test for the RE Engine pack (catalog/engines/re-engine/pack/cheats.lua).
dofile("mock.lua")

-- Engine objects the pack uses.
SPEED = 1.0
APP = { native = "via.Application" }
local HAS_SPEED = (HAS_SPEED ~= false)
local base_find = sdk.find_type_definition
sdk.find_type_definition = function(t)
  if t == "via.Application" and not HAS_SPEED then
    return { get_method = function() return nil end }
  end
  return base_find(t)
end
sdk.get_native_singleton = function(n) if n == "via.Application" then return APP end end
sdk.call_native_func = function(obj, _, name, v)
  assert(obj == APP)
  if name == "get_GlobalSpeed" then return SPEED end
  if name == "set_GlobalSpeed" then SPEED = v return end
  error("no native method " .. name)
end
FOV = 70.0
GAME_RESETS_FOV = false
CAMERA = OBJ("via.Camera", {}, {
  get_FOV = function() return FOV end,
  set_FOV = function(_, v) FOV = v end,
})
sdk.get_primary_camera = function() return CAMERA end

dofile(SCRIPT)

local function frames(n)
  for _ = 1, n do
    if GAME_RESETS_FOV then FOV = 70.0 end
    CLOCK = CLOCK + 0.6
    FRAME()
  end
end
local function setcfg(t)
  local lines = {}
  for k, v in pairs(t) do lines[#lines + 1] = k .. "=" .. v end
  FILES["hilt/cheats.ini"] = table.concat(lines, "\n") .. "\n"
end
local function status_has(s) return (FILES["hilt/cheats_status.json"] or ""):find(s, 1, true) ~= nil end
local function check(cond, msg) if not cond then error("FAIL: " .. msg) end print("ok  " .. msg) end

local function ini() return FILES["hilt/cheats.ini"] or "" end
local function press(vk, shift)
  KEYS[0x10] = shift or nil
  KEYS[vk] = true frames(1) KEYS[vk] = false frames(1)
  KEYS[0x10] = nil
end

if not HAS_SPEED then
  setcfg({ game_speed = "2" })
  frames(3)
  check(SPEED == 1.0, "no GlobalSpeed: speed untouched")
  check(status_has("no GlobalSpeed"), "no GlobalSpeed: status says so")
  print("ALL OK")
  return
end

frames(2)
check(SPEED == 1.0 and FOV == 70.0, "defaults: nothing changes")
check(ini():find("game_speed=1", 1, true) ~= nil, "cheats.ini created with defaults")

setcfg({ game_speed = "2", fov_add = "0" })
frames(2)
check(SPEED == 2.0, "Game Speed 2 applied")
check(status_has('"speed":2') and status_has('"game_speed":"ok"'), "status reads the speed back")

setcfg({ game_speed = "0.5", fov_add = "0" })
frames(2)
check(SPEED == 0.5, "Game Speed 0.5 (slow motion)")

press(0x70)
check(math.abs(SPEED - 0.6) < 1e-6, "F1 steps speed up by 0.1")
check(ini():find("game_speed=0.6", 1, true) ~= nil, "hotkey written back to cheats.ini")
press(0x70, true) press(0x70, true)
check(math.abs(SPEED - 0.4) < 1e-6, "Shift+F1 steps it down")

setcfg({ game_speed = "99", fov_add = "0" })
frames(2)
check(SPEED == 5.0, "out-of-range value clamped to the max")

setcfg({ game_speed = "1", fov_add = "0" })
frames(2)
check(SPEED == 1.0, "speed back to 1 at default")

setcfg({ game_speed = "2", fov_add = "0" }) frames(2)
SPEED = 0.0 frames(3)
check(SPEED == 0.0, "a paused game (speed 0) stays paused")
SPEED = 1.0
setcfg({ game_speed = "1", fov_add = "0" }) frames(2)

SPEED = 1.3 frames(2)
check(SPEED == 1.3, "a speed the game set itself is left alone")
SPEED = 1.0

setcfg({ game_speed = "1", fov_add = "15" })
frames(2)
check(FOV == 85.0, "Change FOV +15")
check(status_has('"fov":"ok"'), "FOV self-check ok")
press(0x71, true)
check(FOV == 80.0, "Shift+F2 steps FOV down by 5")
setcfg({ game_speed = "1", fov_add = "-10" })
frames(2)
check(FOV == 60.0, "negative FOV change works")
setcfg({ game_speed = "1", fov_add = "0" })
frames(2)
check(FOV == 70.0, "FOV back to the game's own at 0")

GAME_RESETS_FOV = true
setcfg({ game_speed = "1", fov_add = "15" })
frames(40)
check(FOV == 85.0, "re-applied after the game resets it")
check(status_has("resets the FOV"), "status reports the game resets FOV")
check(not status_has('"errors":{"'), "no errors reported")
print("ALL OK")
