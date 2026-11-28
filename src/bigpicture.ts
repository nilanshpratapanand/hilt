import { getCurrentWindow } from '@tauri-apps/api/window';
import { api, type Art, type GameView, type Overview } from './api';
import { controllerStatus, rescanControllers, trackPads, type ControllerState } from './controllers';
import { icon } from './icons';
import './bigpicture.css';

/** What Big Picture needs from the rest of the app. */
export type BigPictureDeps = {
  overview: () => Overview;
  art: (id: string) => Promise<Art>;
  refresh: () => Promise<void>;
  toast: (msg: string, kind?: 'ok' | 'warn' | 'error') => void;
};

type Screen = 'library' | 'game' | 'controllers';
type Dir = 'up' | 'down' | 'left' | 'right';

const esc = (s: unknown) =>
  String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[c]!);

let deps: BigPictureDeps;
let root: HTMLElement | null = null;
let screen: Screen = 'library';
let gameId = '';
let game: GameView | null = null;
let pads: ControllerState | null = null;
let lostNames: string[] = [];
let raf = 0;
let poll = 0;
let wasFullscreen = false;
const heldSince = new Map<string, number>();
const lastPress = new Map<string, number>();
let prevButtons: boolean[] = [];
let controllerGone = false;
let browserPads = 0; // pads the web view itself can see (what actually drives navigation)

export function bigPictureOpen(): boolean {
  return !!root;
}

export function initBigPicture(d: BigPictureDeps) {
  deps = d;
  window.addEventListener('keydown', (e) => {
    if (e.key === 'F11') {
      e.preventDefault();
      void (root ? closeBigPicture() : openBigPicture());
      return;
    }
    if (!root) return;
    const map: Record<string, Dir | 'a' | 'b'> = {
      ArrowUp: 'up', ArrowDown: 'down', ArrowLeft: 'left', ArrowRight: 'right', Enter: 'a', ' ': 'a', Escape: 'b', Backspace: 'b',
    };
    const act = map[e.key];
    if (!act) return;
    e.preventDefault();
    press(act);
  });
  window.addEventListener('gamepaddisconnected', () => {
    if (!root) return;
    controllerGone = true;
    deps.toast('Controller disconnected. Plug it back in, or use the keyboard.', 'warn');
    draw();
  });
  window.addEventListener('gamepadconnected', () => {
    if (!root) return;
    controllerGone = false;
    deps.toast('Controller connected');
    draw();
  });
}

export async function openBigPicture() {
  if (root) return;
  root = document.createElement('div');
  root.className = 'bp';
  root.setAttribute('role', 'application');
  root.setAttribute('aria-label', 'Hilt Big Picture');
  document.body.appendChild(root);
  screen = 'library';
  try {
    const win = getCurrentWindow();
    wasFullscreen = await win.isFullscreen();
    if (!wasFullscreen) await win.setFullscreen(true);
  } catch { /* full screen is a nicety; the layer still covers the window */ }
  root.addEventListener('click', (e) => {
    const el = (e.target as HTMLElement).closest<HTMLElement>('[data-bp]');
    if (el) {
      focusEl(el);
      activate(el);
    }
  });
  draw();
  loop();
  poll = window.setInterval(() => void refreshPads(), 2500);
  void refreshPads();
}

export async function closeBigPicture() {
  if (!root) return;
  cancelAnimationFrame(raf);
  window.clearInterval(poll);
  root.remove();
  root = null;
  game = null;
  try {
    if (!wasFullscreen) await getCurrentWindow().setFullscreen(false);
  } catch { /* ignore */ }
}

// ---------------- drawing ----------------

function draw(keep?: string) {
  if (!root) return;
  const games = deps.overview().games;
  const rail = (id: Screen | 'exit', ic: Parameters<typeof icon>[0], label: string) =>
    `<button class="bp-rail-item ${screen === id ? 'on' : ''}" data-bp="rail" data-go="${id}">${icon(ic, 30)}<span>${label}</span></button>`;
  let body = '';
  if (screen === 'library') {
    body = `<h1>Library</h1>${
      games.length
        ? `<div class="bp-grid">${games
            .map(
              (g) => `<button class="bp-card" data-bp="game" data-id="${esc(g.id)}">
          <span class="bp-card-art" data-art="${esc(g.id)}"><span class="bp-mono">${esc(g.name.slice(0, 1).toUpperCase())}</span></span>
          <span class="bp-card-name">${esc(g.name)}</span>
          <span class="bp-card-sub">${g.mods} mod${g.mods === 1 ? '' : 's'} · ${g.enabled} on</span>
        </button>`,
            )
            .join('')}</div>`
        : '<p class="bp-empty">No games yet. Add a game in desktop mode, then come back.</p>'
    }`;
  } else if (screen === 'game') {
    const g = games.find((x) => x.id === gameId);
    const running = game?.running ?? false;
    body = `<div class="bp-hero" data-hero="${esc(gameId)}"></div>
      <div class="bp-game">
        <h1>${esc(g?.name ?? game?.name ?? 'Game')}</h1>
        <div class="bp-actions">
          <button class="bp-btn primary" data-bp="play">${icon('play', 28)}<span>${running ? 'Stop' : 'Play'}</span></button>
        </div>
        <h2>Mods</h2>
        ${
          game
            ? game.mods.length
              ? `<ul class="bp-mods">${game.mods
                  .map(
                    (m) => `<li><button class="bp-mod ${m.enabled ? 'on' : ''}" data-bp="mod" data-mod="${esc(m.id)}">
                <span class="bp-switch" aria-hidden="true"></span><span class="bp-mod-name">${esc(m.name)}</span>
                <span class="bp-mod-kind">${esc(m.kind_label)}</span></button></li>`,
                  )
                  .join('')}</ul>`
              : '<p class="bp-empty">No mods for this game yet.</p>'
            : '<p class="bp-empty">Loading…</p>'
        }
      </div>`;
  } else {
    const lost = lostNames.length
      ? `<div class="bp-banner" role="alert">${icon('warn', 28)}<div><strong>Controller lost</strong><span>${lostNames.map(esc).join(', ')}. Replug it, then rescan.</span></div></div>`
      : '';
    body = `<h1>Controllers</h1>${lost}
      <ul class="bp-pads">${
        pads?.pads.length
          ? pads.pads
              .map((p) => `<li class="bp-pad">${icon('gamepad', 30)}<span>${esc(p.name || 'Game controller')}</span><em>${p.xbox ? 'Xbox' : 'DirectInput'}</em></li>`)
              .join('')
          : '<li class="bp-empty">No controller detected.</li>'
      }</ul>
      <p class="bp-empty">${browserPads ? `${browserPads} pad${browserPads > 1 ? 's' : ''} reaching Hilt. Press a button on the pad to use it.` : 'No pad is reaching Hilt yet. Press a button on the pad; Windows only shares it with an app after the first press.'}</p>
      <div class="bp-actions"><button class="bp-btn" data-bp="rescan">${icon('refresh', 26)}<span>Rescan controllers</span></button></div>`;
  }
  root.innerHTML = `
    <aside class="bp-rail">
      <div class="bp-brand">hilt<small>Big Picture</small></div>
      ${rail('library', 'library', 'Library')}
      ${rail('controllers', 'gamepad', 'Controllers')}
      <span class="grow"></span>
      ${rail('exit', 'x', 'Exit')}
    </aside>
    <main class="bp-main ${screen}">${body}</main>
    <footer class="bp-hints">
      ${controllerGone ? `<span class="bp-gone">${icon('warn', 18)} No controller</span>` : ''}
      <span><kbd>A</kbd> Select</span><span><kbd>B</kbd> Back</span><span><kbd>↑↓←→</kbd> Move</span>
    </footer>`;
  void paintArt();
  const target = (keep && root.querySelector<HTMLElement>(`[data-bp][data-id="${CSS.escape(keep)}"],[data-bp][data-mod="${CSS.escape(keep)}"]`)) ||
    root.querySelector<HTMLElement>(screen === 'game' ? '[data-bp="play"]' : screen === 'library' ? '[data-bp="game"]' : '[data-bp="rescan"]') ||
    root.querySelector<HTMLElement>('[data-bp]');
  if (target) focusEl(target);
}

async function paintArt() {
  if (!root) return;
  const jobs: Promise<void>[] = [];
  root.querySelectorAll<HTMLElement>('[data-art]').forEach((el) => {
    jobs.push(
      deps.art(el.dataset.art!).then((a) => {
        const url = a.cover || a.header || a.wallpaper;
        if (url && el.isConnected) {
          el.style.backgroundImage = `url('${url}')`;
          el.classList.add('has-art');
        }
      }),
    );
  });
  root.querySelectorAll<HTMLElement>('[data-hero]').forEach((el) => {
    jobs.push(
      deps.art(el.dataset.hero!).then((a) => {
        const url = a.wallpaper || a.header || a.cover;
        if (url && el.isConnected) el.style.backgroundImage = `url('${url}')`;
      }),
    );
  });
  await Promise.all(jobs);
}

// ---------------- focus and input ----------------

function focusables(): HTMLElement[] {
  return root ? Array.from(root.querySelectorAll<HTMLElement>('[data-bp]')) : [];
}

function focusEl(el: HTMLElement) {
  root?.querySelectorAll('.focus').forEach((x) => x.classList.remove('focus'));
  el.classList.add('focus');
  el.focus({ preventScroll: true });
  el.scrollIntoView({ block: 'nearest', inline: 'nearest', behavior: 'smooth' });
}

function current(): HTMLElement | null {
  return root?.querySelector<HTMLElement>('.focus') ?? null;
}

function move(dir: Dir) {
  const from = current();
  const all = focusables();
  if (!from) return all[0] && focusEl(all[0]);
  const a = from.getBoundingClientRect();
  const ax = a.left + a.width / 2;
  const ay = a.top + a.height / 2;
  let best: HTMLElement | null = null;
  let bestScore = Infinity;
  for (const el of all) {
    if (el === from) continue;
    const r = el.getBoundingClientRect();
    const dx = r.left + r.width / 2 - ax;
    const dy = r.top + r.height / 2 - ay;
    const along = dir === 'left' ? -dx : dir === 'right' ? dx : dir === 'up' ? -dy : dy;
    const across = dir === 'left' || dir === 'right' ? Math.abs(dy) : Math.abs(dx);
    if (along <= 4) continue;
    const score = along + across * 2.2;
    if (score < bestScore) {
      bestScore = score;
      best = el;
    }
  }
  if (best) focusEl(best);
}

function press(act: Dir | 'a' | 'b') {
  if (act === 'a') {
    const el = current();
    if (el) activate(el);
  } else if (act === 'b') {
    back();
  } else {
    move(act);
  }
}

function back() {
  if (screen === 'game' || screen === 'controllers') {
    screen = 'library';
    draw(screen === 'library' ? gameId : undefined);
  } else {
    void closeBigPicture();
  }
}

function activate(el: HTMLElement) {
  const kind = el.dataset.bp;
  if (kind === 'rail') {
    const go = el.dataset.go as Screen | 'exit';
    if (go === 'exit') return void closeBigPicture();
    screen = go;
    if (go === 'controllers') void refreshPads();
    draw();
  } else if (kind === 'game') {
    gameId = el.dataset.id!;
    game = null;
    screen = 'game';
    draw();
    void api.gameView(gameId).then((v) => {
      if (root && screen === 'game' && gameId === v.id) {
        game = v;
        draw();
      }
    });
  } else if (kind === 'play') {
    void playOrStop();
  } else if (kind === 'mod') {
    const id = el.dataset.mod!;
    const mod = game?.mods.find((m) => m.id === id);
    if (!game || !mod) return;
    void api
      .setModEnabled(gameId, id, !mod.enabled)
      .then((v) => {
        game = v;
        draw(id);
        void deps.refresh();
      })
      .catch((e) => deps.toast(String(e), 'error'));
  } else if (kind === 'rescan') {
    void rescanControllers()
      .then(() => new Promise((r) => setTimeout(r, 1200)))
      .then(refreshPads)
      .catch((e) => deps.toast(String(e), 'error'));
  }
}

async function playOrStop() {
  if (!game) return;
  try {
    if (game.running) await api.stopGame(gameId);
    else {
      await api.launchGame(gameId);
      deps.toast('Launching ' + game.name);
    }
    game = await api.gameView(gameId);
    if (root && screen === 'game') draw();
  } catch (e) {
    deps.toast(String(e), 'error');
  }
}

async function refreshPads() {
  if (!root) return;
  try {
    pads = await controllerStatus();
    lostNames = trackPads(pads);
    if (screen === 'controllers') draw();
  } catch { /* keep the last read */ }
}

// Gamepad API: buttons 0 A, 1 B, 12-15 D-pad, left stick; repeats while held.
function loop() {
  raf = requestAnimationFrame(loop);
  const now = performance.now();
  // x360ce can expose several virtual pads (Controller 1 idle, Controller 2 real), so read every connected
  // pad and combine them instead of trusting the first one.
  const live = Array.from(navigator.getGamepads?.() ?? []).filter((p): p is Gamepad => !!p && p.connected);
  if (live.length !== browserPads) {
    browserPads = live.length;
    if (screen === 'controllers') draw();
  }
  if (!live.length) {
    prevButtons = [];
    return;
  }
  const pad = {
    buttons: Array.from({ length: 17 }, (_, i) => ({ pressed: live.some((p) => !!p.buttons[i]?.pressed) })),
    axes: [0, 1].map((i) => live.map((p) => p.axes[i] ?? 0).reduce((a, v) => (Math.abs(v) > Math.abs(a) ? v : a), 0)),
  };
  const down = (name: string, isDown: boolean, act: Dir | 'a' | 'b', repeat: boolean) => {
    if (!isDown) {
      heldSince.delete(name);
      return;
    }
    const since = heldSince.get(name);
    if (since === undefined) {
      heldSince.set(name, now);
      lastPress.set(name, now);
      press(act);
    } else if (repeat && now - since > 380 && now - (lastPress.get(name) ?? 0) > 110) {
      lastPress.set(name, now);
      press(act);
    }
  };
  const b = pad.buttons.map((x) => x.pressed);
  const [lx, ly] = [pad.axes[0] ?? 0, pad.axes[1] ?? 0];
  down('a', !!b[0], 'a', false);
  down('b', !!b[1], 'b', false);
  down('up', !!b[12] || ly < -0.6, 'up', true);
  down('down', !!b[13] || ly > 0.6, 'down', true);
  down('left', !!b[14] || lx < -0.6, 'left', true);
  down('right', !!b[15] || lx > 0.6, 'right', true);
  // Bumpers switch between Library and Controllers.
  if (b[4] && !prevButtons[4]) switchTab(-1);
  if (b[5] && !prevButtons[5]) switchTab(1);
  prevButtons = b;
}

function switchTab(step: number) {
  const order: Screen[] = ['library', 'controllers'];
  const i = Math.max(0, order.indexOf(screen === 'game' ? 'library' : screen));
  screen = order[(i + step + order.length) % order.length];
  if (screen === 'controllers') void refreshPads();
  draw();
}
