//! Controller input for the whole app. A background thread reads XInput pads (this is what x360ce's
//! virtual pads and real Xbox pads show up as) and generic DirectInput pads (cheap "USB Joystick" types)
//! straight from Windows, merges them into one state and sends it to the page as `pad-state`.
//!
//! This is the main input path because the web view's own gamepad support only reports a pad after a button
//! press, only while focused, and can miss pads that x360ce re-maps. The page still merges the browser's
//! gamepads in as a fallback.

use serde::Serialize;

pub const A: u32 = 1 << 0;
pub const B: u32 = 1 << 1;
pub const X: u32 = 1 << 2;
pub const Y: u32 = 1 << 3;
pub const LB: u32 = 1 << 4;
pub const RB: u32 = 1 << 5;
pub const BACK: u32 = 1 << 6;
pub const START: u32 = 1 << 7;
pub const UP: u32 = 1 << 8;
pub const DOWN: u32 = 1 << 9;
pub const LEFT: u32 = 1 << 10;
pub const RIGHT: u32 = 1 << 11;

/// Sticks are -1..1 with y pointing down (screen direction). Rounded so tiny jitter is not an event.
#[derive(Serialize, Clone, PartialEq, Default, Debug)]
pub struct PadState {
    pub buttons: u32,
    pub lx: f32,
    pub ly: f32,
    pub rx: f32,
    pub ry: f32,
    /// How many pads are feeding this state.
    pub pads: u32,
}

fn stick(v: f32) -> f32 {
    let dead = 0.22;
    if v.abs() < dead {
        0.0
    } else {
        ((v.signum() * (v.abs() - dead) / (1.0 - dead)) * 20.0).round() / 20.0
    }
}

/// Raw 0..65535 DirectInput axis (centre 32767) to -1..1.
fn axis16(v: u32) -> f32 {
    ((v as f32 - 32767.5) / 32767.5).clamp(-1.0, 1.0)
}

#[cfg(windows)]
fn xinput_into(state: &mut PadState, connected: &mut [bool; 4], slow_scan: bool) {
    use std::mem::zeroed;
    use windows_sys::Win32::UI::Input::XboxController::{XINPUT_STATE, XInputGetState};
    for slot in 0..4u32 {
        // Asking an empty slot is slow, so empty slots are only re-checked now and then.
        if !connected[slot as usize] && !slow_scan {
            continue;
        }
        let mut s: XINPUT_STATE = unsafe { zeroed() };
        let ok = unsafe { XInputGetState(slot, &mut s) } == 0;
        connected[slot as usize] = ok;
        if !ok {
            continue;
        }
        let g = s.Gamepad;
        let w = g.wButtons as u32;
        let map = [
            (0x1000, A), (0x2000, B), (0x4000, X), (0x8000, Y), (0x0100, LB), (0x0200, RB),
            (0x0020, BACK), (0x0010, START), (0x0001, UP), (0x0002, DOWN), (0x0004, LEFT), (0x0008, RIGHT),
        ];
        for (bit, out) in map {
            if w & bit != 0 {
                state.buttons |= out;
            }
        }
        state.pads += 1;
        let pick = |cur: f32, new: f32| if new.abs() > cur.abs() { new } else { cur };
        state.lx = pick(state.lx, stick(g.sThumbLX as f32 / 32768.0));
        state.ly = pick(state.ly, stick(-(g.sThumbLY as f32) / 32768.0));
        state.rx = pick(state.rx, stick(g.sThumbRX as f32 / 32768.0));
        state.ry = pick(state.ry, stick(-(g.sThumbRY as f32) / 32768.0));
    }
}

/// Generic DirectInput pads (winmm joystick API). Button numbers follow the same layout x360ce uses for
/// these pads: 1 Y, 2 B, 3 A, 4 X, 5 LB, 6 RB, 9 Back, 10 Start, d-pad on the POV hat.
#[cfg(windows)]
fn generic_into(state: &mut PadState, ids: &[u32]) {
    use std::mem::{size_of, zeroed};
    use windows_sys::Win32::Media::Multimedia::{JOYERR_NOERROR, JOYINFOEX, joyGetPosEx};
    for &id in ids {
        let mut i: JOYINFOEX = unsafe { zeroed() };
        i.dwSize = size_of::<JOYINFOEX>() as u32;
        i.dwFlags = 0xFF; // JOY_RETURNALL
        if unsafe { joyGetPosEx(id, &mut i) } != JOYERR_NOERROR {
            continue;
        }
        let b = i.dwButtons;
        let map = [(2, A), (1, B), (3, X), (0, Y), (4, LB), (5, RB), (8, BACK), (9, START)];
        for (bit, out) in map {
            if b & (1 << bit) != 0 {
                state.buttons |= out;
            }
        }
        let pov = i.dwPOV;
        if pov != 0xFFFF && pov != u32::MAX {
            let deg = pov / 100; // 0 up, 90 right, 180 down, 270 left
            if deg >= 315 || deg <= 45 {
                state.buttons |= UP;
            }
            if (45..=135).contains(&deg) {
                state.buttons |= RIGHT;
            }
            if (135..=225).contains(&deg) {
                state.buttons |= DOWN;
            }
            if (225..=315).contains(&deg) {
                state.buttons |= LEFT;
            }
        }
        state.pads += 1;
        let pick = |cur: f32, new: f32| if new.abs() > cur.abs() { new } else { cur };
        state.lx = pick(state.lx, stick(axis16(i.dwXpos)));
        state.ly = pick(state.ly, stick(axis16(i.dwYpos)));
        state.rx = pick(state.rx, stick(axis16(i.dwZpos)));
        state.ry = pick(state.ry, stick(axis16(i.dwRpos)));
    }
}

#[cfg(windows)]
pub fn spawn(app: tauri::AppHandle) {
    use std::time::{Duration, Instant};
    use tauri::Emitter;
    std::thread::Builder::new()
        .name("pad-input".into())
        .spawn(move || {
            let mut connected = [false; 4];
            let mut last = PadState::default();
            let mut generic: Vec<u32> = Vec::new();
            let mut slow = Instant::now() - Duration::from_secs(5);
            loop {
                let slow_scan = slow.elapsed() >= Duration::from_millis(1500);
                if slow_scan {
                    slow = Instant::now();
                    // DirectInput pads that are not Xbox-type; Xbox-type ones already arrive through XInput.
                    generic = crate::controllers::read_pads().into_iter().filter(|p| !p.xbox).map(|p| p.id).collect();
                }
                let mut now = PadState::default();
                xinput_into(&mut now, &mut connected, slow_scan);
                // While the mapper has a virtual pad up it already carries these presses (through XInput).
                if !crate::mapper::OWNS_PADS.load(std::sync::atomic::Ordering::Relaxed) {
                    generic_into(&mut now, &generic);
                }
                if now != last {
                    let _ = app.emit("pad-state", &now);
                    last = now;
                }
                std::thread::sleep(Duration::from_millis(16));
            }
        })
        .ok();
}

#[cfg(not(windows))]
pub fn spawn(_app: tauri::AppHandle) {}
