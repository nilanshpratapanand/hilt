-- Hilt probe for Resident Evil 4 (2023) (REFramework autorun script).
-- Read-only: it never changes the game. Writes to reframework/data/hilt/:
--   re4_types.json  classes whose names match cheat topics (health, ammo, items...), with
--                   their fields and methods, and which of them are live singletons (once)
--   re4_live.json   current values on those singletons and one level below (every 5 s)
--   re4_probe.log   progress and any errors
-- Remove it from reframework/autorun when done (Hilt does this for you).

local OUT = "hilt/"
local KEYWORDS = {
    "hitpoint", "health", "damage", "invincib", "ammo", "bullet", "magazine", "reload",
    "durab", "knife", "parry", "melee", "armor", "vest", "inventory", "item", "money",
    "pta", "peseta", "spinel", "token", "craft", "merchant", "charactermanager",
    "playermanager", "playercontext", "playerbase", "gamerank", "difficulty", "weapon",
    "character", "player", "gun", "shell", "stock", "rank", "shop", "status",
}
local MAX_TYPES = 900

local log_lines = {}
local function log(s)
    log_lines[#log_lines + 1] = string.format("%.1f %s", os.clock(), tostring(s))
    local f = io.open(OUT .. "re4_probe.log", "w")
    if f then f:write(table.concat(log_lines, "\n")) f:close() end
end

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
        if #v > 0 or next(v) == nil then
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
local function write_json(name, v)
    local out = {}
    enc(v, out)
    local f = io.open(OUT .. name, "w")
    if f then f:write(table.concat(out)) f:close() end
end

local function safe(fn, ...)
    local ok, v = pcall(fn, ...)
    if ok then return v end
    return nil
end
local function tname(t) return t and safe(t.get_full_name, t) or "?" end

local function matches(name)
    local n = name:lower()
    for _, k in ipairs(KEYWORDS) do
        if n:find(k, 1, true) then return true end
    end
    return false
end

-- ---------- 1. classes ----------
local function describe(t)
    local d = { fields = {}, methods = {} }
    local parent = safe(t.get_parent_type, t)
    d.parent = parent and tname(parent) or nil
    for _, f in ipairs(safe(t.get_fields, t) or {}) do
        d.fields[#d.fields + 1] = {
            name = safe(f.get_name, f) or "?",
            type = tname(safe(f.get_type, f)),
            static = safe(f.is_static, f) or false,
        }
    end
    for _, m in ipairs(safe(t.get_methods, t) or {}) do
        d.methods[#d.methods + 1] = {
            name = safe(m.get_name, m) or "?",
            ret = tname(safe(m.get_return_type, m)),
            params = safe(m.get_num_params, m) or -1,
        }
    end
    return d
end

local singletons = {}  -- name -> true

-- Starting points: likely class names. Only the ones that exist in this game are used; from
-- there the probe follows every class mentioned in fields and method signatures that matches
-- a cheat topic, so the real names are found even when a guess is wrong.
local SEEDS = {}
for _, ns in ipairs({ "chainsaw.", "app.", "" }) do
    for _, n in ipairs({
        "CharacterManager", "PlayerManager", "CharacterContext", "PlayerContext", "PlayerBaseContext",
        "HitPoint", "HitPointController", "InventoryManager", "Inventory", "ItemManager", "ItemUseManager",
        "GameStatsManager", "GameRankSystem", "DifficultyManager", "WeaponManager", "GunManager",
        "MerchantManager", "ShopManager", "GameManager", "MainGameManager", "PlayerController",
        "CharacterBackup", "PlayerStatus", "GameStatus", "CurrencyManager", "MoneyManager",
        "KnifeManager", "ArmorManager", "ParryManager", "MeleeManager", "CraftManager",
    }) do SEEDS[#SEEDS + 1] = ns .. n end
end

local function strip(name)
    -- "System.Collections.Generic.List`1<chainsaw.Foo>" -> "chainsaw.Foo"; arrays "Foo[]" -> "Foo"
    local inner = name:match("<([^<>,]+)>") or name
    return (inner:gsub("%[%]$", ""))
end

local function dump_types()
    local out, queue, seen, count = {}, {}, {}, 0
    for _, n in ipairs(SEEDS) do
        local t = safe(sdk.find_type_definition, n)
        if t then queue[#queue + 1] = t end
    end
    log("seed classes found: " .. #queue .. " of " .. #SEEDS)
    -- Also try REFramework's singleton list if this build has it.
    local list = safe(sdk.get_managed_singletons)
    if type(list) == "table" then
        for _, s in ipairs(list) do
            local inst = s.instance or s
            local td = inst and safe(inst.get_type_definition, inst)
            local n = td and tname(td)
            if n and matches(n) then queue[#queue + 1] = td end
        end
        log("singleton list available: " .. #list)
    end
    local i = 1
    while i <= #queue and count < MAX_TYPES do
        local t = queue[i]
        i = i + 1
        local name = tname(t)
        if name ~= "?" and not seen[name] then
            seen[name] = true
            count = count + 1
            local d = describe(t)
            if safe(sdk.get_managed_singleton, name) ~= nil then
                d.singleton = true
                singletons[name] = true
            end
            out[name] = d
            local refs = {}
            for _, f in ipairs(d.fields) do refs[#refs + 1] = f.type end
            for _, m in ipairs(d.methods) do refs[#refs + 1] = m.ret end
            if d.parent then refs[#refs + 1] = d.parent end
            for _, r in ipairs(refs) do
                local rn = strip(r)
                if not seen[rn] and not rn:find("^System%.") and not rn:find("^via%.") and matches(rn) then
                    local rt = safe(sdk.find_type_definition, rn)
                    if rt then queue[#queue + 1] = rt end
                end
            end
        end
    end
    local nsing = 0
    for _ in pairs(singletons) do nsing = nsing + 1 end
    log("classes dumped: " .. count .. ", live singletons: " .. nsing)
    write_json("re4_types.json", out)
end

-- ---------- 2. live values ----------
local function value_of(obj, field)
    local v = safe(obj.get_field, obj, field)
    local tv = type(v)
    if tv == "number" or tv == "boolean" or tv == "string" then return v end
    if v ~= nil and tv == "userdata" then
        local td = safe(v.get_type_definition, v)
        return td and ("<" .. tname(td) .. ">") or "<object>"
    end
    return nil
end

local function snapshot(obj, depth)
    local td = safe(obj.get_type_definition, obj)
    if td == nil then return nil end
    local s = { type = tname(td), fields = {} }
    for _, f in ipairs(safe(td.get_fields, td) or {}) do
        if not safe(f.is_static, f) then
            local fname = safe(f.get_name, f) or "?"
            s.fields[fname] = value_of(obj, fname)
            if depth > 0 then
                local child = safe(obj.get_field, obj, fname)
                if child ~= nil and type(child) == "userdata" and safe(child.get_type_definition, child) then
                    local cname = tname(child:get_type_definition())
                    if matches(cname) then s.fields[fname] = snapshot(child, depth - 1) end
                end
            end
        end
    end
    return s
end

local function dump_live()
    local live = {}
    for name in pairs(singletons) do
        local obj = safe(sdk.get_managed_singleton, name)
        if obj ~= nil then live[name] = snapshot(obj, 1) end
    end
    write_json("re4_live.json", live)
end

-- ---------- schedule ----------
local done_types, last_live = false, 0
re.on_frame(function()
    local now = os.clock()
    if not done_types and now > 8 then
        done_types = true
        local ok, e = pcall(dump_types)
        if not ok then log("types failed: " .. tostring(e)) end
    end
    if done_types and now - last_live > 5 then
        last_live = now
        local ok, e = pcall(dump_live)
        if not ok then log("live failed: " .. tostring(e)) end
    end
end)
log("probe loaded")
