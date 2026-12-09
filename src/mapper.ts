// Controller mapper page section: line-art pad you click to remap, live test, per-stick tuning.
// The engine (Rust, mapper.rs) does the mapping; this file only edits the saved profile and shows live state.

import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { holdPadInput } from './padinput';
import './mapper.css';

type Part = 'full' | 'pos' | 'neg';
export type Source =
  | { kind: 'none' }
  | { kind: 'button'; n: number }
  | { kind: 'pov'; dir: number }
  | { kind: 'axis'; n: number; part: Part };
type Stick = { deadzone: number; anti_deadzone: number; gain: number; invert_x: boolean; invert_y: boolean };
export type Profile = { map: Record<string, Source>; left: Stick; right: Stick; lt_deadzone: number; rt_deadzone: number };
type Raw = { axes: number[]; buttons: number; pov: number };
type Out = { buttons: number; lt: number; rt: number; lx: number; ly: number; rx: number; ry: number };
type Live = { key: string; name: string; connected: boolean; raw: Raw; out: Out; slot: number | null; reconnects: number };
type PadView = { key: string; name: string; connected: boolean; saved: boolean; hide: boolean; profile: Profile };
type HideStatus = { installed: boolean; hidden: boolean };
type HideResult = { applied_now: boolean };
type View = { enabled: boolean; vigem_ok: boolean; pads: PadView[] };
type Want = 'button' | 'trigger' | 'stick';
type Poll = { state: 'idle' | 'waiting' | 'timeout' } | { state: 'done'; source: Source };

const BITS: Record<string, number> = {
  a: 0x1000, b: 0x2000, x: 0x4000, y: 0x8000, lb: 0x0100, rb: 0x0200, back: 0x0020, start: 0x0010,
  ls: 0x0040, rs: 0x0080, up: 0x0001, down: 0x0002, left: 0x0004, right: 0x0008, guide: 0x0400,
};

type Call = { id: string; label: string; side: 'L' | 'R' | 'B'; slot: number; ax: number; ay: number; want: Want };
// Pill positions are a column slot (0-8) so labels never overlap; the anchor is the spot on the pad the line points at.
const CALLS: Call[] = [
  { id: 'lt', label: 'Left trigger', side: 'L', slot: 0, ax: 402, ay: 104, want: 'trigger' },
  { id: 'lb', label: 'Left bumper', side: 'L', slot: 1, ax: 360, ay: 135, want: 'button' },
  { id: 'up', label: 'D-pad up', side: 'L', slot: 2, ax: 385, ay: 229, want: 'button' },
  { id: 'left', label: 'D-pad left', side: 'L', slot: 3, ax: 359, ay: 255, want: 'button' },
  { id: 'down', label: 'D-pad down', side: 'L', slot: 4, ax: 385, ay: 281, want: 'button' },
  { id: 'right', label: 'D-pad right', side: 'L', slot: 5, ax: 411, ay: 255, want: 'button' },
  { id: 'lsx', label: 'Left stick ↔', side: 'L', slot: 6, ax: 410, ay: 335, want: 'stick' },
  { id: 'lsy', label: 'Left stick ↕', side: 'L', slot: 7, ax: 430, ay: 311, want: 'stick' },
  { id: 'ls', label: 'Left stick click', side: 'L', slot: 8, ax: 446, ay: 352, want: 'button' },
  { id: 'rt', label: 'Right trigger', side: 'R', slot: 0, ax: 598, ay: 104, want: 'trigger' },
  { id: 'rb', label: 'Right bumper', side: 'R', slot: 1, ax: 640, ay: 135, want: 'button' },
  { id: 'y', label: 'Y  (top)', side: 'R', slot: 2, ax: 615, ay: 229, want: 'button' },
  { id: 'x', label: 'X  (left)', side: 'R', slot: 3, ax: 589, ay: 255, want: 'button' },
  { id: 'b', label: 'B  (right)', side: 'R', slot: 4, ax: 641, ay: 255, want: 'button' },
  { id: 'a', label: 'A  (bottom)', side: 'R', slot: 5, ax: 615, ay: 281, want: 'button' },
  { id: 'rsx', label: 'Right stick ↔', side: 'R', slot: 6, ax: 590, ay: 335, want: 'stick' },
  { id: 'rsy', label: 'Right stick ↕', side: 'R', slot: 7, ax: 570, ay: 311, want: 'stick' },
  { id: 'rs', label: 'Right stick click', side: 'R', slot: 8, ax: 586, ay: 352, want: 'button' },
  { id: 'back', label: 'Back', side: 'B', slot: 0, ax: 457, ay: 236, want: 'button' },
  { id: 'guide', label: 'Guide', side: 'B', slot: 1, ax: 500, ay: 262, want: 'button' },
  { id: 'start', label: 'Start', side: 'B', slot: 2, ax: 543, ay: 236, want: 'button' },
];

const AXIS_NAMES = ['X', 'Y', 'Z', 'Rz', 'U', 'V'];
const POV_NAMES = ['up', 'right', 'down', 'left'];

const esc = (s: unknown) =>
  String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[c]!);

export function describe(s: Source | undefined): string {
  if (!s || s.kind === 'none') return 'Not set';
  if (s.kind === 'button') return `Button ${s.n + 1}`;
  if (s.kind === 'pov') return `Hat ${POV_NAMES[s.dir] ?? '?'}`;
  return `Axis ${AXIS_NAMES[s.n] ?? s.n}${s.part === 'full' ? '' : s.part === 'pos' ? ' +' : ' −'}`;
}

/** Same maths as the engine (mapper.rs stick_xy), used only to draw the response curve. */
export function curve(input: number, c: Stick): number {
  if (input <= c.deadzone) return 0;
  const scaled = Math.min(1, (input - c.deadzone) / (1 - c.deadzone));
  return Math.min(1, (c.anti_deadzone + scaled * (1 - c.anti_deadzone)) * c.gain);
}

function pillX(side: Call['side'], slot: number): { x: number; y: number } {
  if (side === 'L') return { x: 24, y: 28 + slot * 52 };
  if (side === 'R') return { x: 776, y: 28 + slot * 52 };
  return { x: 330 + slot * 126, y: 520 };
}

function diagram(profile: Profile): string {
  const lines = CALLS.map((c) => {
    const p = pillX(c.side, c.slot);
    const w = c.side === 'B' ? 116 : 200;
    const sx = c.side === 'L' ? p.x + w : c.side === 'R' ? p.x : p.x + w / 2;
    const sy = c.side === 'B' ? p.y : p.y + 20;
    const mx = c.side === 'L' ? sx + 22 : c.side === 'R' ? sx - 22 : sx;
    const my = c.side === 'B' ? sy - 22 : sy;
    return `<polyline class="lead" data-lead="${c.id}" points="${sx},${sy} ${mx},${my} ${c.ax},${c.ay}"/><circle class="anchor" data-lead="${c.id}" cx="${c.ax}" cy="${c.ay}" r="3"/>`;
  }).join('');
  const pills = CALLS.map((c) => {
    const p = pillX(c.side, c.slot);
    const w = c.side === 'B' ? 116 : 200;
    return `<g class="call" data-map="${c.id}" tabindex="0" role="button" aria-label="Remap ${esc(c.label)}">
      <rect class="call-bg" x="${p.x}" y="${p.y}" width="${w}" height="40" rx="12"/>
      <text class="call-name" x="${p.x + 14}" y="${p.y + 17}">${esc(c.label)}</text>
      <text class="call-val" data-val="${c.id}" x="${p.x + 14}" y="${p.y + 32}">${esc(describe(profile.map[c.id]))}</text>
    </g>`;
  }).join('');
  return `
  <svg class="map-svg" viewBox="0 0 1000 580" role="img" aria-label="Controller diagram">
    <defs>
      <radialGradient id="mapglow" cx="50%" cy="45%" r="55%"><stop offset="0" stop-color="#c8f031" stop-opacity=".10"/><stop offset="1" stop-color="#c8f031" stop-opacity="0"/></radialGradient>
    </defs>
    <ellipse cx="500" cy="270" rx="300" ry="210" fill="url(#mapglow)"/>
    ${lines}
    <g class="pad">
      <path class="body" d="M372 150C340 150 322 175 316 215C306 285 290 370 296 420C300 456 340 470 366 440C388 414 396 380 430 380L570 380C604 380 612 414 634 440C660 470 700 456 704 420C710 370 694 285 684 215C678 175 660 150 628 150Z"/>
      <rect class="part" data-part="lb" x="352" y="126" width="96" height="18" rx="9"/>
      <rect class="part" data-part="rb" x="552" y="126" width="96" height="18" rx="9"/>
      <path class="part trig" data-part="lt" d="M362 120L442 120L434 94Q402 88 370 94Z"/>
      <path class="part trig" data-part="rt" d="M558 120L638 120L630 94Q598 88 566 94Z"/>
      <g class="dpad"><rect class="part" data-part="up" x="376" y="229" width="18" height="24" rx="4"/><rect class="part" data-part="down" x="376" y="257" width="18" height="24" rx="4"/><rect class="part" data-part="left" x="359" y="246" width="24" height="18" rx="4"/><rect class="part" data-part="right" x="387" y="246" width="24" height="18" rx="4"/></g>
      <circle class="part face" data-part="y" cx="615" cy="229" r="12"/><circle class="part face" data-part="x" cx="589" cy="255" r="12"/>
      <circle class="part face" data-part="b" cx="641" cy="255" r="12"/><circle class="part face" data-part="a" cx="615" cy="281" r="12"/>
      <rect class="part" data-part="back" x="447" y="230" width="22" height="12" rx="6"/><rect class="part" data-part="start" x="531" y="230" width="22" height="12" rx="6"/>
      <circle class="part" data-part="guide" cx="500" cy="262" r="11"/>
      <circle class="well" cx="430" cy="335" r="40"/><circle class="part stk" data-part="ls" data-stick="l" cx="430" cy="335" r="14"/>
      <circle class="well" cx="570" cy="335" r="40"/><circle class="part stk" data-part="rs" data-stick="r" cx="570" cy="335" r="14"/>
    </g>
    ${pills}
  </svg>`;
}

function sliderRow(label: string, key: string, v: number, min: number, max: number, step: number): string {
  return `<label class="map-row"><span>${label}</span><input type="range" data-set="${key}" min="${min}" max="${max}" step="${step}" value="${v}"><output data-out="${key}">${v.toFixed(2)}</output></label>`;
}

function stickCard(title: string, id: 'left' | 'right', c: Stick): string {
  return `<section class="map-card" data-card="${id}">
    <h3>${title}</h3>
    <div class="map-tune"><div class="map-sliders">
    ${sliderRow('Dead zone', `${id}.deadzone`, c.deadzone, 0, 0.6, 0.01)}
    ${sliderRow('Anti dead zone', `${id}.anti_deadzone`, c.anti_deadzone, 0, 0.6, 0.01)}
    ${sliderRow('Sensitivity', `${id}.gain`, c.gain, 0.5, 2, 0.05)}
    </div>
    <svg class="map-curve" viewBox="0 0 100 100" data-curve="${id}" aria-label="${title} response curve"><rect x="0" y="0" width="100" height="100" rx="8"/><line x1="0" y1="100" x2="100" y2="0" class="ref"/><polyline class="cv" points=""/><circle class="dot" cx="0" cy="100" r="3"/></svg>
    </div>
    <div class="map-checks">
      <label><input type="checkbox" data-chk="${id}.invert_x" ${c.invert_x ? 'checked' : ''}> Invert X</label>
      <label><input type="checkbox" data-chk="${id}.invert_y" ${c.invert_y ? 'checked' : ''}> Invert Y</label>
    </div>
  </section>`;
}

export async function mountMapper(host: HTMLElement, notify: (msg: string, kind?: 'ok' | 'warn' | 'error') => void): Promise<() => void> {
  let view: View | null = null;
  let key = '';
  let profile: Profile | null = null;
  let sig = '';
  let learning: { id: string; timer: number } | null = null;
  let saveTimer = 0;
  let live: Live[] = [];
  let disposed = false;
  // Pressing buttons here is a test, so Hilt itself must not react to them.
  const release = holdPadInput();
  const unlisten: UnlistenFn[] = [];

  const cur = () => view?.pads.find((p) => p.key === key) ?? null;

  function banner(text: string, kind = ''): void {
    const el = host.querySelector<HTMLElement>('[data-learn]');
    if (!el) return;
    el.className = `map-learn ${kind}`;
    el.innerHTML = text;
  }

  function scheduleSave(): void {
    window.clearTimeout(saveTimer);
    const p = cur();
    const snapshot = profile ? structuredClone(profile) : null;
    saveTimer = window.setTimeout(async () => {
      if (!p || !snapshot) return;
      try {
        await invoke('mapper_save', { key: p.key, name: p.name, profile: snapshot });
        p.saved = true;
        const tag = host.querySelector<HTMLElement>('[data-saved]');
        if (tag) {
          tag.textContent = 'Saved';
          tag.classList.add('on');
        }
      } catch (e) {
        notify(String(e), 'error');
      }
    }, 250);
  }

  function drawCurves(): void {
    if (!profile) return;
    for (const id of ['left', 'right'] as const) {
      const svg = host.querySelector<SVGElement>(`[data-curve="${id}"]`);
      if (!svg) continue;
      const pts: string[] = [];
      for (let i = 0; i <= 50; i++) {
        const x = i / 50;
        pts.push(`${(x * 100).toFixed(1)},${(100 - curve(x, profile[id]) * 100).toFixed(1)}`);
      }
      svg.querySelector('.cv')!.setAttribute('points', pts.join(' '));
    }
  }

  function paintLive(): void {
    const l = live.find((x) => x.key === key);
    const root = host.querySelector<SVGElement>('.map-svg');
    if (!root) return;
    const o = l?.out;
    for (const el of root.querySelectorAll<SVGElement>('[data-part]')) {
      const id = el.dataset.part!;
      let on = false;
      let amt = 0;
      if (o) {
        if (id === 'lt') amt = o.lt / 255;
        else if (id === 'rt') amt = o.rt / 255;
        else on = (o.buttons & (BITS[id] ?? 0)) !== 0;
      }
      el.classList.toggle('on', on || amt > 0.05);
      if (id === 'lt' || id === 'rt') el.style.opacity = String(0.35 + 0.65 * amt);
      const lead = id === 'lt' || id === 'rt' ? amt > 0.05 : on;
      root.querySelectorAll(`[data-lead="${id}"]`).forEach((n) => n.classList.toggle('on', lead));
    }
    for (const s of ['l', 'r'] as const) {
      const dot = root.querySelector<SVGCircleElement>(`[data-stick="${s}"]`);
      if (!dot) continue;
      const x = o ? (s === 'l' ? o.lx : o.rx) / 32767 : 0;
      const y = o ? -(s === 'l' ? o.ly : o.ry) / 32767 : 0;
      dot.setAttribute('cx', String((s === 'l' ? 430 : 570) + x * 25));
      dot.setAttribute('cy', String(335 + y * 25));
      const moved = Math.hypot(x, y) > 0.08;
      for (const id of s === 'l' ? ['lsx', 'lsy'] : ['rsx', 'rsy']) {
        const hit = id.endsWith('x') ? Math.abs(x) > 0.08 : Math.abs(y) > 0.08;
        root.querySelectorAll(`[data-lead="${id}"]`).forEach((n) => n.classList.toggle('on', hit));
      }
      dot.classList.toggle('moved', moved);
    }
    for (const dot of host.querySelectorAll<SVGCircleElement>('[data-curve] .dot')) {
      const id = (dot.closest('[data-curve]') as SVGElement).dataset.curve as 'left' | 'right';
      if (!profile) continue;
      const x = o ? (id === 'left' ? Math.hypot(o.lx, o.ly) : Math.hypot(o.rx, o.ry)) / 32767 : 0;
      // The curve plots raw push against output; the engine already applied it, so the dot rides the curve at its output.
      dot.setAttribute('cx', '0');
      dot.setAttribute('cy', '100');
      const raw = l?.raw;
      if (raw) {
        const ax = id === 'left' ? [raw.axes[0], raw.axes[1]] : [raw.axes[2], raw.axes[3]];
        const m = Math.min(1, Math.hypot(ax[0] ?? 0, ax[1] ?? 0));
        dot.setAttribute('cx', (m * 100).toFixed(1));
        dot.setAttribute('cy', (100 - curve(m, profile[id]) * 100).toFixed(1));
      } else if (x) {
        dot.setAttribute('cx', (x * 100).toFixed(1));
      }
    }
    const state = host.querySelector<HTMLElement>('[data-state]');
    if (state) {
      const p = cur();
      if (!p) state.innerHTML = '';
      else if (l?.connected) state.innerHTML = `<span class="dotg"></span>Connected${l.slot ? ` · Xbox slot ${l.slot}` : ''}`;
      else state.innerHTML = '<span class="dotw"></span>Unplugged — your saved mapping loads again when it is back';
    }
  }

  function render(): void {
    if (!view) return;
    const p = cur();
    profile = p ? structuredClone(p.profile) : null;
    const tabs = view.pads
      .map((x) => `<button type="button" class="map-tab ${x.key === key ? 'on' : ''}" data-tab="${esc(x.key)}">${esc(x.name)}${x.connected ? '' : ' <em>offline</em>'}</button>`)
      .join('');
    const warn = !view.vigem_ok
      ? `<div class="map-warn">The virtual gamepad driver (ViGEmBus) was not found, so mapped input cannot reach games yet. Install ViGEmBus, then reopen Hilt.</div>`
      : '';
    host.innerHTML = `
      <div class="map-head">
        <div><h2>Mapper</h2><p class="map-sub">Click a label, then press the button or move the stick on your controller. Games see a standard Xbox pad. Hilt ignores the controller on this page, so you can test freely.</p></div>
        <label class="map-switch"><input type="checkbox" data-enabled ${view.enabled ? 'checked' : ''}><span></span>Mapper on</label>
      </div>
      ${warn}
      ${
        p && profile
          ? `<div class="map-bar"><div class="map-tabs">${tabs}</div><div class="map-status"><span data-state></span><span class="map-saved ${p.saved ? 'on' : ''}" data-saved>${p.saved ? 'Saved' : 'Default layout'}</span></div></div>
             <div class="map-hide" data-hide-row></div>
             <div class="map-learn" data-learn>Pick any label on the controller to remap it.</div>
             <div class="map-stage">${diagram(profile)}</div>
             <div class="map-cards">
               ${stickCard('Left stick', 'left', profile.left)}
               ${stickCard('Right stick', 'right', profile.right)}
               <section class="map-card"><h3>Triggers</h3>
                 ${sliderRow('Left trigger dead zone', 'lt_deadzone', profile.lt_deadzone, 0, 0.6, 0.01)}
                 ${sliderRow('Right trigger dead zone', 'rt_deadzone', profile.rt_deadzone, 0, 0.6, 0.01)}
                 <div class="map-actions"><button class="pill ghost" type="button" data-reset>Reset to default layout</button></div>
               </section>
             </div>`
          : `<div class="map-empty">No controller found yet. Plug one in and it shows up here by itself.</div>`
      }`;
    drawCurves();
    paintLive();
    void paintHide();
  }

  // The real-pad hiding switch. HidHide is a separate driver, so it is offered as an install when missing.
  async function paintHide(): Promise<void> {
    const p = cur();
    if (!p || !host.querySelector('[data-hide-row]')) return;
    let st: HideStatus = { installed: false, hidden: false };
    try {
      st = await invoke<HideStatus>('hidhide_status', { key: p.key });
    } catch {
      /* shown as not installed */
    }
    const row = host.querySelector<HTMLElement>('[data-hide-row]');
    if (disposed || !row || cur()?.key !== p.key) return;
    row.innerHTML = st.installed
      ? `<label class="map-switch"><input type="checkbox" data-hide ${p.hide ? 'checked' : ''}><span></span>Hide the real controller from games</label>
         <p>Games then see only the Xbox pad Hilt makes, never the raw controller, so nothing is doubled. Hilt shows the controller again when it closes or the mapper is switched off.</p>`
      : `<div><strong>Hide the real controller from games</strong><p>This needs HidHide, a small free driver. Hilt downloads it from its official page, checks its signature, then opens its installer for you to approve. Windows may ask for a restart.</p></div>
         <button class="pill" type="button" data-hide-install>Install HidHide</button>`;
  }

  async function refresh(force = false): Promise<void> {
    try {
      const v = await invoke<View>('mapper_get');
      if (disposed) return;
      const next = JSON.stringify([v.enabled, v.vigem_ok, v.pads.map((p) => [p.key, p.name, p.connected, p.saved, p.hide])]);
      view = v;
      if (!v.pads.some((p) => p.key === key)) key = v.pads.find((p) => p.connected)?.key ?? v.pads[0]?.key ?? '';
      if (force || next !== sig) {
        if (learning) return; // never rebuild the page under a running learn
        sig = next;
        render();
      }
    } catch (e) {
      host.innerHTML = `<div class="map-empty">Could not read the mapper: ${esc(e)}</div>`;
    }
  }

  function stopLearn(): void {
    if (learning) window.clearInterval(learning.timer);
    learning = null;
    void invoke('mapper_learn_cancel');
    host.querySelectorAll('.call.learning').forEach((n) => n.classList.remove('learning'));
  }

  function startLearn(id: string): void {
    const p = cur();
    const c = CALLS.find((x) => x.id === id);
    if (!p || !c || !p.connected) {
      notify('Plug the controller in first, then pick a label.', 'warn');
      return;
    }
    stopLearn();
    void invoke('mapper_learn_start', { key: p.key, want: c.want });
    host.querySelector(`[data-map="${id}"]`)?.classList.add('learning');
    const what = c.want === 'stick' ? 'Move the stick left and right (or up and down) on your controller' : c.want === 'trigger' ? 'Press the trigger fully on your controller' : 'Press the button on your controller';
    banner(`<strong>${esc(c.label)}</strong> ${esc(what)}. <button type="button" class="map-x" data-cancel>Cancel</button>`, 'live');
    learning = {
      id,
      timer: window.setInterval(async () => {
        const r = await invoke<Poll>('mapper_learn_poll');
        if (r.state === 'waiting') return;
        const done = r.state === 'done' ? r.source : null;
        stopLearn();
        if (done && profile) {
          profile.map[id] = done;
          const val = host.querySelector(`[data-val="${id}"]`);
          if (val) val.textContent = describe(done);
          banner(`<strong>${esc(c.label)}</strong> is now ${esc(describe(done))}. Test it on the pad above.`, 'ok');
          scheduleSave();
        } else {
          banner('Nothing was pressed. Pick the label again to retry.', 'warn');
        }
      }, 80),
    };
  }

  host.addEventListener('click', async (ev) => {
    const t = ev.target as HTMLElement;
    const tab = t.closest<HTMLElement>('[data-tab]');
    if (tab) {
      key = tab.dataset.tab!;
      render();
      return;
    }
    const inst = t.closest<HTMLButtonElement>('[data-hide-install]');
    if (inst) {
      inst.disabled = true;
      notify('Downloading HidHide. Approve its installer when it opens.');
      try {
        notify(await invoke<string>('hidhide_install'), 'ok');
      } catch (e) {
        notify(String(e), 'error');
      }
      void paintHide();
      return;
    }
    if (t.closest('[data-cancel]')) {
      stopLearn();
      banner('Cancelled. Pick any label on the controller to remap it.');
      return;
    }
    if (t.closest('[data-reset]')) {
      const p = cur();
      if (!p) return;
      try {
        await invoke('mapper_reset', { key: p.key });
        p.saved = false;
        await refresh(true);
        notify('Back to the default layout');
      } catch (e) {
        notify(String(e), 'error');
      }
      return;
    }
    const call = t.closest<HTMLElement>('[data-map]');
    if (call) startLearn(call.dataset.map!);
  });

  host.addEventListener('keydown', (ev) => {
    const t = ev.target as HTMLElement;
    if (ev.key === 'Escape' && learning) {
      stopLearn();
      banner('Cancelled. Pick any label on the controller to remap it.');
    } else if ((ev.key === 'Enter' || ev.key === ' ') && t.matches?.('[data-map]')) {
      ev.preventDefault();
      startLearn(t.dataset.map!);
    }
  });

  host.addEventListener('input', (ev) => {
    const t = ev.target as HTMLInputElement;
    if (!profile) return;
    if (t.dataset.set) {
      const v = Number(t.value);
      const path = t.dataset.set.split('.');
      if (path.length === 2) (profile as any)[path[0]!][path[1]!] = v;
      else (profile as any)[path[0]!] = v;
      const out = host.querySelector<HTMLOutputElement>(`[data-out="${t.dataset.set}"]`);
      if (out) out.textContent = v.toFixed(2);
      drawCurves();
      scheduleSave();
    }
  });

  host.addEventListener('change', async (ev) => {
    const t = ev.target as HTMLInputElement;
    if (t.dataset.chk && profile) {
      const [side, field] = t.dataset.chk.split('.');
      (profile as any)[side!][field!] = t.checked;
      scheduleSave();
    } else if (t.hasAttribute('data-hide')) {
      const p = cur();
      if (!p) return;
      try {
        const r = await invoke<HideResult>('hidhide_set', { key: p.key, on: t.checked });
        notify(t.checked ? (r.applied_now ? 'Real controller hidden. Games see only the Xbox pad' : 'Hiding is set. Unplug and replug the controller to finish') : 'Real controller visible to games again', 'ok');
      } catch (e) {
        t.checked = !t.checked;
        notify(String(e), 'error');
      }
      await refresh(true);
    } else if (t.hasAttribute('data-enabled')) {
      try {
        await invoke('mapper_set_enabled', { on: t.checked });
        notify(t.checked ? 'Mapper on' : 'Mapper off — games see the controller as it is');
        await refresh(true);
      } catch (e) {
        notify(String(e), 'error');
      }
    }
  });

  unlisten.push(
    await listen<Live[]>('mapper-live', (e) => {
      live = e.payload;
      paintLive();
    }),
    await listen<{ kind: string; name: string }>('mapper-event', (e) => {
      if (e.payload.kind === 'reconnected') notify(`${e.payload.name} is back — saved mapping loaded`, 'ok');
      else if (e.payload.kind === 'disconnected') notify(`${e.payload.name} unplugged — games keep their pad`, 'warn');
      void refresh();
    }),
  );
  try {
    live = await invoke<Live[]>('mapper_live');
  } catch {
    /* the first event fills it in */
  }
  await refresh(true);
  const poll = window.setInterval(() => void refresh(), 1500);
  return () => {
    disposed = true;
    release();
    window.clearInterval(poll);
    window.clearTimeout(saveTimer);
    stopLearn();
    unlisten.forEach((u) => u());
  };
}

