-- Hilt RE Engine pack (REFramework autorun script).
--
-- Cheats that work through engine-level objects only, so any RE Engine game can use them.
-- Hilt writes your choices to reframework/data/hilt/cheats.ini; hotkeys write back to it.
-- What really happened in game (call found, value read back) goes to hilt/cheats_status.json,
-- which is how Hilt knows whether each cheat works on this game and build.

local CFG_FILE = "hilt/cheats.ini"
local STATUS_FILE = "hilt/cheats_status.json"

-- Values come from Hilt as numbers. A hotkey steps the value up; Shift + hotkey steps it down.
local CHEATS = {
    { id = "game_speed", label = "Game Speed", vk = 0x70, key = "F1", min = 0.1, max = 5.0, step = 0.1, default = 1.0 },
    { id = "fov_add",    label = "Change FOV", vk = 0x71, key = "F2", min = -30, max = 60, step = 5, default = 0 },
}
local VK_SHIFT = 0x10

local cfg = { hotkeys = "1" }
for _, c in ipairs(CHEATS) do cfg[c.id] = tostring(c.default) end

local function num(id)
    for _, c in ipairs(CHEATS) do
        if c.id == id then
            local v = tonumber(cfg[id]) or c.default
            if v < c.min then v = c.min elseif v > c.max then v = c.max end
            return v
        end
    end
    return 0
end
local last_cfg_text = nil
local status = { hooks = {}, counters = {}, values = {}, errors = {} }

local function on(id) return cfg[id] == "1" end
local function fmt(v) v = math.floor(v * 1000 + 0.5) / 1000 if v == math.floor(v) then return tostring(math.floor(v)) end return tostring(v) end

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

local function err(name, e) status.errors[name] = tostring(e) end

-- ---------- game speed: via.Application global speed ----------
local app_type = sdk.find_type_definition("via.Application")
local has_speed = app_type ~= nil
    and app_type:get_method("set_GlobalSpeed") ~= nil
    and app_type:get_method("get_GlobalSpeed") ~= nil
status.hooks.game_speed = has_speed and "ok" or "via.Application has no GlobalSpeed in this game"
local speed_changed = false  -- only put speed back to 1 if Hilt changed it

local function app() return sdk.get_native_singleton("via.Application") end
local function get_speed()
    local a = app()
    if a == nil then return nil end
    local ok, v = pcall(sdk.call_native_func, a, app_type, "get_GlobalSpeed")
    return ok and v or nil
end
local function set_speed(v)
    local a = app()
    if a == nil then return false end
    return (pcall(sdk.call_native_func, a, app_type, "set_GlobalSpeed", v))
end

local function apply_speed()
    if not has_speed then return end
    local want = num("game_speed")
    if math.abs(want - 1.0) < 0.001 then want = nil end
    local now0 = get_speed()
    -- The game pauses (menus, inventory) by setting speed 0. Leave pauses alone.
    if now0 ~= nil and now0 < 0.01 then status.values.speed = 0 return end
    if want then
        local now = now0
        if now == nil or math.abs(now - want) > 0.001 then
            if not set_speed(want) then err("game_speed", "set_GlobalSpeed failed") end
        end
        speed_changed = true
    elseif speed_changed then
        set_speed(1.0)
        speed_changed = false
    end
    local now = get_speed()
    if now ~= nil then
        status.values.speed = math.floor(now * 100 + 0.5) / 100
        -- Self-check: the value we asked for is the value the game holds.
        if want then
            status.hooks.game_speed = math.abs(now - want) < 0.01 and "ok" or "speed didn't stick"
        end
    end
end

-- ---------- FOV: the camera the engine is using ----------
local base_fov = nil      -- the game's own FOV, learned while the cheat is off
local fov_set = false

local function cam_fov(cam)
    local ok, v = pcall(cam.call, cam, "get_FOV")
    return ok and v or nil
end

local function apply_fov()
    local cam = sdk.get_primary_camera()
    if cam == nil then return false end
    local cur = cam_fov(cam)
    if cur == nil then
        status.hooks.fov = "camera has no FOV here"
        return true
    end
    local add = num("fov_add")
    if add ~= 0 then
        if base_fov == nil then base_fov = cur end
        local want = base_fov + add
        -- Self-check: if what we set last frame is gone, the game rewrites the FOV every frame.
        if fov_set and math.abs(cur - want) > 0.5 then
            status.counters.fov_resets = (status.counters.fov_resets or 0) + 1
        end
        if math.abs(cur - want) > 0.01 then
            local ok = pcall(cam.call, cam, "set_FOV", want)
            if not ok then err("fov", "set_FOV failed") end
        end
        fov_set = true
        local after = cam_fov(cam)
        status.values.fov = after and math.floor(after * 10 + 0.5) / 10 or nil
        if not (after and math.abs(after - want) < 0.5) then
            status.hooks.fov = "set_FOV didn't take"
        elseif (status.counters.fov_resets or 0) > 30 then
            status.hooks.fov = "the game resets the FOV every frame; Hilt re-applies it, check it looks wider"
        else
            status.hooks.fov = "ok"
        end
    else
        if fov_set and base_fov ~= nil then pcall(cam.call, cam, "set_FOV", base_fov) end
        fov_set = false
        status.counters.fov_resets = 0
        base_fov = cur
        status.values.fov = math.floor(cur * 10 + 0.5) / 10
        status.hooks.fov = "ok"
    end
    return true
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
            local v = num(c.id) + (shift and -c.step or c.step)
            if v < c.min then v = c.min elseif v > c.max then v = c.max end
            cfg[c.id] = fmt(v)
            changed = true
        end
        key_was_down[c.vk] = down
    end
    if changed then save_cfg() end
end

-- ---------- main loop ----------
local last_cfg_read, last_status, in_game = 0, 0, false
re.on_frame(function()
    local now = os.clock()
    if now - last_cfg_read > 0.5 then
        last_cfg_read = now
        local ok, e = pcall(load_cfg)
        if not ok then err("config", e) end
    end
    local ok1, e1 = pcall(apply_speed)
    if not ok1 then err("game_speed", e1) end
    local ok2, r2 = pcall(apply_fov)
    if not ok2 then err("fov", r2) else in_game = r2 end
    local ok3, e3 = pcall(hotkeys)
    if not ok3 then err("hotkeys", e3) end

    if now - last_status > 1.0 then
        last_status = now
        local s = { time = now, in_game = in_game, cheats = {}, hooks = status.hooks,
            counters = status.counters, values = status.values, errors = status.errors, version = 1 }
        for _, c in ipairs(CHEATS) do s.cheats[c.id] = { value = num(c.id), label = c.label, key = c.key } end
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
            local ch, v = imgui.slider_float(c.label .. "  [" .. c.key .. " / Shift+" .. c.key .. "]", num(c.id), c.min, c.max)
            if ch then
                v = c.min + math.floor((v - c.min) / c.step + 0.5) * c.step
                cfg[c.id] = fmt(v)
                changed = true
            end
        end
        local ch, v = imgui.checkbox("Hotkeys", cfg.hotkeys == "1")
        if ch then cfg.hotkeys = v and "1" or "0" changed = true end
        if changed then save_cfg() end
        imgui.tree_pop()
    end
end)
