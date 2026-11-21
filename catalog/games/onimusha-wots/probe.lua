-- Hilt probe v2 for Onimusha: Way of the Sword (REFramework autorun script).
-- Read-only: it never changes the game. Writes to reframework/data/hilt/:
--   player.json        live values of the controlled player (every 3 s while in game)
--   player_types.json  fields + methods of every class reached from the player (once)
-- Delete this file from reframework/autorun when done.

local OUT_DIR = "hilt/"

-- ---------- tiny JSON encoder ----------
local function esc(s)
    return (s:gsub('[%c"\\]', function(c)
        if c == '"' then return '\\"' elseif c == '\\' then return '\\\\'
        elseif c == '\n' then return '\\n' elseif c == '\t' then return '\\t'
        else return string.format('\\u%04x', c:byte()) end
    end))
end

local function enc(v, out)
    local t = type(v)
    if t == "table" then
        if #v > 0 or next(v) == nil then
            out[#out + 1] = "["
            for i, x in ipairs(v) do
                if i > 1 then out[#out + 1] = "," end
                enc(x, out)
            end
            out[#out + 1] = "]"
        else
            out[#out + 1] = "{"
            local first = true
            local keys = {}
            for k in pairs(v) do keys[#keys + 1] = tostring(k) end
            table.sort(keys)
            for _, k in ipairs(keys) do
                if not first then out[#out + 1] = "," end
                first = false
                out[#out + 1] = '"' .. esc(k) .. '":'
                enc(v[k], out)
            end
            out[#out + 1] = "}"
        end
    elseif t == "string" then
        out[#out + 1] = '"' .. esc(v) .. '"'
    elseif t == "number" then
        if v ~= v or v == math.huge or v == -math.huge then out[#out + 1] = "null"
        else out[#out + 1] = tostring(v) end
    elseif t == "boolean" then
        out[#out + 1] = tostring(v)
    else
        out[#out + 1] = "null"
    end
end

local function write_json(name, value)
    local out = {}
    enc(value, out)
    local f = io.open(OUT_DIR .. name, "w")
    if f then
        f:write(table.concat(out))
        f:close()
    end
end

local function tname(td)
    if td == nil then return "?" end
    local ok, n = pcall(td.get_full_name, td)
    return ok and n or "?"
end

-- ---------- type descriptions ----------
local described = {}
local type_out = {}

local function describe(td)
    local name = tname(td)
    if described[name] or not name:find("^app%.") then return end
    described[name] = true
    local d = { name = name, parent = tname(td:get_parent_type()), fields = {}, methods = {} }
    local okf, fields = pcall(td.get_fields, td)
    if okf and fields then
        for _, f in ipairs(fields) do
            d.fields[#d.fields + 1] = (f:is_static() and "static " or "") .. f:get_name() .. ": " .. tname(f:get_type())
        end
    end
    local okm, methods = pcall(td.get_methods, td)
    if okm and methods then
        for i, m in ipairs(methods) do
            if i > 300 then break end
            local ps = {}
            local okp, ptypes = pcall(m.get_param_types, m)
            if okp and ptypes then
                for _, p in ipairs(ptypes) do ps[#ps + 1] = tname(p) end
            end
            d.methods[#d.methods + 1] = m:get_name() .. "(" .. table.concat(ps, ", ") .. ") -> " .. tname(m:get_return_type())
        end
    end
    type_out[#type_out + 1] = d
    local parent = td:get_parent_type()
    if parent ~= nil then describe(parent) end
end

-- ---------- snapshots ----------
local function get_field(obj, name)
    local ok, v = pcall(obj.get_field, obj, name)
    if ok then return v end
    return nil
end

local snapshot

local function simple(v)
    local tv = type(v)
    return tv == "number" or tv == "boolean" or tv == "string"
end

local function snap_value(v, ftype, depth, seen)
    if simple(v) then return v end
    if type(v) ~= "userdata" then return nil end
    if depth <= 0 or not ftype:find("^app%.") then return "<" .. ftype .. ">" end
    local ok, sub = pcall(snapshot, v, depth - 1, seen)
    if ok then return sub end
    return "<" .. ftype .. ">"
end

snapshot = function(obj, depth, seen)
    if obj == nil then return nil end
    local okt, td = pcall(obj.get_type_definition, obj)
    if not okt or td == nil then return tostring(obj) end
    local name = tname(td)
    describe(td)
    local okaddr, addr = pcall(obj.get_address, obj)
    addr = okaddr and tostring(addr) or "?"
    if seen[addr] then return { type = name, ref = addr } end
    seen[addr] = true

    -- arrays: list up to 16 elements
    if name:sub(-2) == "[]" then
        local res = { type = name, items = {} }
        local oke, elems = pcall(obj.get_elements, obj)
        if oke and type(elems) == "table" then
            res.length = #elems
            for i = 1, math.min(#elems, 16) do
                res.items[#res.items + 1] = snap_value(elems[i], name:sub(1, -3), depth, seen)
            end
        end
        return res
    end

    local res = { type = name, fields = {} }
    local cur, hops = td, 0
    while cur ~= nil and hops < 6 do
        local okf, fields = pcall(cur.get_fields, cur)
        if okf and fields then
            for _, f in ipairs(fields) do
                if not f:is_static() then
                    local fname = f:get_name()
                    res.fields[fname] = snap_value(get_field(obj, fname), tname(f:get_type()), depth, seen)
                end
            end
        end
        cur = cur:get_parent_type()
        hops = hops + 1
        if cur ~= nil and not tname(cur):find("^app%.") then break end
    end
    return res
end

-- Call a getter; returns nil instead of erroring.
local function try_call(obj, method, ...)
    if obj == nil then return nil end
    local ok, v = pcall(obj.call, obj, method, ...)
    if ok then return v end
    return nil
end

local last = 0
local types_written = false

re.on_frame(function()
    local now = os.clock()
    if now - last < 3.0 then return end
    last = now

    local pm = sdk.get_managed_singleton("app.PlayerManager")
    if pm == nil then return end
    local info = try_call(pm, "getControllingPlayer")
    if info == nil then
        write_json("player.json", { time = now, status = "no controlling player yet (load a save)" })
        return
    end
    local entity = get_field(info, "<CharacterEntity>k__BackingField")
    local character = get_field(info, "<Character>k__BackingField")
    local context = get_field(info, "_ContextHolder")
    local out = {
        time = now,
        is_dead = try_call(pm, "isPlayerDead"),
        is_health_zero = try_call(pm, "isPlayerHealthZero"),
        entity = entity and snapshot(entity, 2, {}) or "nil",
        character = character and snapshot(character, 2, {}) or "nil",
        context = context and snapshot(context, 3, {}) or "nil",
    }
    write_json("player.json", out)
    if not types_written and entity ~= nil then
        types_written = true
        write_json("player_types.json", type_out)
    end
end)
