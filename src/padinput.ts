// One place that turns "a controller did something" into actions the rest of the app can use.
// Two sources are merged: the Rust poller (`pad-state` events, reads XInput and generic DirectInput pads straight
// from Windows) and the browser's Gamepad API as a fallback. Directions repeat while held.
import { listen } from '@tauri-apps/api/event';

export type PadAction = 'up' | 'down' | 'left' | 'right' | 'a' | 'b' | 'x' | 'y' | 'lb' | 'rb' | 'start' | 'back';

const BIT: Record<PadAction, number> = {
  a: 1, b: 2, x: 4, y: 8, lb: 16, rb: 32, back: 64, start: 128, up: 256, down: 512, left: 1024, right: 2048,
};
const ACTIONS = Object.keys(BIT) as PadAction[];
// Standard Gamepad API layout.
const STD: Record<PadAction, number> = {
  a: 0, b: 1, x: 2, y: 3, lb: 4, rb: 5, back: 8, start: 9, up: 12, down: 13, left: 14, right: 15,
};
const REPEATS: PadAction[] = ['up', 'down', 'left', 'right'];

type Rust = { buttons: number; lx: number; ly: number; rx: number; ry: number; pads: number };
let rust: Rust = { buttons: 0, lx: 0, ly: 0, rx: 0, ry: 0, pads: 0 };

const actionSubs = new Set<(a: PadAction) => void>();
const scrollSubs = new Set<(dy: number) => void>();
const countSubs = new Set<(n: number) => void>();
const down = new Map<PadAction, { since: number; last: number }>();
let started = false;
let holds = 0;
let count = 0;
let lastActive = 0;

/** Subscribe to button presses (with repeat for the d-pad and left stick). Returns an unsubscribe function. */
export function onPad(cb: (a: PadAction) => void): () => void {
  actionSubs.add(cb);
  return () => actionSubs.delete(cb);
}
/** Right stick, vertical, as pixels to scroll this frame. */
export function onPadScroll(cb: (dy: number) => void): () => void {
  scrollSubs.add(cb);
  return () => scrollSubs.delete(cb);
}
/** Called when the number of pads that reach the app changes. */
export function onPadCount(cb: (n: number) => void): () => void {
  countSubs.add(cb);
  return () => countSubs.delete(cb);
}
export function padCount(): number {
  return count;
}
/**
 * While held, the app ignores the controller (no focus moves, no sounds, no clicks). The mapper page holds it so you can test
 * your buttons without driving Hilt. Call the returned function to release.
 */
export function holdPadInput(): () => void {
  holds++;
  let done = false;
  return () => {
    if (done) return;
    done = true;
    holds = Math.max(0, holds - 1);
  };
}
/** Milliseconds since a pad last did anything. */
export function padIdleFor(): number {
  return performance.now() - lastActive;
}

export function startPadInput() {
  if (started) return;
  started = true;
  void listen<Rust>('pad-state', (e) => {
    rust = e.payload;
  });
  const tick = () => {
    requestAnimationFrame(tick);
    const now = performance.now();
    const browser = Array.from(navigator.getGamepads?.() ?? []).filter((p): p is Gamepad => !!p && p.connected);
    const n = Math.max(rust.pads, browser.length);
    if (n !== count) {
      count = n;
      countSubs.forEach((f) => f(n));
    }
    // Nothing is delivered while Hilt is in the background, so a game on top never moves Hilt's focus.
    if (!document.hasFocus() || holds > 0) {
      down.clear();
      return;
    }
    const lx = Math.abs(rust.lx) > 0 ? rust.lx : browser.map((p) => p.axes[0] ?? 0).find((v) => Math.abs(v) > 0.5) ?? 0;
    const ly = Math.abs(rust.ly) > 0 ? rust.ly : browser.map((p) => p.axes[1] ?? 0).find((v) => Math.abs(v) > 0.5) ?? 0;
    const ry = Math.abs(rust.ry) > 0 ? rust.ry : browser.map((p) => p.axes[3] ?? 0).find((v) => Math.abs(v) > 0.25) ?? 0;
    const held = (a: PadAction) => {
      if (rust.buttons & BIT[a]) return true;
      if (browser.some((p) => !!p.buttons[STD[a]]?.pressed)) return true;
      if (a === 'left') return lx < -0.6;
      if (a === 'right') return lx > 0.6;
      if (a === 'up') return ly < -0.6;
      if (a === 'down') return ly > 0.6;
      return false;
    };
    for (const a of ACTIONS) {
      if (!held(a)) {
        down.delete(a);
        continue;
      }
      lastActive = now;
      const s = down.get(a);
      if (!s) {
        down.set(a, { since: now, last: now });
        actionSubs.forEach((f) => f(a));
      } else if (REPEATS.includes(a) && now - s.since > 380 && now - s.last > 110) {
        s.last = now;
        actionSubs.forEach((f) => f(a));
      }
    }
    if (Math.abs(ry) > 0.12) {
      lastActive = now;
      scrollSubs.forEach((f) => f(ry * 22));
    }
  };
  requestAnimationFrame(tick);
}
