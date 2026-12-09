//! Built-in controller mapper (what x360ce does, inside Hilt).
//!
//! Real pads are read through the winmm joystick API, run through a saved per-pad profile, and sent to a
//! virtual Xbox 360 pad on the ViGEmBus driver. The virtual pad stays plugged in while the real pad is
//! unplugged (it just reads neutral), so a game never loses its controller. When the real pad comes back
//! it is matched by USB vendor+product id and its saved profile applies again, with no click needed.
//!
//! Joystick ids change on every replug, so ids are never stored; the key is `vvvv:pppp` (hex), with `#2`,
//! `#3` for further identical pads.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

/// True while the mapper has at least one virtual pad up, so Hilt's own menu navigation ignores the real
/// generic pad (the virtual pad already carries the same presses).
pub static OWNS_PADS: AtomicBool = AtomicBool::new(false);
/// Mirror of Store.enabled so the input loop never waits on the store lock (saves hit the disk).
pub static ENABLED: AtomicBool = AtomicBool::new(true);
/// Bumped after every profile save or reset; the input loop re-reads its cached profile when this changes.
pub static PROFILE_GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

// ---------------------------------------------------------------- profile model

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum Part {
    /// The whole axis, -1..1 (sticks, or a trigger that rests at -1).
    Full,
    /// Only the positive half (0..1).
    Pos,
    /// Only the negative half, flipped to 0..1.
    Neg,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Source {
    None,
    Button { n: u8 },
    /// 0 up, 1 right, 2 down, 3 left.
    Pov { dir: u8 },
    Axis { n: u8, part: Part },
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
#[serde(default)]
pub struct StickCfg {
    pub deadzone: f32,
    pub anti_deadzone: f32,
    pub gain: f32,
    pub invert_x: bool,
    pub invert_y: bool,
}

impl Default for StickCfg {
    fn default() -> Self {
        Self { deadzone: 0.02, anti_deadzone: 0.25, gain: 1.0, invert_x: false, invert_y: false }
    }
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Profile {
    pub map: BTreeMap<String, Source>,
    pub left: StickCfg,
    pub right: StickCfg,
    pub lt_deadzone: f32,
    pub rt_deadzone: f32,
}

pub const BUTTON_BITS: [(&str, u16); 15] = [
    ("a", 0x1000), ("b", 0x2000), ("x", 0x4000), ("y", 0x8000), ("lb", 0x0100), ("rb", 0x0200),
    ("back", 0x0020), ("start", 0x0010), ("ls", 0x0040), ("rs", 0x0080),
    ("up", 0x0001), ("down", 0x0002), ("left", 0x0004), ("right", 0x0008), ("guide", 0x0400),
];
pub const ANALOG: [&str; 6] = ["lt", "rt", "lsx", "lsy", "rsx", "rsy"];

fn known_control(name: &str) -> bool {
    BUTTON_BITS.iter().any(|(n, _)| *n == name) || ANALOG.contains(&name)
}

impl Default for Profile {
    /// Layout of the generic "USB Joystick" pads Hilt already supports: button numbers are 0-based here
    /// (the pad's "button 3" is n = 2), D-pad on the POV hat, left stick X/Y, right stick Z/R, L2/R2 as buttons.
    fn default() -> Self {
        use Source::*;
        let mut map = BTreeMap::new();
        let mut set = |k: &str, s: Source| {
            map.insert(k.to_string(), s);
        };
        set("a", Button { n: 2 });
        set("b", Button { n: 1 });
        set("x", Button { n: 3 });
        set("y", Button { n: 0 });
        set("lb", Button { n: 4 });
        set("rb", Button { n: 5 });
        set("lt", Button { n: 6 });
        set("rt", Button { n: 7 });
        set("back", Button { n: 8 });
        set("start", Button { n: 9 });
        set("ls", Button { n: 10 });
        set("rs", Button { n: 11 });
        set("up", Pov { dir: 0 });
        set("right", Pov { dir: 1 });
        set("down", Pov { dir: 2 });
        set("left", Pov { dir: 3 });
        set("guide", None);
        set("lsx", Axis { n: 0, part: Part::Full });
        set("lsy", Axis { n: 1, part: Part::Full });
        set("rsx", Axis { n: 2, part: Part::Full });
        set("rsy", Axis { n: 3, part: Part::Full });
        Self { map, left: StickCfg::default(), right: StickCfg::default(), lt_deadzone: 0.03, rt_deadzone: 0.03 }
    }
}

impl Profile {
    /// Clamps every number into range and drops anything the engine would index out of bounds with.
    pub fn sanitize(&mut self) {
        self.map.retain(|k, _| known_control(k));
        for s in self.map.values_mut() {
            *s = match *s {
                Source::Button { n } if n < 32 => *s,
                Source::Pov { dir } if dir < 4 => *s,
                Source::Axis { n, .. } if n < 6 => *s,
                _ => Source::None,
            };
        }
        let fix = |c: &mut StickCfg| {
            let f = |v: f32, lo: f32, hi: f32| if v.is_finite() { v.clamp(lo, hi) } else { lo };
            c.deadzone = f(c.deadzone, 0.0, 0.9);
            c.anti_deadzone = f(c.anti_deadzone, 0.0, 0.9);
            c.gain = f(c.gain, 0.25, 4.0);
        };
        fix(&mut self.left);
        fix(&mut self.right);
        let t = |v: f32| if v.is_finite() { v.clamp(0.0, 0.9) } else { 0.0 };
        self.lt_deadzone = t(self.lt_deadzone);
        self.rt_deadzone = t(self.rt_deadzone);
    }
}

// ---------------------------------------------------------------- input -> output (pure, tested)

/// One reading of a real pad. Axes are -1..1 (absent axes are 0), `pov` is a mask: 1 up, 2 right, 4 down, 8 left.
#[derive(Serialize, Clone, Copy, PartialEq, Debug, Default)]
pub struct Raw {
    pub axes: [f32; 6],
    pub buttons: u32,
    pub pov: u8,
}

/// What the virtual Xbox pad is told.
#[derive(Serialize, Clone, Copy, PartialEq, Debug, Default)]
pub struct Out {
    pub buttons: u16,
    pub lt: u8,
    pub rt: u8,
    pub lx: i16,
    pub ly: i16,
    pub rx: i16,
    pub ry: i16,
}

fn unit(s: &Source, raw: &Raw) -> f32 {
    match *s {
        Source::None => 0.0,
        Source::Button { n } => ((n < 32 && (raw.buttons >> n) & 1 == 1) as u8) as f32,
        Source::Pov { dir } => ((dir < 4 && raw.pov & (1 << dir) != 0) as u8) as f32,
        Source::Axis { n, part } => {
            let v = raw.axes.get(n as usize).copied().unwrap_or(0.0);
            match part {
                Part::Full => (v + 1.0) / 2.0,
                Part::Pos => v.max(0.0),
                Part::Neg => (-v).max(0.0),
            }
        }
    }
}

fn signed(s: &Source, raw: &Raw) -> f32 {
    match *s {
        Source::Axis { n, part } => {
            let v = raw.axes.get(n as usize).copied().unwrap_or(0.0);
            match part {
                Part::Full => v,
                Part::Pos => v.max(0.0),
                Part::Neg => -(-v).max(0.0),
            }
        }
        ref other => unit(other, raw),
    }
}

fn to_i16(v: f32) -> i16 {
    (v.clamp(-1.0, 1.0) * 32767.0).round() as i16
}

/// Map a raw winmm position onto -1..1 using the range the driver reports for that axis.
pub fn norm_axis(v: u32, min: u32, max: u32) -> f32 {
    let span = max.saturating_sub(min).max(1) as f32;
    ((v.saturating_sub(min) as f32 / span) * 2.0 - 1.0).clamp(-1.0, 1.0)
}

/// Re-centre one axis on where it rested, keeping both ends of the travel reachable.
pub fn recentre(v: f32, c: f32) -> f32 {
    if c == 0.0 {
        return v;
    }
    let out = if v >= c { (v - c) / (1.0 - c).max(0.05) } else { (v - c) / (1.0 + c).max(0.05) };
    out.clamp(-1.0, 1.0)
}

/// Where the axes sit when a pad is first read. An axis far from the middle (a trigger resting at -1, or a stick held over) keeps its raw centre.
pub fn rest_centre(axes: &[f32; 6]) -> [f32; 6] {
    let mut c = [0.0f32; 6];
    for k in 0..6 {
        if axes[k].abs() < 0.35 {
            c[k] = axes[k];
        }
    }
    c
}
/// Radial dead zone, then the anti dead zone lifts the smallest output above a game's own dead zone.
fn stick_xy(x: f32, y: f32, c: &StickCfg) -> (f32, f32) {
    let mag = (x * x + y * y).sqrt();
    if mag <= c.deadzone || mag == 0.0 {
        return (0.0, 0.0);
    }
    let scaled = ((mag - c.deadzone) / (1.0 - c.deadzone)).clamp(0.0, 1.0);
    let lifted = c.anti_deadzone + scaled * (1.0 - c.anti_deadzone);
    let out = (lifted * c.gain).clamp(0.0, 1.0);
    ((x / mag * out).clamp(-1.0, 1.0), (y / mag * out).clamp(-1.0, 1.0))
}

fn trigger(s: Option<&Source>, raw: &Raw, dz: f32) -> u8 {
    let v = s.map(|s| unit(s, raw)).unwrap_or(0.0);
    if v <= dz {
        return 0;
    }
    (((v - dz) / (1.0 - dz)).clamp(0.0, 1.0) * 255.0).round() as u8
}

pub fn apply(p: &Profile, raw: &Raw) -> Out {
    let mut buttons = 0u16;
    for (name, bit) in BUTTON_BITS {
        if let Some(s) = p.map.get(name) {
            if unit(s, raw) > 0.5 {
                buttons |= bit;
            }
        }
    }
    let axis = |k: &str| p.map.get(k).map(|s| signed(s, raw)).unwrap_or(0.0);
    // Windows reports stick-up as a low Y value, XInput wants up to be positive.
    let (lx, ly) = stick_xy(axis("lsx"), axis("lsy"), &p.left);
    let (rx, ry) = stick_xy(axis("rsx"), axis("rsy"), &p.right);
    let fx = |v: f32, inv: bool| if inv { -v } else { v };
    Out {
        buttons,
        lt: trigger(p.map.get("lt"), raw, p.lt_deadzone),
        rt: trigger(p.map.get("rt"), raw, p.rt_deadzone),
        lx: to_i16(fx(lx, p.left.invert_x)),
        ly: to_i16(fx(-ly, p.left.invert_y)),
        rx: to_i16(fx(rx, p.right.invert_x)),
        ry: to_i16(fx(-ry, p.right.invert_y)),
    }
}

// ---------------------------------------------------------------- learn mode

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum Want {
    Button,
    Trigger,
    Stick,
}

/// What the user just did on the real pad compared with how it rested when learning started.
pub fn detect(base: &Raw, now: &Raw, want: Want) -> Option<Source> {
    if want != Want::Stick {
        let fresh = now.buttons & !base.buttons;
        if fresh != 0 {
            return Some(Source::Button { n: fresh.trailing_zeros() as u8 });
        }
        if want == Want::Button {
            let dirs = now.pov & !base.pov;
            if dirs != 0 {
                return Some(Source::Pov { dir: dirs.trailing_zeros() as u8 });
            }
        }
    }
    for i in 0..6 {
        let d = now.axes[i] - base.axes[i];
        if d.abs() < 0.6 {
            continue;
        }
        let part = match want {
            Want::Stick => Part::Full,
            // A trigger that rests at -1 sweeps the whole axis.
            Want::Trigger if base.axes[i] < -0.9 && d > 0.0 => Part::Full,
            _ if d > 0.0 => Part::Pos,
            _ => Part::Neg,
        };
        return Some(Source::Axis { n: i as u8, part });
    }
    None
}

// ---------------------------------------------------------------- profile store

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct PadEntry {
    pub name: String,
    pub profile: Profile,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Store {
    pub version: u32,
    pub enabled: bool,
    pub pads: BTreeMap<String, PadEntry>,
    /// Pads (by VID:PID) the user wants hidden from games while the mapper is on.
    pub hide: std::collections::BTreeSet<String>,
}

impl Default for Store {
    fn default() -> Self {
        Self { version: 1, enabled: true, pads: BTreeMap::new(), hide: Default::default() }
    }
}

fn data_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    base.join("dev.nilansh.hilt").join("mapper")
}

fn store_path() -> PathBuf {
    data_dir().join("profiles.json")
}

impl Store {
    /// A missing file is a fresh start; an unreadable one is set aside as `.bad` so it is never lost or crashes startup.
    pub fn load_from(path: &std::path::Path) -> Store {
        let Ok(text) = std::fs::read_to_string(path) else { return Store::default() };
        match serde_json::from_str::<Store>(&text) {
            Ok(mut s) => {
                for e in s.pads.values_mut() {
                    e.profile.sanitize();
                }
                s
            }
            Err(_) => {
                let _ = std::fs::rename(path, path.with_extension("json.bad"));
                Store::default()
            }
        }
    }

    /// Writes next to the file and renames over it, so a crash mid-write cannot leave half a file.
    pub fn save_to(&self, path: &std::path::Path) -> Result<(), String> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("Could not create {}: {e}", dir.display()))?;
        }
        let tmp = path.with_extension("json.tmp");
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(&tmp, text).map_err(|e| format!("Could not save mapping: {e}"))?;
        std::fs::rename(&tmp, path).map_err(|e| format!("Could not save mapping: {e}"))
    }
}

// ---------------------------------------------------------------- shared state and commands

#[derive(Serialize, Clone, Default, PartialEq, Debug)]
pub struct LivePad {
    pub key: String,
    pub name: String,
    pub connected: bool,
    pub raw: Raw,
    pub out: Out,
    /// Which Xbox slot (1-4) the virtual pad took, when it is up.
    pub slot: Option<u32>,
    /// How many times this pad came back while Hilt was running.
    pub reconnects: u32,
}

struct Learn {
    key: String,
    want: Want,
    base: Option<Raw>,
    result: Option<Source>,
    started: std::time::Instant,
}

pub struct Shared {
    store: Mutex<Store>,
    learn: Mutex<Option<Learn>>,
    live: Mutex<Vec<LivePad>>,
    vigem_ok: AtomicBool,
}

fn shared() -> &'static Arc<Shared> {
    static S: OnceLock<Arc<Shared>> = OnceLock::new();
    S.get_or_init(|| {
        Arc::new(Shared {
            store: Mutex::new(Store::load_from(&store_path())),
            learn: Mutex::new(None),
            live: Mutex::new(Vec::new()),
            vigem_ok: AtomicBool::new(false),
        })
    })
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Serialize)]
pub struct PadView {
    pub key: String,
    pub name: String,
    pub connected: bool,
    pub saved: bool,
    pub hide: bool,
    pub profile: Profile,
}

#[derive(Serialize)]
pub struct MapperView {
    pub enabled: bool,
    pub vigem_ok: bool,
    pub pads: Vec<PadView>,
}

#[tauri::command]
pub fn mapper_get() -> MapperView {
    let sh = shared();
    let store = lock(&sh.store);
    let live = lock(&sh.live);
    let mut pads: Vec<PadView> = Vec::new();
    for l in live.iter() {
        let saved = store.pads.get(&l.key);
        pads.push(PadView {
            key: l.key.clone(),
            name: l.name.clone(),
            connected: l.connected,
            saved: saved.is_some(),
            hide: store.hide.contains(&l.key),
            profile: saved.map(|e| e.profile.clone()).unwrap_or_default(),
        });
    }
    for (key, e) in &store.pads {
        if !pads.iter().any(|p| &p.key == key) {
            pads.push(PadView { key: key.clone(), name: e.name.clone(), connected: false, saved: true, hide: store.hide.contains(key), profile: e.profile.clone() });
        }
    }
    MapperView { enabled: store.enabled, vigem_ok: sh.vigem_ok.load(Ordering::Relaxed), pads }
}

#[tauri::command]
pub fn mapper_live() -> Vec<LivePad> {
    lock(&shared().live).clone()
}

#[tauri::command]
pub fn mapper_save(key: String, name: String, mut profile: Profile) -> Result<(), String> {
    profile.sanitize();
    let sh = shared();
    let mut store = lock(&sh.store);
    store.pads.insert(key, PadEntry { name, profile });
    let r = store.save_to(&store_path());
    drop(store);
    PROFILE_GEN.fetch_add(1, Ordering::Release);
    r
}

#[tauri::command]
pub fn mapper_reset(key: String) -> Result<Profile, String> {
    let sh = shared();
    let mut store = lock(&sh.store);
    store.pads.remove(&key);
    let r = store.save_to(&store_path());
    drop(store);
    PROFILE_GEN.fetch_add(1, Ordering::Release);
    r?;
    Ok(Profile::default())
}

#[tauri::command]
pub fn mapper_set_enabled(on: bool) -> Result<(), String> {
    let sh = shared();
    let mut store = lock(&sh.store);
    store.enabled = on;
    ENABLED.store(on, Ordering::Relaxed);
    let r = store.save_to(&store_path());
    drop(store);
    // Pads hidden from games are shown again while the mapper is off, and hidden again when it comes back on.
    crate::hidhide::sync();
    r
}

pub fn mapper_enabled() -> bool {
    lock(&shared().store).enabled
}

/// The pads the user chose to hide from games.
pub fn hide_keys() -> Vec<String> {
    lock(&shared().store).hide.iter().cloned().collect()
}

pub fn set_hide_flag(key: &str, on: bool) -> Result<(), String> {
    let mut store = lock(&shared().store);
    if on {
        store.hide.insert(key.to_string());
    } else {
    store.hide.remove(key);
    }
    store.save_to(&store_path())
}

#[tauri::command]
pub fn mapper_learn_start(key: String, want: Want) {
    *lock(&shared().learn) = Some(Learn { key, want, base: None, result: None, started: std::time::Instant::now() });
}

#[tauri::command]
pub fn mapper_learn_cancel() {
    *lock(&shared().learn) = None;
}

#[derive(Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum LearnPoll {
    Idle,
    Waiting,
    Timeout,
    Done { source: Source },
}

/// Polled by the page while it waits for the user to press something on the real pad.
#[tauri::command]
pub fn mapper_learn_poll() -> LearnPoll {
    let mut g = lock(&shared().learn);
    let Some(l) = g.as_ref() else { return LearnPoll::Idle };
    if let Some(source) = l.result {
        *g = None;
        return LearnPoll::Done { source };
    }
    if l.started.elapsed() > std::time::Duration::from_secs(10) {
        *g = None;
        return LearnPoll::Timeout;
    }
    LearnPoll::Waiting
}

/// Feeds one reading to learn mode for the pad it is waiting on.
fn learn_feed(key: &str, raw: &Raw) {
    let mut g = lock(&shared().learn);
    let Some(l) = g.as_mut() else { return };
    if l.key != key || l.result.is_some() {
        return;
    }
    match l.base {
        None => l.base = Some(*raw),
        Some(base) => l.result = detect(&base, raw, l.want),
    }
}

// ---------------------------------------------------------------- engine (Windows)

#[cfg(windows)]
mod engine {
    use super::*;
    use std::time::{Duration, Instant};
    use tauri::Emitter;
    use windows_sys::Win32::Media::timeBeginPeriod;
    use windows_sys::Win32::System::Threading::{
        CreateWaitableTimerExW, GetCurrentProcess, GetCurrentThread, ProcessPowerThrottling, SetProcessInformation,
        SetThreadPriority, SetWaitableTimer, WaitForSingleObject, PROCESS_POWER_THROTTLING_STATE,
        THREAD_PRIORITY_HIGHEST,
    };

    /// Raw HID reading, the way a game or x360ce sees the pad. The old joystick API (winmm) only refreshes about every 15 ms,
    /// skips changes in between and can go stale while another program holds the pad. A HID report arrives the moment the pad sends it.
    mod hid {
        use super::{lock, norm_axis, Raw};
        use std::collections::{HashMap, HashSet};
        use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
        use std::sync::{Arc, Mutex};
        use std::time::Duration;
        use windows_sys::core::GUID;
        use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
            SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInterfaces, SetupDiGetClassDevsW,
            SetupDiGetDeviceInterfaceDetailW, DIGCF_DEVICEINTERFACE, DIGCF_PRESENT, SP_DEVICE_INTERFACE_DATA,
        };
        use windows_sys::Win32::Devices::HumanInterfaceDevice::{
            HidD_FreePreparsedData, HidD_GetAttributes, HidD_GetHidGuid, HidD_GetPreparsedData, HidD_GetProductString,
            HidP_GetCaps, HidP_GetUsageValue, HidP_GetUsages, HidP_GetValueCaps, HidP_Input, HIDD_ATTRIBUTES,
            HIDP_CAPS, HIDP_STATUS_SUCCESS, HIDP_VALUE_CAPS,
        };
        use windows_sys::Win32::Foundation::{CloseHandle, GENERIC_READ, INVALID_HANDLE_VALUE};
        use windows_sys::Win32::Storage::FileSystem::{CreateFileW, ReadFile, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING};

        pub struct HidPad {
            pub vid: u16,
            pub pid: u16,
            pub name: String,
            pub state: Mutex<Raw>,
            pub alive: AtomicBool,
            pub reports: AtomicU64,
            pub last: Mutex<[u8; 16]>,
        }

        #[derive(Clone, Copy)]
        struct Item {
            slot: usize, // 0..5 axes in the order X Y Z Rz Rx Ry, 6 = hat
            page: u16,
            usage: u16,
            link: u16,
            lo: i32,
            hi: i32,
            bits: u32,
        }

        fn wide(s: &str) -> Vec<u16> {
            s.encode_utf16().chain(std::iter::once(0)).collect()
        }

        /// Paths of every HID interface that is plugged in.
        fn paths() -> Vec<String> {
            let mut out = Vec::new();
            unsafe {
                let mut guid: GUID = std::mem::zeroed();
                HidD_GetHidGuid(&mut guid);
                let set = SetupDiGetClassDevsW(&guid, std::ptr::null(), std::ptr::null_mut(), DIGCF_PRESENT | DIGCF_DEVICEINTERFACE);
                if set as isize == -1 {
                    return out;
                }
                let mut idx = 0u32;
                loop {
                    let mut data: SP_DEVICE_INTERFACE_DATA = std::mem::zeroed();
                    data.cbSize = std::mem::size_of::<SP_DEVICE_INTERFACE_DATA>() as u32;
                    if SetupDiEnumDeviceInterfaces(set, std::ptr::null(), &guid, idx, &mut data) == 0 {
                        break;
                    }
                    idx += 1;
                    let mut need = 0u32;
                    SetupDiGetDeviceInterfaceDetailW(set, &data, std::ptr::null_mut(), 0, &mut need, std::ptr::null_mut());
                    if need < 8 {
                        continue;
                    }
                    let mut buf = vec![0u32; (need as usize + 3) / 4];
                    buf[0] = 8; // cbSize of the fixed part on 64-bit
                    let p = buf.as_mut_ptr() as *mut _;
                    if SetupDiGetDeviceInterfaceDetailW(set, &data, p, need, std::ptr::null_mut(), std::ptr::null_mut()) == 0 {
                        continue;
                    }
                    let path_ptr = (buf.as_ptr() as *const u8).add(4) as *const u16;
                    let mut len = 0;
                    while *path_ptr.add(len) != 0 {
                        len += 1;
                    }
                    out.push(String::from_utf16_lossy(std::slice::from_raw_parts(path_ptr, len)));
                }
                SetupDiDestroyDeviceInfoList(set);
            }
            out.sort();
            out
        }

        fn axis_slot(usage: u16) -> Option<usize> {
            match usage {
                0x30 => Some(0),
                0x31 => Some(1),
                0x32 => Some(2),
                0x35 => Some(3),
                0x33 => Some(4),
                0x34 => Some(5),
                0x39 => Some(6),
                _ => None,
            }
        }

        /// Opens one HID interface and, if it is a joystick or gamepad, starts its reader thread.
        fn open(path: &str) -> Option<Arc<HidPad>> {
            unsafe {
                let w = wide(path);
                let h = CreateFileW(w.as_ptr(), GENERIC_READ, FILE_SHARE_READ | FILE_SHARE_WRITE, std::ptr::null(), OPEN_EXISTING, 0, std::ptr::null_mut());
                if h as isize == INVALID_HANDLE_VALUE as isize {
                    return None;
                }
                let mut attr: HIDD_ATTRIBUTES = std::mem::zeroed();
                attr.Size = std::mem::size_of::<HIDD_ATTRIBUTES>() as u32;
                let mut pre = 0;
                if HidD_GetAttributes(h, &mut attr) == 0 || HidD_GetPreparsedData(h, &mut pre) == 0 {
                    CloseHandle(h);
                    return None;
                }
                let mut caps: HIDP_CAPS = std::mem::zeroed();
                let usable = HidP_GetCaps(pre, &mut caps) == HIDP_STATUS_SUCCESS
                    && caps.UsagePage == 1
                    && (caps.Usage == 4 || caps.Usage == 5)
                    && caps.InputReportByteLength > 1
                    // Real and virtual Xbox pads already speak XInput; reading our own virtual pad back would loop.
                    && attr.VendorID != 0x045E;
                if !usable {
                    HidD_FreePreparsedData(pre);
                    CloseHandle(h);
                    return None;
                }
                // What the report holds.
                let mut n = caps.NumberInputValueCaps;
                let mut vc: Vec<HIDP_VALUE_CAPS> = vec![std::mem::zeroed(); n as usize];
                if n > 0 && HidP_GetValueCaps(HidP_Input, vc.as_mut_ptr(), &mut n, pre) != HIDP_STATUS_SUCCESS {
                    n = 0;
                }
                let mut items: Vec<Item> = Vec::new();
                let mut taken = [false; 7];
                for c in vc.iter().take(n as usize) {
                    if c.UsagePage != 1 {
                        continue;
                    }
                    let (lo_u, hi_u) = if c.IsRange != 0 { (c.Anonymous.Range.UsageMin, c.Anonymous.Range.UsageMax) } else { (c.Anonymous.NotRange.Usage, c.Anonymous.NotRange.Usage) };
                    for u in lo_u..=hi_u {
                        if let Some(slot) = axis_slot(u) {
                            if !taken[slot] {
                                taken[slot] = true;
                                items.push(Item { slot, page: c.UsagePage, usage: u, link: c.LinkCollection, lo: c.LogicalMin, hi: c.LogicalMax, bits: c.BitSize as u32 });
                            }
                        }
                    }
                }
                let mut prod = [0u16; 128];
                let name = if HidD_GetProductString(h, prod.as_mut_ptr() as *mut _, 256) != 0 {
                    let end = prod.iter().position(|&c| c == 0).unwrap_or(prod.len());
                    String::from_utf16_lossy(&prod[..end])
                } else {
                    String::new()
                };
                let pad = Arc::new(HidPad {
                    vid: attr.VendorID,
                    pid: attr.ProductID,
                    name,
                    state: Mutex::new(Raw::default()),
                    alive: AtomicBool::new(true),
                    reports: AtomicU64::new(0),
                    last: Mutex::new([0u8; 16]),
                });
                let (hp, pp, len) = (h as usize, pre as usize, caps.InputReportByteLength as usize);
                let p2 = Arc::clone(&pad);
                let spawned = std::thread::Builder::new().name("pad-hid".into()).spawn(move || reader(p2, hp, pp, len, items));
                if spawned.is_err() {
                    pad.alive.store(false, Ordering::Relaxed);
                    return None;
                }
                Some(pad)
            }
        }

        fn reader(pad: Arc<HidPad>, hp: usize, pp: usize, len: usize, items: Vec<Item>) {
            unsafe {
                let h = hp as _;
                let pre = pp as _;
                let mut buf = vec![0u8; len];
                let mut fails = 0;
                loop {
                    let mut got = 0u32;
                    // Blocks until the pad sends its next report, which is the moment the input changed.
                    if ReadFile(h, buf.as_mut_ptr() as _, len as u32, &mut got, std::ptr::null_mut()) == 0 || got == 0 {
                        fails += 1;
                        if fails > 3 {
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(20));
                        continue;
                    }
                    fails = 0;
                    let mut raw = Raw::default();
                    for it in &items {
                        let mut v = 0u32;
                        if HidP_GetUsageValue(HidP_Input, it.page, it.link, it.usage, &mut v, pre, buf.as_mut_ptr() as _, len as u32) != HIDP_STATUS_SUCCESS {
                            continue;
                        }
                        let val = if it.lo < 0 && it.bits > 0 && it.bits < 32 {
                            (((v << (32 - it.bits)) as i32) >> (32 - it.bits)) as i64
                        } else {
                            v as i64
                        };
                        if it.slot < 6 {
                            let span = (it.hi as i64 - it.lo as i64).max(1);
                            raw.axes[it.slot] = norm_axis((val - it.lo as i64).clamp(0, span) as u32, 0, span as u32);
                        } else if val >= it.lo as i64 && val <= it.hi as i64 {
                            // Hat: positions run clockwise from up; anything outside the range is "released".
                            let steps = (it.hi as i64 - it.lo as i64 + 1).max(1);
                            let deg = ((val - it.lo as i64) * 360 / steps) as u32;
                            if deg >= 315 || deg <= 45 {
                                raw.pov |= 1;
                            }
                            if (45..=135).contains(&deg) {
                                raw.pov |= 2;
                            }
                            if (135..=225).contains(&deg) {
                                raw.pov |= 4;
                            }
                            if (225..=315).contains(&deg) {
                                raw.pov |= 8;
                            }
                        }
                    }
                    let mut list = [0u16; 64];
                    let mut count = list.len() as u32;
                    if HidP_GetUsages(HidP_Input, 9, 0, list.as_mut_ptr(), &mut count, pre, buf.as_mut_ptr() as _, len as u32) == HIDP_STATUS_SUCCESS {
                        for &u in list.iter().take(count as usize) {
                            if (1..=32).contains(&u) {
                                raw.buttons |= 1u32 << (u - 1);
                            }
                        }
                    }
                    {
                        let mut l = lock(&pad.last);
                        let k = (got as usize).min(16).min(buf.len());
                        l[..k].copy_from_slice(&buf[..k]);
                    }
                    *lock(&pad.state) = raw;
                    pad.reports.fetch_add(1, Ordering::Relaxed);
                }
                pad.alive.store(false, Ordering::Relaxed);
                HidD_FreePreparsedData(pre);
                CloseHandle(h);
            }
        }

        /// Keeps the set of attached pads current. Only new interfaces are opened, so a scan costs next to nothing.
        pub struct Scanner {
            known: HashMap<String, Arc<HidPad>>,
            rejected: HashSet<String>,
        }

        impl Scanner {
            pub fn new() -> Self {
                Scanner { known: HashMap::new(), rejected: HashSet::new() }
            }

            pub fn scan(&mut self) -> Vec<Arc<HidPad>> {
                let now = paths();
                self.known.retain(|p, pad| pad.alive.load(Ordering::Relaxed) && now.contains(p));
                self.rejected.retain(|p| now.contains(p));
                for p in &now {
                    if self.known.contains_key(p) || self.rejected.contains(p) {
                        continue;
                    }
                    match open(p) {
                        Some(pad) => {
                            self.known.insert(p.clone(), pad);
                        }
                        None => {
                            self.rejected.insert(p.clone());
                        }
                    }
                }
                now.iter().filter_map(|p| self.known.get(p).cloned()).collect()
            }
        }
    }

    use hid::{HidPad, Scanner};

    #[derive(Clone)]
    struct Found {
        pad: Arc<HidPad>,
    }

    /// Latest device list from the scanner thread, so a scan never runs on the input thread.
    static SCAN: Mutex<(u64, Vec<Found>)> = Mutex::new((0, Vec::new()));

    fn scanner() {
        let mut sc = Scanner::new();
        loop {
            let pads = sc.scan();
            {
                let mut g = SCAN.lock().unwrap_or_else(|e| e.into_inner());
                g.0 += 1;
                g.1 = pads.into_iter().map(|pad| Found { pad }).collect();
            }
            std::thread::sleep(Duration::from_millis(400));
        }
    }

    struct Slot {
        name: String,
        joy: Option<Arc<HidPad>>,
        centre: [f32; 6],
        centred: bool,
        upd_fail: u8,
        dbg_prev: Option<(Raw, Out)>,
        profile: Profile,
        pgen: u64,
        target: Option<vigem_client::Xbox360Wired<Arc<vigem_client::Client>>>,
        raw: Raw,
        out: Out,
        sent: Option<Out>,
        slot: Option<u32>,
        last_seen: Instant,
        reconnects: u32,
        idx_try: Instant,
    }

    fn report(o: &Out) -> vigem_client::XGamepad {
        vigem_client::XGamepad {
            buttons: vigem_client::XButtons { raw: o.buttons },
            left_trigger: o.lt,
            right_trigger: o.rt,
            thumb_lx: o.lx,
            thumb_ly: o.ly,
            thumb_rx: o.rx,
            thumb_ry: o.ry,
        }
    }

    fn make_target(client: &Arc<vigem_client::Client>) -> Option<(vigem_client::Xbox360Wired<Arc<vigem_client::Client>>, Option<u32>)> {
        let mut t = vigem_client::Xbox360Wired::new(Arc::clone(client), vigem_client::TargetId::XBOX360_WIRED);
        t.plugin().ok()?;
        t.wait_ready().ok()?;
        let idx = t.get_user_index().ok();
        Some((t, idx))
    }

    pub fn spawn(app: tauri::AppHandle) {
        let _ = std::thread::Builder::new().name("pad-scan".into()).spawn(scanner);
        let _ = std::thread::Builder::new().name("pad-mapper".into()).spawn(move || run(app));
    }

    /// Test helper: open every attached joystick over HID, wait, and report what each one says.
    #[cfg(test)]
    pub fn hid_probe() -> String {
        let mut sc = Scanner::new();
        let pads = sc.scan();
        let mut lines = Vec::new();
        for _ in 0..8 {
            std::thread::sleep(Duration::from_millis(250));
            for p in &pads {
                let raw = *lock(&p.state);
                lines.push(format!(
                    "{:04x}:{:04x} '{}' reports={} axes={:?} buttons={:#x} pov={}",
                    p.vid, p.pid, p.name, p.reports.load(Ordering::Relaxed), raw.axes, raw.buttons, raw.pov
                ));
            }
        }
        lines.join("\n")
    }
    /// Windows 11 stretches timers and slows background processes. A pad mapper has to keep its 1 ms beat while a game has focus.
    fn go_fast() {
        unsafe {
            timeBeginPeriod(1);
            let st = PROCESS_POWER_THROTTLING_STATE { Version: 1, ControlMask: 0x1 | 0x4, StateMask: 0 };
            SetProcessInformation(
                GetCurrentProcess(),
                ProcessPowerThrottling,
                &st as *const _ as *const _,
                std::mem::size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32,
            );
            SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
        }
    }

    fn run(app: tauri::AppHandle) {
        go_fast();
        // High resolution timer (Windows 10 1803+) gives a true 1 ms wait. Falls back to a plain sleep.
        let timer = unsafe { CreateWaitableTimerExW(std::ptr::null(), std::ptr::null(), 0x2, 0x1F0003) };
        let have_timer = timer as usize != 0;
        let pause = move || {
            if have_timer {
                let due: i64 = -10_000; // 1 ms, relative
                unsafe {
                    SetWaitableTimer(timer, &due, 0, None, std::ptr::null(), 0);
                    WaitForSingleObject(timer, 20);
                }
            } else {
                std::thread::sleep(Duration::from_millis(1));
            }
        };

        let sh = shared().clone();
        ENABLED.store(lock(&sh.store).enabled, Ordering::Relaxed);
        let mut client: Option<Arc<vigem_client::Client>> = None;
        let mut retry = Instant::now() - Duration::from_secs(10);
        let mut slots: BTreeMap<String, Slot> = BTreeMap::new();
        let mut scan_gen = 0u64;
        let mut live_at = Instant::now();
        let mut emit_at = Instant::now();
        let mut last_live: Vec<LivePad> = Vec::new();
        let dbg_dir = store_path().parent().map(|p| p.to_path_buf()).unwrap_or_default();
        let mut dbg: Option<std::io::BufWriter<std::fs::File>> = None;
        let t0 = Instant::now();
        let mut hb_at = Instant::now();
        let mut prev_tick = Instant::now();
        let mut max_dt = Duration::ZERO;
        let mut upd_ok: u64 = 0;
        let mut upd_err: u64 = 0;
        loop {
            {
                let n = Instant::now();
                let d = n.duration_since(prev_tick);
                if d > max_dt {
                    max_dt = d;
                }
                prev_tick = n;
            }
            if !ENABLED.load(Ordering::Relaxed) {
                if !slots.is_empty() {
                    slots.clear(); // dropping a target unplugs its virtual pad
                }
                OWNS_PADS.store(false, Ordering::Relaxed);
                lock(&sh.live).clear();
                std::thread::sleep(Duration::from_millis(200));
                continue;
            }
            if client.is_none() && retry.elapsed() > Duration::from_secs(5) {
                retry = Instant::now();
                client = vigem_client::Client::connect().ok().map(Arc::new);
                sh.vigem_ok.store(client.is_some(), Ordering::Relaxed);
            }

            // Pick up a fresh device list from the scanner thread, if there is one.
            let fresh = {
                let g = SCAN.lock().unwrap_or_else(|e| e.into_inner());
                if g.0 != scan_gen {
                    scan_gen = g.0;
                    Some(g.1.clone())
                } else {
                    None
                }
            };
            if let Some(found) = fresh {
                // Dropping a file called debug.on next to profiles.json turns the input log on, removing it turns it off.
                let want_dbg = dbg_dir.join("debug.on").exists();
                if want_dbg && dbg.is_none() {
                    dbg = std::fs::OpenOptions::new().create(true).append(true).open(dbg_dir.join("debug.log")).ok().map(std::io::BufWriter::new);
                } else if !want_dbg {
                    dbg = None;
                }
                let mut seen: BTreeMap<(u16, u16), u32> = BTreeMap::new();
                let mut present: Vec<String> = Vec::new();
                for f in &found {
                    let (vid, pid) = (f.pad.vid, f.pad.pid);
                    let n = seen.entry((vid, pid)).or_insert(0);
                    *n += 1;
                    let key = if *n == 1 { format!("{:04x}:{:04x}", vid, pid) } else { format!("{:04x}:{:04x}#{}", vid, pid, n) };
                    let name = crate::controllers::friendly(f.pad.name.trim().to_string(), vid, pid);
                    present.push(key.clone());
                    let slot = slots.entry(key.clone()).or_insert_with(|| Slot {
                        name: name.clone(),
                        joy: None,
                        centre: [0.0; 6],
                        centred: false,
                        upd_fail: 0,
                        dbg_prev: None,
                        profile: Profile::default(),
                        pgen: u64::MAX,
                        target: None,
                        raw: Raw::default(),
                        out: Out::default(),
                        sent: None,
                        slot: None,
                        reconnects: 0,
                        last_seen: Instant::now(),
                        idx_try: Instant::now(),
                    });
                    let first_time = slot.target.is_none() && slot.reconnects == 0 && slot.sent.is_none();
                    let changed = match &slot.joy {
                        Some(old) => !Arc::ptr_eq(old, &f.pad),
                        None => true,
                    };
                    if changed {
                        slot.centred = false; // re-learn where the sticks rest after a replug
                        if !first_time {
                            slot.reconnects += 1;
                            let _ = app.emit("mapper-event", serde_json::json!({ "kind": "reconnected", "name": name, "key": key }));
                        }
                        slot.joy = Some(Arc::clone(&f.pad));
                    }
                    slot.name = name;
                    slot.last_seen = Instant::now();
                }
                for (key, slot) in slots.iter_mut() {
                    if !present.contains(key) && slot.joy.is_some() {
                        slot.joy = None;
                        let _ = app.emit("mapper-event", serde_json::json!({ "kind": "disconnected", "name": slot.name, "key": key }));
                    }
                }
                // A pad gone for ten minutes gives up its virtual pad so no ghost controller stays in games.
                slots.retain(|_, s| s.joy.is_some() || s.last_seen.elapsed() < Duration::from_secs(600));
            }

            let pgen_now = PROFILE_GEN.load(Ordering::Acquire);
            for (key, slot) in slots.iter_mut() {
                if slot.pgen != pgen_now {
                    slot.profile = lock(&sh.store).pads.get(key).map(|e| e.profile.clone()).unwrap_or_default();
                    slot.pgen = pgen_now;
                }
                let alive = slot.joy.as_ref().map(|p| p.alive.load(Ordering::Relaxed));
                match alive {
                    Some(true) => {
                        let mut raw = *lock(&slot.joy.as_ref().unwrap().state);
                        let pre = raw;
                        if !slot.centred {
                            slot.centre = rest_centre(&raw.axes);
                            slot.centred = true;
                        }
                        for k in 0..6 {
                            raw.axes[k] = recentre(raw.axes[k], slot.centre[k]);
                        }
                        slot.raw = raw;
                        learn_feed(key, &raw);
                        slot.out = apply(&slot.profile, &raw);
                        if let Some(w) = dbg.as_mut() {
                            if slot.dbg_prev != Some((pre, slot.out)) {
                                slot.dbg_prev = Some((pre, slot.out));
                                let bytes = *lock(&slot.joy.as_ref().unwrap().last);
                                use std::io::Write;
                                let _ = writeln!(w, "{}ms {} bytes={:02x?} pre={:?} cen={:?} post={:?} out={},{},{},{}", t0.elapsed().as_millis(), key, &bytes[..9], pre.axes, slot.centre, raw.axes, slot.out.lx, slot.out.ly, slot.out.rx, slot.out.ry);
                            }
                        }
                    }
                    Some(false) => {
                        // The reader gave up: the pad was unplugged. The virtual pad stays and reads neutral.
                        slot.joy = None;
                        slot.raw = Raw::default();
                        slot.out = Out::default();
                        let _ = app.emit("mapper-event", serde_json::json!({ "kind": "disconnected", "name": slot.name, "key": key }));
                    }
                    None => {
                        slot.raw = Raw::default();
                        slot.out = Out::default();
                    }
                }
                if slot.target.is_none() {
                    if let Some(c) = &client {
                        if let Some((t, idx)) = make_target(c) {
                            slot.target = Some(t);
                            slot.slot = idx.map(|i| i + 1);
                            slot.sent = None;
                        } else {
                            client = None; // the bus went away; reconnect on the next retry
                            sh.vigem_ok.store(false, Ordering::Relaxed);
                        }
                    }
                }
                if let Some(t) = slot.target.as_mut() {
                    if slot.slot.is_none() && slot.idx_try.elapsed() >= Duration::from_millis(300) {
                        slot.idx_try = Instant::now();
                        slot.slot = t.get_user_index().ok().map(|i| i + 1);
                    }
                    if slot.sent != Some(slot.out) {
                        if t.update(&report(&slot.out)).is_ok() {
                            upd_ok += 1;
                            slot.sent = Some(slot.out);
                            slot.upd_fail = 0;
                        } else {
                            // Retry a few times before throwing the virtual pad away; recreating it makes games lose the controller.
                            slot.upd_fail += 1;
                            upd_err += 1;
                            if slot.upd_fail >= 5 {
                                slot.target = None;
                                slot.slot = None;
                                slot.upd_fail = 0;
                            }
                        }
                    }
                }
            }
            OWNS_PADS.store(slots.values().any(|s| s.target.is_some() && s.joy.is_some()), Ordering::Relaxed);

            // The UI snapshot is rebuilt at about 60 Hz. The input path above runs every millisecond.
            if live_at.elapsed() >= Duration::from_millis(16) {
                live_at = Instant::now();
                if let Some(w) = dbg.as_mut() {
                    use std::io::Write;
                    if hb_at.elapsed() >= Duration::from_millis(500) {
                        hb_at = Instant::now();
                        for (k, s) in slots.iter() {
                            let (rep, alive) = match &s.joy {
                                Some(p) => (p.reports.load(Ordering::Relaxed), p.alive.load(Ordering::Relaxed)),
                                None => (0, false),
                            };
                            let _ = writeln!(w, "{}ms HB {} reports={} alive={} target={} slot={:?} reconnects={} upd_ok={} upd_err={} max_tick_gap_ms={}", t0.elapsed().as_millis(), k, rep, alive, s.target.is_some(), s.slot, s.reconnects, upd_ok, upd_err, max_dt.as_millis());
                        }
                        max_dt = Duration::ZERO;
                    }
                    let _ = w.flush();
                }
                let live: Vec<LivePad> = slots
                    .iter()
                    .map(|(k, s)| LivePad {
                        key: k.clone(),
                        name: s.name.clone(),
                        connected: s.joy.is_some(),
                        raw: s.raw,
                        out: s.out,
                        slot: s.slot,
                        reconnects: s.reconnects,
                    })
                    .collect();
                if emit_at.elapsed() >= Duration::from_millis(33) && (live != last_live || emit_at.elapsed() >= Duration::from_millis(600)) {
                    emit_at = Instant::now();
                    let _ = app.emit("mapper-live", &live);
                }
                if live != last_live {
                    *lock(&sh.live) = live.clone();
                    last_live = live;
                }
            }
            pause();
        }
    }
}

#[cfg(windows)]
pub fn spawn(app: tauri::AppHandle) {
    engine::spawn(app);
}

#[cfg(not(windows))]
pub fn spawn(_app: tauri::AppHandle) {}

// ---------------------------------------------------------------- tests

#[cfg(test)]
mod tests {
    use super::*;

    fn raw() -> Raw {
        Raw::default()
    }

    #[test]
    fn default_buttons_and_dpad() {
        let p = Profile::default();
        let mut r = raw();
        r.buttons = 1 << 2; // pad button 3 is A
        r.pov = 1 | 2; // up + right
        let o = apply(&p, &r);
        assert_eq!(o.buttons, 0x1000 | 0x0001 | 0x0008);
    }

    #[test]
    fn stick_deadzone_and_y_orientation() {
        let p = Profile::default();
        let mut r = raw();
        r.axes[0] = 0.01;
        r.axes[1] = -0.01;
        let o = apply(&p, &r);
        assert_eq!((o.lx, o.ly), (0, 0), "inside the dead zone");
        r.axes[0] = 0.10;
        r.axes[1] = 0.0;
        assert!(apply(&p, &r).lx >= 8000, "a small push must clear a game's own dead zone (~7849)");
        r.axes[0] = 0.0;
        r.axes[1] = -1.0; // stick pushed up
        let o = apply(&p, &r);
        assert_eq!(o.ly, 32767, "up must be positive for XInput");
        let mut inv = p.clone();
        inv.left.invert_y = true;
        assert_eq!(apply(&inv, &r).ly, -32767);
    }

    /// Needs ViGEmBus. Plugs a virtual pad, sends a report and reads it back through XInput, proving the output path.
    #[cfg(windows)]
    #[test]
    #[ignore = "needs the ViGEmBus driver; run with --ignored"]
    fn virtual_pad_roundtrip_through_xinput() {
        use windows_sys::Win32::UI::Input::XboxController::{XINPUT_STATE, XInputGetState};
        let client = Arc::new(vigem_client::Client::connect().expect("ViGEmBus not installed"));
        let mut t = vigem_client::Xbox360Wired::new(client, vigem_client::TargetId::XBOX360_WIRED);
        t.plugin().unwrap();
        t.wait_ready().unwrap();
        // The driver can take a moment to hand the pad an XInput slot.
        let mut idx = None;
        for _ in 0..40 {
            if let Ok(i) = t.get_user_index() {
                idx = Some(i);
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        let idx = idx.expect("virtual pad never got an XInput slot");
        let mut p = Profile::default();
        let mut r = raw();
        r.buttons = 1 << 2; // A
        r.axes[0] = 1.0;
        r.axes[1] = -1.0;
        let out = apply(&p, &r);
        p.sanitize();
        let rep = vigem_client::XGamepad {
            buttons: vigem_client::XButtons { raw: out.buttons },
            left_trigger: out.lt,
            right_trigger: out.rt,
            thumb_lx: out.lx,
            thumb_ly: out.ly,
            thumb_rx: out.rx,
            thumb_ry: out.ry,
        };
        t.update(&rep).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(300));
        let mut s: XINPUT_STATE = unsafe { std::mem::zeroed() };
        assert_eq!(unsafe { XInputGetState(idx, &mut s) }, 0, "virtual pad not visible to XInput");
        assert_eq!(s.Gamepad.wButtons & 0x1000, 0x1000, "A not seen");
        // A diagonal push is held inside the unit circle, so each axis is about 0.707 of full.
        assert!(s.Gamepad.sThumbLX > 20000 && s.Gamepad.sThumbLY > 20000, "stick up/right not seen: {} {}", s.Gamepad.sThumbLX, s.Gamepad.sThumbLY);
    }

    #[test]
    fn anti_deadzone_lifts_small_pushes() {
        let mut p = Profile::default();
        p.left.deadzone = 0.1;
        p.left.anti_deadzone = 0.3;
        let mut r = raw();
        r.axes[0] = 0.12;
        let o = apply(&p, &r);
        assert!(o.lx as f32 / 32767.0 >= 0.3, "got {}", o.lx);
    }

    #[test]
    fn triggers_from_button_and_axis() {
        let mut p = Profile::default();
        let mut r = raw();
        r.buttons = 1 << 6;
        assert_eq!(apply(&p, &r).lt, 255);
        p.map.insert("rt".into(), Source::Axis { n: 2, part: Part::Neg });
        r.axes[2] = -0.5;
        let rt = apply(&p, &r).rt;
        assert!((120..=135).contains(&rt), "got {rt}");
        r.axes[2] = 0.5;
        assert_eq!(apply(&p, &r).rt, 0);
    }

    #[test]
    fn learn_detects_button_pov_and_axis() {
        let base = raw();
        let mut r = raw();
        r.buttons = 1 << 4;
        assert_eq!(detect(&base, &r, Want::Button), Some(Source::Button { n: 4 }));
        let mut r = raw();
        r.pov = 4;
        assert_eq!(detect(&base, &r, Want::Button), Some(Source::Pov { dir: 2 }));
        assert_eq!(detect(&base, &r, Want::Stick), None);
        let mut r = raw();
        r.axes[3] = -0.9;
        assert_eq!(detect(&base, &r, Want::Stick), Some(Source::Axis { n: 3, part: Part::Full }));
        assert_eq!(detect(&base, &r, Want::Button), Some(Source::Axis { n: 3, part: Part::Neg }));
        // already-held buttons at the start are ignored
        let mut held = raw();
        held.buttons = 1;
        assert_eq!(detect(&held, &held, Want::Button), None);
        // a trigger resting at -1 is a full-range axis
        let mut rest = raw();
        rest.axes[2] = -1.0;
        let mut pulled = rest;
        pulled.axes[2] = 1.0;
        assert_eq!(detect(&rest, &pulled, Want::Trigger), Some(Source::Axis { n: 2, part: Part::Full }));
    }

    #[test]
    fn sanitize_drops_bad_sources_and_clamps() {
        let mut p = Profile::default();
        p.map.insert("a".into(), Source::Button { n: 99 });
        p.map.insert("nonsense".into(), Source::Button { n: 1 });
        p.left.deadzone = f32::NAN;
        p.right.gain = 100.0;
        p.sanitize();
        assert_eq!(p.map["a"], Source::None);
        assert!(!p.map.contains_key("nonsense"));
        assert!(p.left.deadzone.is_finite());
        assert_eq!(p.right.gain, 4.0);
    }

    #[test]
    fn store_roundtrip_and_corrupt_file_recovery() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mapper").join("profiles.json");
        let mut s = Store::default();
        let mut prof = Profile::default();
        prof.map.insert("a".into(), Source::Button { n: 7 });
        prof.left.deadzone = 0.2;
        s.pads.insert("0079:0006".into(), PadEntry { name: "USB Joystick".into(), profile: prof.clone() });
        s.save_to(&path).unwrap();
        let back = Store::load_from(&path);
        assert_eq!(back.pads["0079:0006"].profile, prof);
        std::fs::write(&path, "{ not json").unwrap();
        let fresh = Store::load_from(&path);
        assert!(fresh.pads.is_empty());
        assert!(path.with_extension("json.bad").exists(), "bad file kept, not deleted");
    }
}

#[cfg(test)]
mod feel_tests {
    use super::*;

    #[test]
    fn axis_uses_the_range_the_driver_reports() {
        assert_eq!(norm_axis(0, 0, 65535), -1.0);
        assert_eq!(norm_axis(65535, 0, 65535), 1.0);
        assert!(norm_axis(127, 0, 255).abs() < 0.01);
        assert_eq!(norm_axis(300, 0, 255), 1.0);
    }

    #[test]
    fn recentre_removes_rest_drift_and_keeps_full_travel() {
        assert!(recentre(0.2, 0.2).abs() < 1e-6);
        assert!((recentre(1.0, 0.2) - 1.0).abs() < 1e-6);
        assert!((recentre(-1.0, 0.2) + 1.0).abs() < 1e-6);
        assert!((recentre(-1.0, -0.2) + 1.0).abs() < 1e-6);
        assert_eq!(recentre(0.5, 0.0), 0.5);
    }

    #[test]
    fn rest_centre_ignores_triggers_and_held_sticks() {
        let c = rest_centre(&[0.2, -0.05, -1.0, 0.9, 0.0, 0.0]);
        assert_eq!(c[0], 0.2);
        assert_eq!(c[1], -0.05);
        assert_eq!(c[2], 0.0);
        assert_eq!(c[3], 0.0);
    }
}
#[cfg(all(test, windows))]
mod hid_hw_tests {
    #[test]
    #[ignore = "needs a generic USB pad plugged in; move the sticks while it runs"]
    fn real_pad_reports_over_hid() {
        let out = super::engine::hid_probe();
        println!("{out}");
        assert!(out.contains("reports="), "no joystick found over HID");
        assert!(!out.contains("reports=0 "), "pad opened but never sent a report");
    }
}