-- Hilt cheats for Sekiro: Shadows Die Twice. Run by Hilt's memory engine (no files in the game).
-- Everything is found by byte patterns in sekiro.exe, so a different build either still works
-- or reports which pattern is missing instead of writing to the wrong place.
-- The switches are the game's own debug flags; Hilt only sets them and puts them back.

local C = {
  { id = "no_death", key = "F1" },
  { id = "one_hit", key = "F2" },
  { id = "posture_break", key = "F3" },
  { id = "inf_items", key = "F4" },
  { id = "inf_emblems", key = "F5" },
  { id = "inf_revive", key = "F6" },
  { id = "stealth", key = "F7" },
  { id = "freeze_enemies", key = "F8" },
  { id = "game_speed", key = "F9" },
  { id = "player_speed", key = "F10" },
}

-- Debug flag bytes, as offsets from the first one the pattern below finds ("no goods consume").
local FLAGS = {
  no_death = { -3 },
  one_hit = { -2 },
  posture_break = { -1 },
  inf_items = { 0 },
  inf_emblems = { 1 },
  inf_revive = { 2 },
  stealth = { 6, 7 },
  freeze_enemies = { 13 },
}

local S = {}

local function near(a, b) return a and b and math.abs(a - b) < 0.001 end

return {
  cheats = C,

  setup = function(m)
    -- cmp byte [flag], 0 / jne / xor al,al / add rsp,20: the checks of the debug switches.
    local hits = m.aob_all("80 3D ?? ?? ?? ?? 00 75 08 32 C0 48 83 C4 20", 8)
    if #hits < 2 then return nil, "debug switch pattern not found (unknown Sekiro version)" end
    local f1, f2 = m.rip(hits[1], 2, 7), m.rip(hits[2], 2, 7)
    if not f1 or f2 ~= f1 + 1 then return nil, "debug switches not where expected (unknown Sekiro version)" end
    S.flags = f1

    -- mov rbx, [WorldChrMan]: the character manager (holds the player).
    local w = m.aob("48 8B 1D ?? ?? ?? ?? 48 85 DB 74 ?? 8B ?? 81 FA")
    if not w then return nil, "character manager pattern not found (unknown Sekiro version)" end
    S.wcm = m.rip(w, 3, 7)

    -- mov rax, [clock]; movss xmm1, [rax+off]: the global time scale.
    local t = m.aob("48 8B 05 ?? ?? ?? ?? F3 0F 10 88 ?? ?? ?? ?? F3 0F")
    if t then
      S.clock = m.rip(t, 3, 7)
      S.speed_off = m.i32(t + 11)
    end
    return true
  end,

  tick = function(m, cfg, out)
    local player = m.chain(S.wcm, 0x88)
    out.in_game = player ~= nil and player ~= 0

    for id, offs in pairs(FLAGS) do
      local on = (cfg[id] or 0) >= 0.5
      for i, off in ipairs(offs) do
        local ok, err = m.flag(id .. i, S.flags + off, 1, on)
        if not ok then out.errors[id] = err end
      end
    end

    -- Game speed: only replace the normal speed (or our own), so pauses and the game's own
    -- slow-motion moments still play out.
    if S.clock then
      local a = m.chain(S.clock, S.speed_off)
      local want = cfg.game_speed or 1
      if a then
        local cur = m.f32(a)
        if not near(want, 1) then
          if cur and cur > 0.01 and (near(cur, 1) or near(cur, S.speed_set)) then
            m.set_f32(a, want)
            S.speed_set = want
          end
        elseif S.speed_set then
          if near(cur, S.speed_set) then m.set_f32(a, 1) end
          S.speed_set = nil
        end
        out.values.speed = math.floor((m.f32(a) or 1) * 100 + 0.5) / 100
      end
      out.hooks.game_speed = a and "ok" or "game clock not found"
    end

    -- Player speed: the game resets it on loads, so it is written every pass while set.
    local ps = out.in_game and m.chain(S.wcm, 0x88, 0x1FF8, 0x28, 0xD00) or nil
    local want = cfg.player_speed or 1
    if ps then
      if not near(want, 1) then
        m.set_f32(ps, want)
        S.player_set = true
      elseif S.player_set then
        m.set_f32(ps, 1)
        S.player_set = nil
      end
      out.values.player_speed = math.floor((m.f32(ps) or 1) * 100 + 0.5) / 100
    end
  end,

  stop = function(m)
    if S.clock and S.speed_set then
      local a = m.chain(S.clock, S.speed_off)
      if a and near(m.f32(a), S.speed_set) then m.set_f32(a, 1) end
    end
    if S.player_set then
      local ps = m.chain(S.wcm, 0x88, 0x1FF8, 0x28, 0xD00)
      if ps then m.set_f32(ps, 1) end
    end
  end,
}
