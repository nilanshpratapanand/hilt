-- Minimal fake of the REFramework API, enough to run hilt_cheats.lua outside the game.
FILES = {}
io = { open = function(name, mode)
  if mode == "w" then
    local buf = {}
    return { write = function(_, t) buf[#buf+1] = t end, close = function() FILES[name] = table.concat(buf) end }
  end
  if FILES[name] == nil then return nil end
  local t = FILES[name]
  return { read = function() return t end, close = function() end }
end }
CLOCK = 0
os = { clock = function() return CLOCK end }

local function obj(typename, fields, methods)
  local o = { _t = typename, _f = fields or {}, _m = methods or {} }
  o.get_field = function(self, n) return self._f[n] end
  o.set_field = function(self, n, v) self._f[n] = v end
  o.call = function(self, n, ...) local m = self._m[n]; if m == nil then error("no method " .. n) end return m(self, ...) end
  o.get_address = function(self) return tostring(self) end
  o.get_type_definition = function(self) return { get_full_name = function() return self._t end } end
  return o
end
OBJ = obj

HOOKS = {}
sdk = {
  find_type_definition = function(t) return { get_method = function(_, m) return t .. "." .. m end } end,
  hook = function(m, pre, post) HOOKS[m] = { pre = pre, post = post } end,
  to_ptr = function(v) return { ptr = v } end,
  to_managed_object = function(p) return p end,
  to_int64 = function(v) return v end,
  get_managed_singleton = function(n) return SINGLETONS[n] end,
}
FRAME = nil
re = { on_frame = function(f) FRAME = f end, on_draw_ui = function() end }
KEYS = {}
reframework = { is_key_down = function(_, vk) return KEYS[vk] == true end }
imgui = {}
