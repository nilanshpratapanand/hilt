import { getCurrentWindow } from '@tauri-apps/api/window';
import { api, type Art, type GameView, type Overview } from './api';
import { controllerStatus, rescanControllers, trackPads, type ControllerState } from './controllers';
import { icon } from './icons';
import { onPad, onPadCount, padCount, type PadAction } from './padinput';
import { play } from './sfx';
import { keyboardOpen, openKeyboard, padKeysHandle } from './padkeys';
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
let poll = 0;
let wasFullscreen = false;
let unsubPad: (() => void) | null = null;
let controllerGone = false;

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
  onPadCount((n) => {
    if (!root) return;
    const gone = n === 0;
    if (gone === controllerGone) return;
    controllerGone = gone;
    if (gone) deps.toast('Controller disconnected. Plug it back in, or use the keyboard.', 'warn');
    else deps.toast('Controller connected');
    draw();
  });
}

let query = '';
let searchBox: HTMLInputElement | null = null;

/** Opens the on-screen keyboard on a hidden box and filters the library as it is typed into. */
function openSearch() {
  if (!root || screen !== 'library') return;
  searchBox = document.createElement('input');
  searchBox.type = 'search';
  searchBox.placeholder = 'Search games';
  searchBox.value = query;
  searchBox.style.cssText = 'position:fixed;opacity:0;pointer-events:none;left:-999px';
  root.appendChild(searchBox);
  const box = searchBox;
  box.addEventListener('input', () => {
    query = box.value;
    draw();
  });
  openKeyboard(box);
}

function onPadAction(a: PadAction) {
  if (padKeysHandle(a)) {
    if (!keyboardOpen() && searchBox) {
      searchBox.remove();
      searchBox = null;
      root?.querySelector<HTMLElement>('[data-bp="search"]')?.focus();
    }
    return;
  }
  if (a === 'y' && screen === 'library') return openSearch();
  if (a === 'lb') switchTab(-1);
  else if (a === 'rb') switchTab(1);
  else if (a === 'up' || a === 'down' || a === 'left' || a === 'right' || a === 'a' || a === 'b') press(a);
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
  controllerGone = false;
  unsubPad = onPad(onPadAction);
  poll = window.setInterval(() => void refreshPads(), 2500);
  void refreshPads();
}

export async function closeBigPicture() {
  if (!root) return;
  unsubPad?.();
  unsubPad = null;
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
    const q = query.trim().toLowerCase();
    const shown = q ? games.filter((g) => g.name.toLowerCase().includes(q)) : games;
    body = `<h1>Library</h1><button class="bp-search" data-bp="search">${icon('search', 22)}<span>${
      query ? esc(query) : 'Search games'
    }</span><kbd>Y</kbd></button>${
      shown.length
        ? `<div class="bp-grid">${shown
            .map(
              (g) => `<button class="bp-card" data-bp="game" data-id="${esc(g.id)}">
          <span class="bp-card-art" data-art="${esc(g.id)}"><span class="bp-mono">${esc(g.name.slice(0, 1).toUpperCase())}</span></span>
          <span class="bp-card-name">${esc(g.name)}</span>
          <span class="bp-card-sub">${g.mods} mod${g.mods === 1 ? '' : 's'} · ${g.enabled} on</span>
        </button>`,
            )
            .join('')}</div>`
        : `<p class="bp-empty">${games.length ? 'No game matches that search.' : 'No games yet. Add a game in desktop mode, then come back.'}</p>`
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
      <p class="bp-empty">${padCount() ? `${padCount()} pad${padCount() > 1 ? 's' : ''} reaching Hilt.` : 'No pad is reaching Hilt yet. Plug one in, or rescan.'}</p>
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
  if (best) {
    focusEl(best);
    play('move');
  }
}

function press(act: Dir | 'a' | 'b') {
  if (act === 'a') {
    const el = current();
    if (el) {
      play(el.dataset.bp === 'play' ? 'press' : el.dataset.bp === 'rail' ? 'nav' : 'tap');
      activate(el);
    }
  } else if (act === 'b') {
    play('close');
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
  } else if (kind === 'search') {
    openSearch();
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

function switchTab(step: number) {
  const order: Screen[] = ['library', 'controllers'];
  const i = Math.max(0, order.indexOf(screen === 'game' ? 'library' : screen));
  screen = order[(i + step + order.length) % order.length];
  if (screen === 'controllers') void refreshPads();
  draw();
}
