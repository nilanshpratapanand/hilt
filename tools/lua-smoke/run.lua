dofile("mock.lua")
-- Fake game state
bow_param = OBJ("app.user_data.PlayerSubWeaponParam", { _SubWeaponBow_Two_TimerCharge1 = 0.8, _SubWeaponBow_Two_TimerCharge2 = 1.6 })
resets = 0
buff = OBJ("app.PlayerBadStatus.cPlayerItemBuff", {}, { isTimeLimitedBuff = function() return true end, resetTime = function() resets = resets + 1 end })
other = OBJ("app.cBadStatusPoison", {}, { isTimeLimitedBuff = function() return true end, resetTime = function() error("must not reset non-buffs") end })
items = { buff, other }
list = OBJ("List", {}, { get_Count = function() return #items end, get_Item = function(_, i) return items[i + 1] end })
entity = OBJ("app.cPlayerCharacterEntity", {
  ["<SubWeapon>k__BackingField"] = OBJ("sub", { _Param = bow_param }),
  ["<BadStatusController>k__BackingField"] = OBJ("bsc", { _BadStatusList = list }),
})
info = OBJ("info", { ["<CharacterEntity>k__BackingField"] = entity, _ContextHolder = OBJ("h", {}) })
SINGLETONS = { ["app.PlayerManager"] = OBJ("pm", {}, { getControllingPlayer = function() return info end }) }

dofile(SCRIPT)
assert(HOOKS["app.cPlayerSoulAbsorptionSupporter.isEnableAutoAbsorptionType"], "auto absorb hook installed")

local function frames(n) for _ = 1, n do CLOCK = CLOCK + 0.6; FRAME() end end
local function setcfg(t) local lines = {} for k, v in pairs(t) do lines[#lines+1] = k .. "=" .. v end FILES["hilt/cheats.ini"] = table.concat(lines, "\n") .. "\n" end

-- all off: nothing changes
frames(2)
assert(bow_param._f._SubWeaponBow_Two_TimerCharge1 == 0.8 and resets == 0)
local post = HOOKS["app.cPlayerSoulAbsorptionSupporter.isEnableAutoAbsorptionType"].post
assert(post("orig") == "orig", "auto absorb passes through when off")

-- turn the three new cheats on
setcfg({ fast_bow = "1", inf_buffs = "1", auto_absorb = "1", hotkeys = "1" })
frames(3)
assert(bow_param._f._SubWeaponBow_Two_TimerCharge1 == 0.05 and bow_param._f._SubWeaponBow_Two_TimerCharge2 == 0.05, "bow shortened")
assert(resets >= 2, "buff timer reset")
assert(post("orig").ptr == 1, "auto absorb forced on")

-- off again: bow restored
setcfg({ fast_bow = "0", inf_buffs = "0", auto_absorb = "0", hotkeys = "1" })
frames(2)
assert(bow_param._f._SubWeaponBow_Two_TimerCharge1 == 0.8 and bow_param._f._SubWeaponBow_Two_TimerCharge2 == 1.6, "bow restored")
local r = resets; frames(2); assert(resets == r, "buffs left alone when off")

-- hotkey F9 toggles fast_bow on and is written back
KEYS[0x78] = true; frames(1); KEYS[0x78] = false; frames(1)
assert(FILES["hilt/cheats.ini"]:find("fast_bow=1"), "F9 toggled and saved")
assert(bow_param._f._SubWeaponBow_Two_TimerCharge1 == 0.05)

-- status file reports no errors
local st = FILES["hilt/cheats_status.json"]
assert(st and not st:find('"errors":{"'), "no runtime errors: " .. tostring(st))
print("ALL OK")
print(st:sub(1, 400))
