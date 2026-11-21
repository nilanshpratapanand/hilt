-- Hilt cheats for Resident Evil 4 (2023) (REFramework autorun script).
--
-- Hilt writes your choices to reframework/data/hilt/cheats.ini and this script applies them.
-- Hotkeys write back to the same file. What really happened in game goes to
-- hilt/cheats_status.json, so Hilt can tell which cheats work on your build.
-- Every class and method used here was found in this game by Hilt's probe (21 Nov 2026).

local CFG_FILE = "hilt/cheats.ini"
local STATUS_FILE = "hilt/cheats_status.json"
local VK_SHIFT = 0x10

-- kind: toggle | number | slider. Numbers/sliders: hotkey steps up, Shift + hotkey steps down.
local CHEATS = {
    { id = "god_mode",     label = "God Mode / Ignore Hits",     vk = 0x70, key = "F1",  kind = "toggle" },
    { id = "inf_health",   label = "Unlimited Health",           vk = 0x71, key = "F2",  kind = "toggle" },
    { id = "max_health",   label = "Edit Max Health",            vk = 0x72, key = "F3",  kind = "number", min = 0, max = 20000, step = 500, default = 0 },
    { id = "inf_knife",    label = "Unlimited Knife Durability", vk = 0x73, key = "F4",  kind = "toggle" },
    { id = "set_pesetas",  label = "Edit Pesetas",               vk = 0x74, key = "F5",  kind = "number", min = 0, max = 9999999, step = 10000, default = 0 },
    { id = "inf_items",    label = "Unlimited Items",            vk = 0x75, key = "F6",  kind = "toggle" },
    { id = "inf_ammo",     label = "Unlimited Ammo",             vk = 0x76, key = "F7",  kind = "toggle" },
    { id = "one_hit",      label = "One-Hit Kills",              vk = 0x77, key = "F8",  kind = "toggle" },
    { id = "damage_mult",  label = "Damage Multiplier",          vk = 0x78, key = "F9",  kind = "slider", min = 0.5, max = 10, step = 0.5, default = 1 },
    { id = "defense_mult", label = "Defense Multiplier",         vk = 0x79, key = "F10", kind = "slider", min = 1, max = 10, step = 0.5, default = 1 },
    { id = "game_speed",   label = "Game Speed",                 vk = 0x7A, key = "F11", kind = "slider", min = 0.1, max = 5, step = 0.1, default = 1 },
    { id = "fov_add",      label = "Change FOV",                 vk = 0x7B, key = "F12", kind = "number", min = -20, max = 60, step = 5, default = 0 },
}
local BY_ID = {}
for _, c in ipairs(CHEATS) do BY_ID[c.id] = c end

local cfg = { hotkeys = "1" }
for _, c in ipairs(CHEATS) do cfg[c.id] = tostring(c.default or 0) end
local last_cfg_text = nil
local status = { hooks = {}, counters = {}, values = {}, errors = {} }

local function on(id) return cfg[id] == "1" end
local function num(id)
    local c = BY_ID[id]
    local v = tonumber(cfg[id]) or c.default or 0
    if c.min and v < c.min then v = c.min elseif c.max and v > c.max then v = c.max end
    return v
end
local function fmt(v)
    v = math.floor(v * 1000 + 0.5) / 1000
    if v == math.floor(v) then return string.format("%d", v) end
    return tostring(v)
end
local function count(name) status.counters[name] = (status.counters[name] or 0) + 1 end
local function err(name, e) status.errors[name] = tostring(e) end

-- ---------- tiny JSON encoder ----------
local function esc(s)
    return (s:gsub('[%c"\\]', function(c)
        if c == '"' then return '\\"' elseif c == '\\' then return '\\\\'
        elseif c == '\n' then return '\\n' else return string.format('\\u%04x', c:byte()) end
    end))
end
local function enc(v, out)
    local t = type(v)
    if t == "table" then
        if #v > 0 then
            out[#out + 1] = "["
            for i, x in ipairs(v) do if i > 1 then out[#out + 1] = "," end enc(x, out) end
            out[#out + 1] = "]"
        else
            out[#out + 1] = "{"
            local keys = {}
            for k in pairs(v) do keys[#keys + 1] = tostring(k) end
            table.sort(keys)
            for i, k in ipairs(keys) do
                if i > 1 then out[#out + 1] = "," end
                out[#out + 1] = '"' .. esc(k) .. '":'
                enc(v[k], out)
            end
            out[#out + 1] = "}"
        end
    elseif t == "string" then out[#out + 1] = '"' .. esc(v) .. '"'
    elseif t == "number" then out[#out + 1] = (v ~= v or v == math.huge or v == -math.huge) and "null" or tostring(v)
    elseif t == "boolean" then out[#out + 1] = tostring(v)
    else out[#out + 1] = "null" end
end
local function write_file(name, text)
    local f = io.open(name, "w")
    if f then f:write(text) f:close() end
end
local function read_file(name)
    local f = io.open(name, "r")
    if not f then return nil end
    local t = f:read("a")
    f:close()
    return t
end

-- ---------- config ----------
local function cfg_text()
    local lines = { "# Hilt cheats. Written by Hilt and by in-game hotkeys." }
    for _, c in ipairs(CHEATS) do lines[#lines + 1] = c.id .. "=" .. cfg[c.id] end
    lines[#lines + 1] = "hotkeys=" .. cfg.hotkeys
    return table.concat(lines, "\n") .. "\n"
end
local function save_cfg()
    last_cfg_text = cfg_text()
    write_file(CFG_FILE, last_cfg_text)
end
local function load_cfg()
    local text = read_file(CFG_FILE)
    if text == nil then save_cfg() return end
    if text == last_cfg_text then return end
    last_cfg_text = text
    for line in text:gmatch("[^\r\n]+") do
        local k, v = line:match("^%s*([%w_]+)%s*=%s*([%-%w%.]+)")
        if k and cfg[k] ~= nil then cfg[k] = v end
    end
end

-- ---------- helpers ----------
local function call(obj, name, ...)
    if obj == nil then return nil end
    local ok, v = pcall(obj.call, obj, name, ...)
    if ok then return v end
    return nil
end
local function same(a, b)
    if a == nil or b == nil then return false end
    local ok1, x = pcall(a.get_address, a)
    local ok2, y = pcall(b.get_address, b)
    return ok1 and ok2 and x == y
end

-- ---------- player ----------
local P = {}
local function refresh_player()
    P = {}
    local cm = sdk.get_managed_singleton("chainsaw.CharacterManager")
    if cm == nil then return end
    local ctx = call(cm, "getPlayerContextRef")
    if ctx == nil then return end
    P.ctx = ctx
    P.hp = call(ctx, "get_HitPoint")
end
local function player_busy_with_gun()
    if P.ctx == nil then return false end
    return call(P.ctx, "get_IsShooting") == true or call(P.ctx, "get_IsReloading") == true
        or call(P.ctx, "get_IsPullTrigger") == true
end

-- ---------- hooks ----------
local function hook(type_name, method, pre, post, tag)
    local t = sdk.find_type_definition(type_name)
    local m = t and t:get_method(method)
    if m == nil then
        status.hooks[tag] = "missing " .. type_name .. "." .. method
        return
    end
    local ok, e = pcall(sdk.hook, m, pre, post or function(r) return r end)
    status.hooks[tag] = ok and "ok" or ("hook failed: " .. tostring(e))
end

local SKIP = sdk.PreHookResult and sdk.PreHookResult.SKIP_ORIGINAL or 1

-- Damage lands in HitPoint.addDamage(int) for Leon and enemies alike.
hook("chainsaw.HitPoint", "addDamage", function(args)
    local ok, r = pcall(function()
        local hp = sdk.to_managed_object(args[2])
        if hp == nil then return nil end
        local dmg = sdk.to_int64(args[3]) & 0xFFFFFFFF
        if dmg > 0x7FFFFFFF then dmg = dmg - 0x100000000 end
        status.values.last_damage = dmg
        if same(hp, P.hp) then
            if on("god_mode") then count("hits_ignored") return SKIP end
            local d = num("defense_mult")
            if d > 1 and dmg > 0 then args[3] = sdk.to_ptr(math.max(1, math.floor(dmg / d))) end
        else
            if on("one_hit") and dmg > 0 then
                args[3] = sdk.to_ptr(999999)
                count("one_hit_kills")
            else
                local m = num("damage_mult")
                if m ~= 1 and dmg > 0 then args[3] = sdk.to_ptr(math.max(1, math.floor(dmg * m))) end
            end
        end
        return nil
    end)
    if not ok then err("damage", r) return nil end
    return r
end, nil, "damage")

-- Item counts (ammo in the gun, ammo boxes, herbs...) go down through Item.reduceCount.
hook("chainsaw.Item", "reduceCount", function(args)
    if on("inf_items") then count("items_saved") return SKIP end
    if on("inf_ammo") and player_busy_with_gun() then count("ammo_saved") return SKIP end
    return nil
end, nil, "items")

-- Knife wear.
hook("chainsaw.Item", "reduceDurability", function(args)
    if on("inf_knife") then count("durability_saved") return SKIP end
    return nil
end, nil, "knife")

-- ---------- per-frame cheats ----------
local orig_max = nil
local function apply_health()
    local hp = P.hp
    if hp == nil then return end
    call(hp, "set_Invincible", on("god_mode"))
    call(hp, "set_NoDeath", on("inf_health") or on("god_mode"))
    local want_max = num("max_health")
    local cur_max = call(hp, "get_DefaultHitPoint")
    if want_max > 0 then
        if orig_max == nil then orig_max = cur_max end
        if cur_max ~= want_max then
            call(hp, "set_DefaultHitPoint", math.floor(want_max))
            call(hp, "set_CurrentHitPoint", math.floor(want_max))
        end
    elseif orig_max ~= nil then
        call(hp, "set_DefaultHitPoint", orig_max)
        orig_max = nil
    end
    local max = call(hp, "get_DefaultHitPoint")
    if on("inf_health") and max then
        if call(hp, "get_CurrentHitPoint") ~= max then call(hp, "set_CurrentHitPoint", max) end
    end
    local cur = call(hp, "get_CurrentHitPoint")
    if cur and max then status.values.hp = { cur, max } end
    -- Self-check: the game holds what we asked for.
    if on("inf_health") then
        status.hooks.health = (cur == max) and "ok" or "HP isn't staying full"
    end
    if want_max > 0 then
        status.hooks.max_health = (max == math.floor(want_max)) and "ok" or "max health didn't stick"
    end
end

local last_pesetas_cfg = nil
local function apply_pesetas()
    local inv = sdk.get_managed_singleton("chainsaw.InventoryManager")
    if inv == nil then return end
    local want = num("set_pesetas")
    -- Only act when the number changes, so pesetas you earn or spend later aren't overwritten.
    if last_pesetas_cfg == nil then last_pesetas_cfg = want end
    if want ~= last_pesetas_cfg then
        last_pesetas_cfg = want
        if want > 0 then call(inv, "setPTAS", math.floor(want)) end
    end
    local cur = call(inv, "get_CurrPTAS")
    if cur then
        status.values.pesetas = cur
        if want > 0 and cur ~= math.floor(want) and status.hooks.pesetas ~= "ok" then
            status.hooks.pesetas = "pesetas didn't change"
        elseif want > 0 then
            status.hooks.pesetas = "ok"
        end
    end
end

-- Game speed and FOV: same engine calls as Hilt's RE Engine pack.
local app_type = sdk.find_type_definition("via.Application")
local has_speed = app_type ~= nil and app_type:get_method("set_GlobalSpeed") ~= nil and app_type:get_method("get_GlobalSpeed") ~= nil
status.hooks.game_speed = has_speed and "ok" or "via.Application has no GlobalSpeed in this game"
local speed_changed = false
local function speed_call(name, v)
    local a = sdk.get_native_singleton("via.Application")
    if a == nil then return nil end
    local ok, r = pcall(sdk.call_native_func, a, app_type, name, v)
    return ok and r or nil
end
local function apply_speed()
    if not has_speed then return end
    local want = num("game_speed")
    if math.abs(want - 1) < 0.001 then want = nil end
    local now0 = speed_call("get_GlobalSpeed")
    -- The game pauses (menus, inventory) by setting speed 0. Leave pauses alone.
    if now0 ~= nil and now0 < 0.01 then status.values.speed = 0 return end
    if want then
        local now = now0
        if now == nil or math.abs(now - want) > 0.001 then speed_call("set_GlobalSpeed", want) end
        speed_changed = true
    elseif speed_changed then
        speed_call("set_GlobalSpeed", 1.0)
        speed_changed = false
    end
    local now = speed_call("get_GlobalSpeed")
    if now then
        status.values.speed = math.floor(now * 100 + 0.5) / 100
        if want then status.hooks.game_speed = math.abs(now - want) < 0.01 and "ok" or "speed didn't stick" end
    end
end

local base_fov, fov_set = nil, false
local function apply_fov()
    local cam = sdk.get_primary_camera()
    if cam == nil then return end
    local cur = call(cam, "get_FOV")
    if cur == nil then status.hooks.fov = "camera has no FOV here" return end
    local add = num("fov_add")
    if add ~= 0 then
        if base_fov == nil then base_fov = cur end
        local want = base_fov + add
        if fov_set and math.abs(cur - want) > 0.5 then count("fov_resets") end
        if math.abs(cur - want) > 0.01 then call(cam, "set_FOV", want) end
        fov_set = true
        local after = call(cam, "get_FOV")
        status.values.fov = after and math.floor(after * 10 + 0.5) / 10 or nil
        status.hooks.fov = (after and math.abs(after - want) < 0.5) and "ok" or "set_FOV didn't take"
    else
        if fov_set and base_fov ~= nil then call(cam, "set_FOV", base_fov) end
        fov_set, base_fov = false, cur
        status.counters.fov_resets = 0
        status.values.fov = math.floor(cur * 10 + 0.5) / 10
        status.hooks.fov = "ok"
    end
end

-- ---------- hotkeys ----------
local key_was_down = {}
local function hotkeys()
    if cfg.hotkeys ~= "1" then return end
    local changed = false
    local shift = reframework:is_key_down(VK_SHIFT)
    for _, c in ipairs(CHEATS) do
        local down = reframework:is_key_down(c.vk)
        if down and not key_was_down[c.vk] then
            if c.kind == "toggle" then
                cfg[c.id] = on(c.id) and "0" or "1"
            else
                local v = num(c.id) + (shift and -c.step or c.step)
                if v < c.min then v = c.min elseif v > c.max then v = c.max end
                cfg[c.id] = fmt(v)
            end
            changed = true
        end
        key_was_down[c.vk] = down
    end
    if changed then save_cfg() end
end

-- ---------- main loop ----------
local last_cfg_read, last_status = 0, 0
local function guard(name, fn)
    local ok, e = pcall(fn)
    if not ok then err(name, e) end
end
re.on_frame(function()
    local now = os.clock()
    if now - last_cfg_read > 0.5 then
        last_cfg_read = now
        guard("config", load_cfg)
    end
    guard("player", refresh_player)
    guard("health", apply_health)
    guard("pesetas", apply_pesetas)
    guard("game_speed", apply_speed)
    guard("fov", apply_fov)
    guard("hotkeys", hotkeys)

    if now - last_status > 1.0 then
        last_status = now
        local s = { time = now, in_game = P.hp ~= nil, cheats = {}, hooks = status.hooks,
            counters = status.counters, values = status.values, errors = status.errors, version = 1 }
        for _, c in ipairs(CHEATS) do
            s.cheats[c.id] = { value = c.kind == "toggle" and (on(c.id) and 1 or 0) or num(c.id), label = c.label, key = c.key }
        end
        local out = {}
        enc(s, out)
        write_file(STATUS_FILE, table.concat(out))
    end
end)

-- ---------- in-game menu (REFramework: Insert > Script Generated UI) ----------
re.on_draw_ui(function()
    if imgui.tree_node("Hilt Cheats") then
        local changed = false
        for _, c in ipairs(CHEATS) do
            local label = c.label .. "  [" .. c.key .. "]"
            if c.kind == "toggle" then
                local ch, v = imgui.checkbox(label, on(c.id))
                if ch then cfg[c.id] = v and "1" or "0" changed = true end
            else
                local ch, v = imgui.slider_float(label, num(c.id), c.min, c.max)
                if ch then
                    v = c.min + math.floor((v - c.min) / c.step + 0.5) * c.step
                    cfg[c.id] = fmt(v)
                    changed = true
                end
            end
        end
        local ch, v = imgui.checkbox("Hotkeys", cfg.hotkeys == "1")
        if ch then cfg.hotkeys = v and "1" or "0" changed = true end
        if changed then save_cfg() end
        imgui.tree_pop()
    end
end)
