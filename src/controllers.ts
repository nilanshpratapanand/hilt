import { invoke } from '@tauri-apps/api/core';
import { icon } from './icons';
import './controllers.css';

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

export function controllerStatus(): Promise<ControllerState> {
  return invoke<ControllerState>('controllers_status');
}

export function rescanControllers(): Promise<void> {
  return invoke<void>('controllers_rescan');
}

/** Updates the set of lost pads from a fresh read and returns the names that are missing now. */
export function trackPads(state: ControllerState): string[] {
  const now = new Map<string, number>();
  for (const p of state.pads) now.set(p.name, (now.get(p.name) ?? 0) + 1);
  for (const [name, count] of now) seen.set(name, Math.max(seen.get(name) ?? 0, count));
  lost = [...seen.entries()].filter(([name, count]) => (now.get(name) ?? 0) < count).map(([name]) => name);
  return lost;
}

function dismissLost(state: ControllerState) {
  seen.clear();
  for (const p of state.pads) seen.set(p.name, (seen.get(p.name) ?? 0) + 1);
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
        ${icon('warn', 20)}<div><strong>Controller lost</strong><span>${lost.map(esc).join(', ')} stopped responding. Replug it, then rescan.</span></div>
        <button class="pill primary" type="button" data-ctl="rescan">Rescan</button>
        <button class="pill ghost" type="button" data-ctl="dismiss">Dismiss</button>
      </div>`
    : '';
  const engine = !state.engine_installed
    ? '<span class="ctl-pillstate warn">Not installed</span>'
    : state.engine_running
      ? '<span class="ctl-pillstate ok">Running</span>'
      : '<span class="ctl-pillstate">Installed</span>';
  return `
    <h1>Controllers</h1>
    ${banner}
    <div class="ctl-grid">
      <section class="card ctl-card">
        <header><h2>Connected</h2><div class="ctl-slots" aria-label="XInput slots">${slots}</div></header>
        <ul class="ctl-pads">${pads}</ul>
        <div class="ctl-actions">
          <button class="pill dark" type="button" data-ctl="rescan">Rescan controllers</button>
        </div>
      </section>
      <section class="card ctl-card">
        <header><h2>Controller engine</h2>${engine}</header>
        <p class="ctl-note">Maps any controller to an Xbox pad for games that only understand Xbox pads. Hilt ships a patched build of x360ce that reopens a pad after it is unplugged and plugged back in mid-game.</p>
        <dl class="ctl-facts">
          <div><dt>Virtual gamepad bus</dt><dd class="${state.bus_installed ? 'ok' : 'warn'}">${state.bus_installed ? 'Installed' : 'Not found'}</dd></div>
          <div><dt>Engine folder</dt><dd class="ctl-path">${esc(state.engine_dir)}</dd></div>
        </dl>
        <div class="ctl-actions">
          <button class="pill primary" type="button" data-ctl="open" ${state.engine_installed ? '' : 'disabled'}>Open x360ce</button>
        </div>
      </section>
    </div>`;
}

export async function mountControllers(notify: (msg: string, kind?: 'ok' | 'warn' | 'error') => void) {
  const main = document.querySelector<HTMLElement>('#main')!;
  stopControllers();
  main.innerHTML = '<section class="ctl-page" data-controllers-page><h1>Controllers</h1><div class="card">Looking for controllers…</div></section>';
  const page = main.querySelector<HTMLElement>('[data-controllers-page]')!;
  let last: ControllerState | null = null;
  let busy = false;

  const refresh = async () => {
    if (busy || !page.isConnected) return;
    busy = true;
    try {
      last = await controllerStatus();
      trackPads(last);
      page.innerHTML = view(last);
    } catch (e) {
      page.innerHTML = `<h1>Controllers</h1><div class="card">Could not read controllers: ${esc(e)}</div>`;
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
}
