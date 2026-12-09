import { invoke } from '@tauri-apps/api/core';
import { icon } from './icons';
import './controllers.css';
import { mountMapper } from './mapper';

export type Pad = { id: number; name: string; xbox: boolean };
export type ControllerState = {
  pads: Pad[];
  xinput: boolean[];
  engine_installed: boolean;
  engine_running: boolean;
  engine_dir: string;
  bus_installed: boolean;
};

const esc = (s: unknown) =>
  String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[c]!);

// Pads seen since Hilt opened, by name. One that goes missing is reported until it is back or dismissed.
const seen = new Map<string, number>();
let lost: string[] = [];
let timer = 0;
let disposeMapper: (() => void) | null = null;

export function controllerStatus(): Promise<ControllerState> {
  return invoke<ControllerState>('controllers_status');
}

export function rescanControllers(): Promise<void> {
  return invoke<void>('controllers_rescan');
}

/** Updates the set of lost pads from a fresh read and returns the names that are missing now. */
// The virtual Xbox pad Hilt makes is not a real controller, and Windows' joystick list drops it for a moment now and then.
const isVirtual = (name: string) => name.includes('virtual, sent by Hilt');
// A pad only counts as lost after it has been missing for this many reads in a row, so one missed read never raises the warning.
const MISSING_READS = 4;
const missing = new Map<string, number>();

export function trackPads(state: ControllerState): string[] {
  const now = new Map<string, number>();
  for (const p of state.pads) if (!isVirtual(p.name)) now.set(p.name, (now.get(p.name) ?? 0) + 1);
  for (const [name, count] of now) seen.set(name, Math.max(seen.get(name) ?? 0, count));
  for (const [name, count] of seen) {
    if ((now.get(name) ?? 0) < count) missing.set(name, (missing.get(name) ?? 0) + 1);
    else missing.delete(name);
  }
  lost = [...seen.keys()].filter((name) => (missing.get(name) ?? 0) >= MISSING_READS);
  return lost;
}

function dismissLost(state: ControllerState) {
  seen.clear();
  missing.clear();
  for (const p of state.pads) if (!isVirtual(p.name)) seen.set(p.name, (seen.get(p.name) ?? 0) + 1);
  lost = [];
}

function view(state: ControllerState): string {
  const slots = [0, 1, 2, 3]
    .map((i) => `<span class="ctl-slot ${state.xinput[i] ? 'on' : ''}" title="XInput slot ${i + 1}">${i + 1}</span>`)
    .join('');
  const pads = state.pads.length
    ? state.pads
        .map(
          (p) => `<li class="ctl-pad" data-pad-id="${p.id}">
        <span class="ctl-pad-ic">${icon('gamepad', 22)}</span>
        <span class="ctl-pad-name">${esc(p.name || 'Game controller')}</span>
        <span class="ctl-tag ${p.xbox ? 'xbox' : ''}">${p.xbox ? 'Xbox / XInput' : 'DirectInput'}</span>
      </li>`,
        )
        .join('')
    : '<li class="ctl-empty">No controller detected. Plug one in, or press Rescan.</li>';
  const banner = lost.length
    ? `<div class="ctl-banner" role="alert" data-ctl-banner>
        ${icon('warn', 20)}<div><strong>Controller lost</strong><span>${lost.map(esc).join(', ')} stopped responding. Replug it; the mapper loads your saved mapping again by itself.</span></div>
        <button class="pill primary" type="button" data-ctl="rescan">Rescan</button>
        <button class="pill ghost" type="button" data-ctl="dismiss">Dismiss</button>
      </div>`
    : '';
  return `
    ${banner}
    <div class="ctl-grid">
      <section class="card ctl-card">
        <header><h2>Connected</h2><div class="ctl-slots" aria-label="XInput slots">${slots}</div></header>
        <ul class="ctl-pads">${pads}</ul>
        <div class="ctl-actions">
          <button class="pill dark" type="button" data-ctl="rescan">Rescan controllers</button>
        </div>
      </section>
    </div>`;
}

export async function mountControllers(notify: (msg: string, kind?: 'ok' | 'warn' | 'error') => void) {
  const main = document.querySelector<HTMLElement>('#main')!;
  stopControllers();
  main.innerHTML =
    '<section class="ctl-page" data-controllers-page><h1>Controllers</h1><div data-ctl-status><div class="card">Looking for controllers…</div></div><section class="card map-wrap" data-mapper-host></section></section>';
  const page = main.querySelector<HTMLElement>('[data-controllers-page]')!;
  const statusBox = page.querySelector<HTMLElement>('[data-ctl-status]')!;
  void mountMapper(page.querySelector<HTMLElement>('[data-mapper-host]')!, notify).then((d) => {
    if (page.isConnected) disposeMapper = d;
    else d();
  });
  let last: ControllerState | null = null;
  let busy = false;

  const refresh = async () => {
    if (busy || !page.isConnected) return;
    busy = true;
    try {
      last = await controllerStatus();
      trackPads(last);
      statusBox.innerHTML = view(last);
    } catch (e) {
      statusBox.innerHTML = `<div class="card">Could not read controllers: ${esc(e)}</div>`;
    } finally {
      busy = false;
    }
  };

  page.addEventListener('click', async (ev) => {
    const el = (ev.target as HTMLElement).closest<HTMLElement>('[data-ctl]');
    if (!el) return;
    const action = el.dataset.ctl;
    try {
      if (action === 'rescan') {
        el.setAttribute('disabled', '');
        await rescanControllers();
        await new Promise((r) => setTimeout(r, 1200));
        notify('Asked Windows to look for controllers again');
      } else if (action === 'dismiss' && last) {
        dismissLost(last);
      } else if (action === 'open') {
        await invoke('controllers_open_engine');
      }
    } catch (e) {
      notify(String(e), 'error');
    }
    busy = false;
    void refresh();
  });

  await refresh();
  timer = window.setInterval(() => {
    if (!page.isConnected) return stopControllers();
    void refresh();
  }, 2000);
}

export function stopControllers() {
  if (timer) window.clearInterval(timer);
  timer = 0;
  disposeMapper?.();
  disposeMapper = null;
}
