//! Runs a game's cheat script (Lua, from the catalog) against a [`Mem`].
//!
//! The script returns a table with `setup(m)`, `tick(m, cfg, out)` and optionally `stop(m)`.
//! `m` is the memory API below; `cfg` holds each cheat's value from `cheats.ini`; the script
//! fills `out` (`in_game`, `values`, `counters`, `hooks`, `errors`), which becomes the status file.
//! The Lua state has no `io`, `os`, `package`, `debug` or file/bytecode loading, and every call
//! is cut off if it runs too long, so a script can only touch the game's memory through `m`.

use crate::memory::{self, FakeMem, Mem, Pattern, Restore};
use mlua::{HookTriggers, Lua, LuaSerdeExt, StdLib, Table, Value, Variadic, VmState};
use serde_json::{Map, Value as Json};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// How long one `setup`/`tick` call may run before it's stopped.
const CALL_LIMIT: Duration = Duration::from_millis(500);

struct State {
    mem: Box<dyn Mem>,
    restore: Restore,
    /// Module images already read for pattern scans: (name, base) -> bytes.
    images: BTreeMap<String, (u64, Vec<u8>)>,
}

impl State {
    fn image(&mut self, module: Option<&str>) -> Option<(u64, &[u8])> {
        let key = module.unwrap_or("").to_lowercase();
        if !self.images.contains_key(&key) {
            let (base, size) = self.mem.module(module)?;
            let bytes = self.mem.read_image(base, size);
            self.images.insert(key.clone(), (base, bytes));
        }
        self.images.get(&key).map(|(b, v)| (*b, v.as_slice()))
    }
}

#[derive(Debug, Default, Clone, serde::Serialize)]
pub struct Status {
    pub in_game: bool,
    pub values: Map<String, Json>,
    pub counters: Map<String, Json>,
    pub hooks: Map<String, Json>,
    pub errors: Map<String, Json>,
}

pub struct Runner {
    lua: Lua,
    st: Rc<RefCell<State>>,
    started: Rc<Cell<Instant>>,
    script: Table,
    /// `setup` said why it can't run (e.g. unknown game build), if it did.
    pub unsupported: Option<String>,
}

fn sandbox() -> mlua::Result<Lua> {
    let lua = Lua::new_with(StdLib::TABLE | StdLib::STRING | StdLib::MATH | StdLib::UTF8, mlua::LuaOptions::default())?;
    let g = lua.globals();
    for name in ["dofile", "loadfile", "load", "require", "collectgarbage", "print"] {
        g.set(name, Value::Nil)?;
    }
    Ok(lua)
}

fn api(lua: &Lua, st: &Rc<RefCell<State>>) -> mlua::Result<Table> {
    let m = lua.create_table()?;

    let s = st.clone();
    m.set("base", lua.create_function(move |_, ()| Ok(s.borrow().mem.module(None).map(|(b, _)| b as i64)))?)?;
    let s = st.clone();
    m.set(
        "module",
        lua.create_function(move |_, name: String| {
            let (b, n) = s.borrow().mem.module(Some(&name)).map(|(b, n)| (b as i64, n as i64)).unzip();
            Ok((b, n))
        })?,
    )?;

    // First match of a byte pattern in a module (the exe by default), or nil.
    let s = st.clone();
    m.set(
        "aob",
        lua.create_function(move |_, (pat, module): (String, Option<String>)| {
            let p = Pattern::parse(&pat).map_err(mlua::Error::runtime)?;
            let mut st = s.borrow_mut();
            let Some((base, img)) = st.image(module.as_deref()) else { return Ok(None) };
            Ok(p.find_all(img, 1).first().map(|off| (base + *off as u64) as i64))
        })?,
    )?;
    // Every match (at most `limit`, default 16): for checking a pattern is unique.
    let s = st.clone();
    m.set(
        "aob_all",
        lua.create_function(move |_, (pat, limit, module): (String, Option<usize>, Option<String>)| {
            let p = Pattern::parse(&pat).map_err(mlua::Error::runtime)?;
            let mut st = s.borrow_mut();
            let Some((base, img)) = st.image(module.as_deref()) else { return Ok(Vec::new()) };
            Ok(p.find_all(img, limit.unwrap_or(16)).into_iter().map(|o| (base + o as u64) as i64).collect::<Vec<_>>())
        })?,
    )?;
    let s = st.clone();
    m.set(
        "rip",
        lua.create_function(move |_, (addr, disp_at, len): (i64, i64, i64)| {
            Ok(memory::rip(s.borrow().mem.as_ref(), addr as u64, disp_at as u64, len as u64).map(|a| a as i64))
        })?,
    )?;
    let s = st.clone();
    m.set(
        "chain",
        lua.create_function(move |_, (base, offs): (i64, Variadic<i64>)| {
            Ok(memory::chain(s.borrow().mem.as_ref(), base as u64, &offs).map(|a| a as i64))
        })?,
    )?;

    macro_rules! reader {
        ($name:literal, $t:ty, $to:ty) => {{
            let s = st.clone();
            m.set(
                $name,
                lua.create_function(move |_, addr: i64| {
                    let mut b = [0u8; std::mem::size_of::<$t>()];
                    Ok(s.borrow().mem.read(addr as u64, &mut b).then(|| <$t>::from_le_bytes(b) as $to))
                })?,
            )?;
        }};
    }
    reader!("u8", u8, i64);
    reader!("u16", u16, i64);
    reader!("i32", i32, i64);
    reader!("u32", u32, i64);
    reader!("i64", i64, i64);
    reader!("ptr", u64, i64);
    reader!("f32", f32, f64);
    reader!("f64", f64, f64);

    macro_rules! writer {
        ($name:literal, $t:ty, $from:ty) => {{
            let s = st.clone();
            m.set(
                $name,
                lua.create_function(move |_, (addr, v): (i64, $from)| Ok(s.borrow().mem.write(addr as u64, &(v as $t).to_le_bytes())))?,
            )?;
        }};
    }
    writer!("set_u8", u8, i64);
    writer!("set_u16", u16, i64);
    writer!("set_i32", i32, i64);
    writer!("set_u32", u32, i64);
    writer!("set_i64", i64, i64);
    writer!("set_f32", f32, f64);
    writer!("set_f64", f64, f64);

    // patch(id, addr, "90 90", expect?) -> true | nil, reason. Put back by unpatch(id) or on stop.
    let s = st.clone();
    m.set(
        "patch",
        lua.create_function(move |_, (id, addr, bytes, expect): (String, i64, String, Option<String>)| {
            let bytes = memory::parse_bytes(&bytes).map_err(mlua::Error::runtime)?;
            let expect = expect.map(|e| memory::parse_bytes(&e)).transpose().map_err(mlua::Error::runtime)?;
            let mut guard = s.borrow_mut();
            let State { mem, restore, .. } = &mut *guard;
            Ok(match restore.patch(mem.as_ref(), &id, addr as u64, &bytes, expect.as_deref()) {
                Ok(()) => (Some(true), None),
                Err(e) => (None, Some(e)),
            })
        })?,
    )?;
    let s = st.clone();
    m.set(
        "unpatch",
        lua.create_function(move |_, id: String| {
            let mut guard = s.borrow_mut();
            let State { mem, restore, .. } = &mut *guard;
            Ok(restore.unpatch(mem.as_ref(), &id))
        })?,
    )?;
    // flag(id, addr, mask, on) -> true | nil, reason. Off puts the game's own bit back.
    let s = st.clone();
    m.set(
        "flag",
        lua.create_function(move |_, (id, addr, mask, on): (String, i64, i64, bool)| {
            let mut guard = s.borrow_mut();
            let State { mem, restore, .. } = &mut *guard;
            Ok(match restore.flag(mem.as_ref(), &id, addr as u64, mask as u8, on) {
                Ok(()) => (Some(true), None),
                Err(e) => (None, Some(e)),
            })
        })?,
    )?;
    let s = st.clone();
    m.set("saved", lua.create_function(move |_, id: String| Ok(s.borrow().restore.is_saved(&id)))?)?;
    Ok(m)
}

impl Runner {
    /// Load the script and run its `setup`. A setup that returns `nil, reason` leaves the runner
    /// in place with `unsupported` set, so Hilt can show the reason.
    pub fn new(script: &str, mem: Box<dyn Mem>) -> Result<Runner, String> {
        let e = |e: mlua::Error| e.to_string();
        let lua = sandbox().map_err(e)?;
        let st = Rc::new(RefCell::new(State { mem, restore: Restore::default(), images: BTreeMap::new() }));
        let started = Rc::new(Cell::new(Instant::now()));
        let t = started.clone();
        lua.set_hook(HookTriggers::new().every_nth_instruction(10_000), move |_, _| {
            if t.get().elapsed() > CALL_LIMIT {
                Err(mlua::Error::runtime("the cheat script took too long and was stopped"))
            } else {
                Ok(VmState::Continue)
            }
        })
        .map_err(e)?;
        let m = api(&lua, &st).map_err(e)?;
        lua.globals().set("m", m).map_err(e)?;
        started.set(Instant::now());
        let script: Table = lua.load(script).set_name("cheats.lua").set_mode(mlua::chunk::ChunkMode::Text).eval().map_err(e)?;
        let mut r = Runner { lua, st, started, script, unsupported: None };
        r.unsupported = r.call_setup()?;
        Ok(r)
    }

    fn call_setup(&mut self) -> Result<Option<String>, String> {
        let Ok(f) = self.script.get::<mlua::Function>("setup") else { return Ok(None) };
        let m: Table = self.lua.globals().get("m").map_err(|e| e.to_string())?;
        self.started.set(Instant::now());
        let (ok, why): (Value, Option<String>) = f.call(m).map_err(|e| e.to_string())?;
        Ok(match ok {
            Value::Nil | Value::Boolean(false) => Some(why.unwrap_or_else(|| "this game version isn't supported".into())),
            _ => None,
        })
    }

    /// One pass of the script with the current cheat values.
    pub fn tick(&mut self, cfg: &BTreeMap<String, f64>) -> Status {
        let mut status = Status::default();
        if let Some(why) = &self.unsupported {
            status.errors.insert("setup".into(), Json::String(why.clone()));
            return status;
        }
        let run = || -> mlua::Result<Json> {
            let f: mlua::Function = self.script.get("tick")?;
            let m: Table = self.lua.globals().get("m")?;
            let c = self.lua.create_table()?;
            for (k, v) in cfg {
                c.set(k.as_str(), *v)?;
            }
            let out = self.lua.create_table()?;
            for k in ["values", "counters", "hooks", "errors"] {
                out.set(k, self.lua.create_table()?)?;
            }
            self.started.set(Instant::now());
            f.call::<()>((m, c, out.clone()))?;
            self.lua.from_value(Value::Table(out))
        };
        match run() {
            Ok(Json::Object(o)) => {
                status.in_game = o.get("in_game").and_then(Json::as_bool).unwrap_or(false);
                for (k, dst) in [
                    ("values", &mut status.values),
                    ("counters", &mut status.counters),
                    ("hooks", &mut status.hooks),
                    ("errors", &mut status.errors),
                ] {
                    if let Some(Json::Object(map)) = o.get(k) {
                        *dst = map.clone();
                    }
                }
            }
            Ok(_) => {}
            Err(e) => {
                status.errors.insert("script".into(), Json::String(e.to_string()));
            }
        }
        status
    }

    /// Call the script's `stop`, then put back every patch and switch it made.
    pub fn stop(&mut self) {
        if let Ok(f) = self.script.get::<mlua::Function>("stop")
            && let Ok(m) = self.lua.globals().get::<Table>("m")
        {
            self.started.set(Instant::now());
            let _ = f.call::<()>(m);
        }
        let mut guard = self.st.borrow_mut();
        let State { mem, restore, .. } = &mut *guard;
        restore.restore_all(mem.as_ref());
    }

    pub fn alive(&self) -> bool {
        self.st.borrow().mem.alive()
    }
}

impl Drop for Runner {
    fn drop(&mut self) {
        self.stop();
    }
}

/// A fake game for script tests: one module, given bytes at given addresses.
pub fn fake_game(module: &str, base: u64, image: Vec<u8>, extra: Vec<(u64, Vec<u8>)>) -> Box<dyn Mem> {
    let size = image.len() as u64;
    let mut regions = vec![(base, image)];
    regions.extend(extra);
    Box::new(FakeMem::with(regions).module(module, base, size))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCRIPT: &str = r#"
local C = {
  { id = "god", key = "F1" },
}
local S = {}
return {
  cheats = C,
  setup = function(m)
    local hit = m.aob("48 8B 05 ?? ?? ?? ?? C3")
    if not hit then return nil, "pattern not found" end
    S.root = m.rip(hit, 3, 7)
    S.code = hit + 7
    return true
  end,
  tick = function(m, cfg, out)
    local hp = m.chain(S.root, 0x10)
    out.in_game = hp ~= nil
    if not hp then return end
    if cfg.god == 1 then
      m.set_i32(hp, m.i32(hp + 4))
      assert(m.patch("ret", S.code, "90", "C3"))
    else
      m.unpatch("ret")
    end
    out.values.hp = { m.i32(hp), m.i32(hp + 4) }
    out.counters.ticks = (out.counters.ticks or 0) + 1
  end,
}
"#;

    fn game() -> Box<dyn Mem> {
        // Code at 0x140000000: mov rax,[rip+0xF9] ; ret  -> static at 0x140000100.
        let mut img = vec![0u8; 0x200];
        img[0x10..0x18].copy_from_slice(&[0x48, 0x8B, 0x05, 0xF9, 0x00, 0x00, 0x00, 0xC3]);
        let root = 0x10 + 7 + 0xF9;
        img[root..root + 8].copy_from_slice(&0x20000u64.to_le_bytes());
        let mut player = vec![0u8; 0x20];
        player[0x10..0x14].copy_from_slice(&40i32.to_le_bytes());
        player[0x14..0x18].copy_from_slice(&100i32.to_le_bytes());
        fake_game("game.exe", 0x1_4000_0000, img, vec![(0x20000, player)])
    }

    #[test]
    fn script_runs_freezes_and_restores() {
        let mut r = Runner::new(SCRIPT, game()).unwrap();
        assert!(r.unsupported.is_none());
        let mut cfg = BTreeMap::new();
        cfg.insert("god".to_string(), 0.0);
        let s = r.tick(&cfg);
        assert!(s.in_game, "{s:?}");
        assert_eq!(s.values["hp"], serde_json::json!([40, 100]));
        cfg.insert("god".to_string(), 1.0);
        let s = r.tick(&cfg);
        assert_eq!(s.values["hp"], serde_json::json!([100, 100]), "{s:?}");
        let code = 0x1_4000_0017u64;
        let mut b = [0u8; 1];
        r.st.borrow().mem.read(code, &mut b);
        assert_eq!(b[0], 0x90);
        r.stop();
        r.st.borrow().mem.read(code, &mut b);
        assert_eq!(b[0], 0xC3, "stop puts patches back");
    }

    #[test]
    fn unsupported_build_and_errors_are_reported() {
        let s = SCRIPT.replace("48 8B 05", "48 8B 0D");
        let mut r = Runner::new(&s, game()).unwrap();
        assert_eq!(r.unsupported.as_deref(), Some("pattern not found"));
        assert!(r.tick(&BTreeMap::new()).errors.contains_key("setup"));

        let bad = SCRIPT.replace("out.values.hp", "out.values.hp = nil + 1; out.values.x");
        let mut r = Runner::new(&bad, game()).unwrap();
        assert!(r.tick(&BTreeMap::new()).errors["script"].as_str().unwrap().contains("arithmetic"));
    }

    #[test]
    fn sandbox_blocks_files_and_endless_loops() {
        for s in ["return io.open('x')", "return os.time()", "return dofile('x')", "return load('return 1')()", "return require('x')"] {
            assert!(Runner::new(s, game()).is_err(), "{s} should fail");
        }
        let looping = "return { tick = function() while true do end end }";
        let mut r = Runner::new(looping, game()).unwrap();
        let t = Instant::now();
        let s = r.tick(&BTreeMap::new());
        assert!(s.errors["script"].as_str().unwrap().contains("too long"));
        assert!(t.elapsed() < Duration::from_secs(3));
    }
}
