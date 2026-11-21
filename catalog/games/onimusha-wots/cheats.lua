-- Hilt cheats for Onimusha: Way of the Sword (REFramework autorun script).
--
-- Hilt writes your choices to reframework/data/hilt/cheats.ini and this script applies them.
-- Hotkeys (F1-F11) toggle cheats in game and are written back to the same file, so Hilt's
-- switches stay in sync. Status (what is really working) goes to hilt/cheats_status.json.
-- Every class and method used here was confirmed in this game build by Hilt's probe.

local CFG_FILE = "hilt/cheats.ini"
local STATUS_FILE = "hilt/cheats_status.json"

-- id, label, hotkey (virtual-key code), kind
local CHEATS = {
    { id = "god_mode",       label = "God Mode / Ignore Hits",  vk = 0x70, key = "F1" },
    { id = "inf_health",     label = "Unlimited Health",        vk = 0x71, key = "F2" },
    { id = "inf_rikido",     label = "Unlimited Rikido",        vk = 0x72, key = "F3" },
    { id = "max_oni_power",  label = "Max Oni Power",           vk = 0x73, key = "F4" },
    { id = "max_oni_form",   label = "Unlimited Oni Form",      vk = 0x74, key = "F5" },
    { id = "max_ultimate",   label = "Ultimate Always Ready",   vk = 0x75, key = "F6" },
    { id = "max_skill",      label = "Max Skill Gauge",         vk = 0x76, key = "F7" },
    { id = "oni_vision",     label = "Oni Vision Range x2",     vk = 0x77, key = "F8" },
    { id = "fast_bow",       label = "Fast Bow Charge",         vk = 0x78, key = "F9" },
    { id = "inf_buffs",      label = "Unlimited Item Buffs",    vk = 0x79, key = "F10" },
    { id = "auto_absorb",    label = "Auto Absorb Souls",       vk = 0x7A, key = "F11" },
}

local cfg = { hotkeys = "1" }
for _, c in ipairs(CHEATS) do cfg[c.id] = "0" end
local last_cfg_text = nil
local status = { hooks = {}, counters = {}, values = {}, errors = {} }

local function on(id) return cfg[id] == "1" end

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
    local lines = { "# Hilt cheats. Written by Hilt and by in-game hotkeys. 1 = on, 0 = off." }
    for _, c in ipairs(CHEATS) do lines[#lines + 1] = c.id .. "=" .. cfg[c.id] end
    lines[#lines + 1] = "hotkeys=" .. cfg.hotkeys
    return table.concat(lines, "\n") .. "\n"
end

local function load_cfg()
    local text = read_file(CFG_FILE)
    if text == nil then
        last_cfg_text = cfg_text()
        write_file(CFG_FILE, last_cfg_text)
        return
    end
    if text == last_cfg_text then return end
    last_cfg_text = text
    for line in text:gmatch("[^\r\n]+") do
        local k, v = line:match("^%s*([%w_]+)%s*=%s*([%w%.]+)")
        if k and cfg[k] ~= nil then cfg[k] = v end
    end
end

local function save_cfg()
    last_cfg_text = cfg_text()
    write_file(CFG_FILE, last_cfg_text)
end

-- ---------- helpers ----------
local function count(name)
    status.counters[name] = (status.counters[name] or 0) + 1
end
local function err(name, e)
    status.errors[name] = tostring(e)
end
local function field(obj, name)
    if obj == nil then return nil end
    local ok, v = pcall(obj.get_field, obj, name)
    if ok then return v end
    return nil
end
local function call(obj, name, ...)
    if obj == nil then return nil end
    local ok, v = pcall(obj.call, obj, name, ...)
    if ok then return v end
    return nil
end
local function addr(obj)
    if obj == nil then return nil end
    local ok, a = pcall(obj.get_address, obj)
    return ok and a or nil
end

-- ---------- player lookup (refreshed every frame, cheap) ----------
local P = {}
local function refresh_player()
    P = {}
    local pm = sdk.get_managed_singleton("app.PlayerManager")
    if pm == nil then return end
    local info = call(pm, "getControllingPlayer")
    if info == nil then return end
    P.info = info
    P.entity = field(info, "<CharacterEntity>k__BackingField")
    P.character = field(info, "<Character>k__BackingField")
    local holder = field(info, "_ContextHolder")
    P.ctx = field(holder, "_ContextCore")
    P.damage = field(P.entity, "_DamageInterface")
    P.damage_addr = addr(P.damage)
    P.character_addr = addr(P.character)
end

-- ---------- hooks (installed once; do nothing while their cheat is off) ----------
local function hook(type_name, method_name, pre, post)
    local ok, e = pcall(function()
        local td = sdk.find_type_definition(type_name)
        if td == nil then error("type not found") end
        local m = td:get_method(method_name)
        if m == nil then error("method not found") end
        sdk.hook(m, pre, post)
    end)
    status.hooks[type_name .. "." .. method_name] = ok and "ok" or ("failed: " .. tostring(e))
end

local function is_player_damage(this_ptr)
    if P.damage_addr == nil or this_ptr == nil then return false end
    local ok, obj = pcall(sdk.to_managed_object, this_ptr)
    return ok and obj ~= nil and addr(obj) == P.damage_addr
end

-- God mode: the player's damage handler says "don't apply this hit".
-- cPlayerApplyDamage is only ever used for the player.
hook("app.cPlayerApplyDamage", "isApplyDamage", nil, function(retval)
    if on("god_mode") then
        count("god_mode_hits_ignored")
        return sdk.to_ptr(0)
    end
    return retval
end)

-- Time of the last hit the health cheats saw (used for the heal-back below).
local last_hit_time = -100

-- Unlimited health, part 1: zero the HP loss of every hit just before it's applied.
hook("app.cPlayerApplyDamage", "doApplyStockDamage", function(args)
    if on("inf_health") then
        local ok, param = pcall(sdk.to_managed_object, args[3])
        if ok and param ~= nil then
            pcall(param.set_field, param, "HealthDecrease", 0)
            pcall(param.set_field, param, "Damage", 0.0)
            last_hit_time = os.clock()
            count("inf_health_hits_zeroed")
        end
    end
end, nil)

-- Unlimited health, part 1b: HP changes go through CharacterBase.addHealth(type, value, flag)
-- with type DAMAGE (1). For the player, turn the amount into 0.
local ADD_HEALTH_DAMAGE = 1
hook("app.CharacterBase", "addHealth", function(args)
    if not on("inf_health") or P.character_addr == nil then return end
    local ok, this = pcall(sdk.to_managed_object, args[2])
    if not ok or this == nil or addr(this) ~= P.character_addr then return end
    local kind = sdk.to_int64(args[3]) & 0xFFFFFFFF
    if kind == ADD_HEALTH_DAMAGE then
        args[4] = sdk.to_ptr(0)
        last_hit_time = os.clock()
        count("inf_health_damage_blocked")
    end
end, nil)

-- Unlimited health, part 2: "leave one HP" so the player can never be killed.
local leave_one_is_player = false
hook("app.cCharacterApplyDamage", "checkHealthLeaveOne", function(args)
    leave_one_is_player = on("inf_health") and is_player_damage(args[2])
end, function(retval)
    if leave_one_is_player then
        leave_one_is_player = false
        count("inf_health_leave_one")
        return sdk.to_ptr(1)
    end
    return retval
end)

-- Auto absorb souls: the game asks the player's absorption supporter whether automatic
-- absorption is enabled; answer yes while the cheat is on.
hook("app.cPlayerSoulAbsorptionSupporter", "isEnableAutoAbsorptionType", nil, function(retval)
    if on("auto_absorb") then
        count("auto_absorb_forced")
        return sdk.to_ptr(1)
    end
    return retval
end)

-- ---------- per-frame cheats ----------
local vision_backup = nil
local VISION_FIELDS = { "_ActivationRangeMax", "_ActivationRangeMax_SkllUp", "_DetectItemRangeMax",
    "_DetectItemRangeMax_SkllUp", "_OniSenseStartRange", "_OniSenseStartRange_SkillUp",
    "_OniSenseEndRange", "_OniSenseEndRange_SkillUp", "_Oni_EyeActivationCollectRange" }

local function apply_vision()
    local sup = field(P.entity, "<OniEyeActivationSupporter>k__BackingField")
    local param = field(sup, "_Param")
    if param == nil then return end
    if on("oni_vision") then
        if vision_backup == nil then
            vision_backup = {}
            for _, f in ipairs(VISION_FIELDS) do
                local v = field(param, f)
                if type(v) == "number" then
                    vision_backup[f] = v
                    pcall(param.set_field, param, f, v * 2.0)
                end
            end
        end
        status.values.oni_vision_range = field(param, "_ActivationRangeMax")
    elseif vision_backup ~= nil then
        for f, v in pairs(vision_backup) do pcall(param.set_field, param, f, v) end
        vision_backup = nil
        status.values.oni_vision_range = field(param, "_ActivationRangeMax")
    end
end

-- Fast bow charge: the two-handed bow's charge timers live in the sub-weapon param asset.
-- Shrink them while on and put the originals back when off. If the asset object changes
-- (new area or save), the old backup is dropped instead of being written into the new one.
local BOW_FIELDS = { "_SubWeaponBow_Two_TimerCharge1", "_SubWeaponBow_Two_TimerCharge2" }
local BOW_FAST = 0.05
local bow_backup, bow_param_addr = nil, nil

local function apply_bow()
    local param = field(field(P.entity, "<SubWeapon>k__BackingField"), "_Param")
    if param == nil then return end
    local a = addr(param)
    if bow_param_addr ~= a then bow_backup, bow_param_addr = nil, a end
    if on("fast_bow") then
        if bow_backup == nil then
            bow_backup = {}
            for _, f in ipairs(BOW_FIELDS) do
                local v = field(param, f)
                if type(v) == "number" then
                    bow_backup[f] = v
                    pcall(param.set_field, param, f, math.min(v, BOW_FAST))
                end
            end
        end
    elseif bow_backup ~= nil then
        for f, v in pairs(bow_backup) do pcall(param.set_field, param, f, v) end
        bow_backup = nil
    end
    status.values.bow_charge = field(param, BOW_FIELDS[1])
end

-- Unlimited item buffs: timed buffs from items sit in the player's bad-status list as
-- app.PlayerBadStatus.cPlayerItemBuff. Reset their timers twice a second.
local last_buff_reset = -100
local function apply_buffs()
    if not on("inf_buffs") then return end
    local now = os.clock()
    if now - last_buff_reset < 0.5 then return end
    last_buff_reset = now
    local list = field(field(P.entity, "<BadStatusController>k__BackingField"), "_BadStatusList")
    if list == nil then return end
    local n = call(list, "get_Count") or 0
    local held = 0
    for i = 0, n - 1 do
        local b = call(list, "get_Item", i)
        if b ~= nil then
            local ok, td = pcall(b.get_type_definition, b)
            if ok and td ~= nil and td:get_full_name() == "app.PlayerBadStatus.cPlayerItemBuff"
                and call(b, "isTimeLimitedBuff") then
                call(b, "resetTime")
                held = held + 1
            end
        end
    end
    status.values.buffs_held = held
end

local ADD_HEALTH_HEAL = 0
local last_heal = -100

local function apply_frame()
    local ctx, ent = P.ctx, P.entity

    -- Unlimited health, backup: shortly after any hit, heal back to full.
    local now = os.clock()
    if on("inf_health") and P.character ~= nil and now - last_hit_time < 1.5 and now - last_heal > 0.25 then
        last_heal = now
        call(P.character, "addHealth", ADD_HEALTH_HEAL, 100000, false)
        count("inf_health_heals")
    end

    -- Rikido gauge (stamina/posture): keep it full.
    local guage = field(field(ent, "<RikidoSupporter>k__BackingField"), "_Guage")
    if guage ~= nil then
        local maxv = field(guage, "_MaxValue")
        if on("inf_rikido") and type(maxv) == "number" then
            pcall(guage.set_field, guage, "_CurrentValue", maxv)
        end
        status.values.rikido = { field(guage, "_CurrentValue"), maxv }
    end

    if ctx ~= nil then
        if on("max_oni_power") then call(ctx, "setOniEnergyToMax") end
        status.values.oni_power = { field(ctx, "<OniEnergy>k__BackingField"), field(ctx, "<OniEnergyMax>k__BackingField") }

        local form_max = field(ctx, "<OniChangeEnergyMax>k__BackingField")
        if on("max_oni_form") and type(form_max) == "number" then
            local cur = field(ctx, "<OniChangeEnergy>k__BackingField")
            if type(cur) == "number" and cur < form_max then call(ctx, "setOniChangeEnergy", form_max, false) end
        end
        status.values.oni_form = { field(ctx, "<OniChangeEnergy>k__BackingField"), form_max }

        local ult_max = field(ctx, "<OniUltimateAttackEnergyMax>k__BackingField")
        if on("max_ultimate") and type(ult_max) == "number" then
            call(ctx, "set_OniUltimateAttackEnergy", ult_max)
        end
        status.values.ultimate = { field(ctx, "<OniUltimateAttackEnergy>k__BackingField"), ult_max }
    end

    local skill5 = field(field(ent, "<SkillSupporter>k__BackingField"), "<Skill5Manager>k__BackingField")
    if skill5 ~= nil then
        local gmax = call(skill5, "getGaugeMax")
        if on("max_skill") and type(gmax) == "number" then call(skill5, "set_Gauge", gmax) end
        status.values.skill = { call(skill5, "get_Gauge"), gmax }
    end

    apply_vision()
    apply_bow()
    apply_buffs()
end

-- ---------- hotkeys ----------
local key_was_down = {}
local function hotkeys()
    if cfg.hotkeys ~= "1" then return end
    local changed = false
    for _, c in ipairs(CHEATS) do
        local down = reframework:is_key_down(c.vk)
        if down and not key_was_down[c.vk] then
            cfg[c.id] = on(c.id) and "0" or "1"
            changed = true
        end
        key_was_down[c.vk] = down
    end
    if changed then save_cfg() end
end

-- ---------- main loop ----------
local last_cfg_read, last_status = 0, 0
re.on_frame(function()
    local now = os.clock()
    if now - last_cfg_read > 0.5 then
        last_cfg_read = now
        local ok, e = pcall(load_cfg)
        if not ok then err("config", e) end
    end
    local ok1, e1 = pcall(refresh_player)
    if not ok1 then err("player", e1) end
    if P.entity ~= nil then
        local ok2, e2 = pcall(apply_frame)
        if not ok2 then err("apply", e2) end
    end
    local ok3, e3 = pcall(hotkeys)
    if not ok3 then err("hotkeys", e3) end

    if now - last_status > 1.0 then
        last_status = now
        local s = { time = now, in_game = P.entity ~= nil, cheats = {}, hooks = status.hooks,
            counters = status.counters, values = status.values, errors = status.errors, version = 1 }
        for _, c in ipairs(CHEATS) do s.cheats[c.id] = { on = on(c.id), label = c.label, key = c.key } end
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
            local ch, v = imgui.checkbox(c.label .. "  [" .. c.key .. "]", on(c.id))
            if ch then cfg[c.id] = v and "1" or "0" changed = true end
        end
        local ch, v = imgui.checkbox("Hotkeys F1-F11", cfg.hotkeys == "1")
        if ch then cfg.hotkeys = v and "1" or "0" changed = true end
        if changed then save_cfg() end
        imgui.tree_pop()
    end
end)
