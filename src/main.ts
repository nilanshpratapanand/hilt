import '@fontsource-variable/plus-jakarta-sans';
import './styles.css';
import { captureDownload, downloadQuery, initDownloads, mountDownloads, refreshDownloads } from './downloads';
import { assistQuery, mountAssist, searchGameAcrossCollections } from './assist-library';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { getCurrentWebview } from '@tauri-apps/api/webview';
import { listen } from '@tauri-apps/api/event';
import { open } from '@tauri-apps/plugin-dialog';
import { api, type Art, type CheatRow, type CheatState, type Detected, type DetectSource, type Engine, type FoundArchive, type GameView, type Group, type ModView, type Overview, type ReshadeView } from './api';
import { icon, mark, type IconName } from './icons';
import { initMarket, installReshade, marketClick, marketHtml } from './looks-market';
import './cheat-reports.css';
import './motion.css';
import { initSfx, play, setMuted, sfxMuted } from './sfx';

// ---------------- state ----------------

type Page = { kind: 'library' } | { kind: 'assist' } | { kind: 'downloads' } | { kind: 'game'; id: string };

const S = {
  overview: { games: [], selected: null } as Overview,
  page: { kind: 'library' } as Page,
  history: [] as Page[],
  future: [] as Page[],
  view: null as GameView | null,
  art: {} as Record<string, Art>,
  fluffy: [] as FoundArchive[],
  detected: null as Detected[] | null,
  detecting: false,
  selectedMod: null as string | null,
  search: '',
  libraryQuery: '',
  libraryFilter: 'all',
  collapsed: new Set<string>(),
  busy: new Set<string>(),
  tab: 'mods' as 'mods' | 'cheats' | 'looks',
  pickedTab: false,
  looks: null as ReshadeView | null,
  cheats: null as CheatState | null,
  cheatsFor: null as string | null,
};

const $ = <T extends HTMLElement = HTMLElement>(sel: string) => document.querySelector(sel) as T;

function h(s: unknown): string {
  return String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[c]!);
}

function errText(e: unknown): string {
  return typeof e === 'string' ? e : e instanceof Error ? e.message : JSON.stringify(e);
}

// ---------------- toasts, menus, modals ----------------

function toast(msg: string, kind: 'ok' | 'warn' | 'error' = 'ok') {
  const el = document.createElement('div');
  el.className = `toast ${kind}`;
  play(kind === 'error' ? 'error' : 'ok');
  const ic: IconName = kind === 'ok' ? 'ok' : kind === 'warn' ? 'warn' : 'no';
  el.innerHTML = `${icon(ic, 18)}<span>${h(msg)}</span>`;
  $('#toasts').appendChild(el);
  requestAnimationFrame(() => el.classList.add('in'));
  setTimeout(() => {
    el.classList.remove('in');
    setTimeout(() => el.remove(), 250);
  }, kind === 'error' ? 6500 : 3500);
}

interface MenuItem {
  label: string;
  icon: IconName;
  run: () => void;
  danger?: boolean;
}

function showMenu(anchor: HTMLElement, items: MenuItem[]) {
  const root = $('#menu-root');
  const r = anchor.getBoundingClientRect();
  root.innerHTML = `<div class="menu" style="top:${r.bottom + 8}px;left:${Math.min(r.left, window.innerWidth - 250)}px">
    ${items.map((it, i) => `<button class="menu-item ${it.danger ? 'danger' : ''}" data-i="${i}">${icon(it.icon, 16)}${h(it.label)}</button>`).join('')}
  </div>`;
  root.classList.add('open');
  play('open');
  const close = () => {
    root.classList.remove('open');
    root.innerHTML = '';
    document.removeEventListener('mousedown', onDown, true);
  };
  const onDown = (e: MouseEvent) => {
    const btn = (e.target as HTMLElement).closest<HTMLElement>('.menu-item');
    if (btn) {
      e.preventDefault();
      const it = items[Number(btn.dataset.i)];
      close();
      it.run();
    } else if (!(e.target as HTMLElement).closest('.menu')) {
      close();
    }
  };
  setTimeout(() => document.addEventListener('mousedown', onDown, true));
}

interface ModalAction {
  label: string;
  value: string;
  style?: 'primary' | 'danger' | 'ghost';
}

function modal(title: string, body: string, actions: ModalAction[]): Promise<{ value: string; form: HTMLElement } | null> {
  return new Promise((resolve) => {
    const root = $('#modal-root');
    root.innerHTML = `<div class="modal-backdrop"></div>
      <div class="modal" role="dialog" aria-label="${h(title)}">
        <div class="modal-head"><h2>${h(title)}</h2><button class="icon-btn ghost" data-m="__close">${icon('x', 18)}</button></div>
        <div class="modal-body">${body}</div>
        <div class="modal-actions">${actions
          .map((a) => `<button class="pill ${a.style ?? 'ghost'}" data-m="${h(a.value)}">${h(a.label)}</button>`)
          .join('')}</div>
      </div>`;
    root.classList.add('open');
    play('open');
    const done = (v: string | null) => {
      if (v === null || v === '__close' || v === 'cancel') play('close');
      const form = root.querySelector<HTMLElement>('.modal-body')!;
      root.classList.remove('open');
      setTimeout(() => {
        if (root.querySelector('.modal-body') === form && !root.classList.contains('open')) root.innerHTML = '';
      }, 150);
      document.removeEventListener('keydown', onKey);
      resolve(v === null || v === '__close' ? null : { value: v, form });
    };
    const onKey = (e: KeyboardEvent) => e.key === 'Escape' && done(null);
    document.addEventListener('keydown', onKey);
    root.querySelector('.modal-backdrop')!.addEventListener('click', () => done(null));
    root.querySelectorAll<HTMLElement>('[data-m]').forEach((b) => b.addEventListener('click', () => done(b.dataset.m!)));
  });
}

// ---------------- navigation ----------------

function samePage(a: Page, b: Page) {
  return a.kind === b.kind && (a.kind !== 'game' || (b.kind === 'game' && a.id === b.id));
}

async function go(p: Page, push = true) {
  if (push && !samePage(p, S.page)) {
    S.history.push(S.page);
    S.future = [];
  }
  S.page = p;
  S.selectedMod = null;
  enter = true;
  if (p.kind === 'game') {
    await api.selectGame(p.id).catch(() => {});
    await loadGame(p.id);
  } else {
    S.view = null;
    render();
  }
}

async function loadOverview() {
  S.overview = await api.overview();
}

async function loadGame(id: string) {
  try {
    const [view, fluffy, cheats, looks] = await Promise.all([
      api.gameView(id),
      api.fluffyArchives(id),
      api.cheatState(id).catch(() => null),
      api.reshadeState(id).catch(() => null),
    ]);
    if (S.page.kind !== 'game' || S.page.id !== id) return;
    S.view = view;
    S.looks = looks;
    S.fluffy = fluffy;
    if (S.cheatsFor !== id) {
      // First time on this game: open the Cheats tab if this game has cheats.
      S.tab = cheats?.supported ? 'cheats' : 'mods';
      S.cheatsFor = id;
      S.pickedTab = false;
    }
    S.cheats = cheats;
    if (!S.art[id]) S.art[id] = await api.gameArt(id).catch(() => ({ wallpaper: null, logo: null, cover: null, header: null }));
  } catch (e) {
    if (S.page.kind !== 'game' || S.page.id !== id) return;
    toast(errText(e), 'error');
    S.view = null;
  }
  render();
}

async function refresh() {
  await loadOverview();
  if (S.page.kind === 'game') await loadGame(S.page.id);
  else render();
}

// ---------------- render: chrome ----------------

function renderChrome() {
  $('.brand').innerHTML = `${mark(24)}<span class="wordmark" data-tauri-drag-region>hilt</span>`;
  const [back, fwd] = document.querySelectorAll<HTMLButtonElement>('.nav-arrows .icon-btn');
  back.innerHTML = icon('chevronLeft', 22);
  fwd.innerHTML = icon('chevronRight', 22);
  $('[data-action="home"]').innerHTML = icon('home', 19);
  $('.search-ic').innerHTML = icon('search', 18);
  $('[data-win="min"]').innerHTML = icon('minus', 16);
  $('[data-win="max"]').innerHTML = icon('square', 13);
  $('[data-win="close"]').innerHTML = icon('x', 17);
  $('.drop-ic').innerHTML = icon('upload', 30);
  sfxButton();
}

function sfxButton() {
  const b = $('[data-sfx]');
  b.innerHTML = icon(sfxMuted() ? 'mute' : 'volume', 18);
  b.title = sfxMuted() ? 'Sounds off' : 'Sounds on';
  b.setAttribute('aria-pressed', String(!sfxMuted()));
}

function updateArrows() {
  const [back, fwd] = document.querySelectorAll<HTMLButtonElement>('.nav-arrows .icon-btn');
  back.disabled = S.history.length === 0;
  fwd.disabled = S.future.length === 0;
}

function coverTile(id: string, name: string, size: 'sm' | 'lg') {
  // Box art first (Steam's portrait cover), else a square logo from the game folder.
  const art = S.art[id];
  if (art?.cover) return `<div class="cover ${size} art"><img src="${art.cover}" alt="" /></div>`;
  if (art?.logo && !art.cover) return `<div class="cover ${size}"><img src="${art.logo}" alt="" /></div>`;
  const initials = name.replace(/[^A-Za-z0-9 ]/g, '').split(' ').filter(Boolean).slice(0, 2).map((w) => w[0]).join('');
  return `<div class="cover ${size} mono"><span>${h(initials.toUpperCase())}</span></div>`;
}

function renderSidebar() {
  const g = S.page.kind === 'game' ? S.overview.games.find((x) => x.id === (S.page as { id: string }).id) : null;
  const games = S.overview.games;
  $('#sidebar').innerHTML = `
    ${
      g
        ? `<div class="side-game">
        <div class="side-game-head">
          ${coverTile(g.id, g.name, 'sm')}
          <span class="side-game-name" title="${h(g.name)}">${h(g.name)}</span>
          <button class="icon-btn round sm" data-action="game-menu" title="More">${icon('dots', 18)}</button>
        </div>
        <button class="side-item ${S.tab === 'cheats' ? 'active' : ''}" data-action="tab" data-tab="cheats">${icon('zap', 19)}<span>Cheats</span>${allOn() ? `<span class="count on">${allOn()} on</span>` : hasCheats() ? `<span class="count">${cheatCount()}</span>` : ''}</button>
        <button class="side-item ${S.tab === 'mods' ? 'active' : ''}" data-action="tab" data-tab="mods">${icon('sliders', 19)}<span>Mods</span><span class="count">${S.view?.mods.length ?? g.mods}</span></button>
        <button class="side-item ${S.tab === 'looks' ? 'active' : ''}" data-action="tab" data-tab="looks">${icon('sparkles', 19)}<span>Looks</span>${S.looks?.presets.length ? `<span class="count">${S.looks.presets.length}</span>` : ''}</button>
        <button class="side-item" data-action="open-game-folder">${icon('folderOpen', 19)}<span>Game folder</span>${icon('external', 14, 'trail')}</button>
      </div>`
        : ''
    }
    <nav class="side-nav">
      <button class="side-link ${S.page.kind === 'library' ? 'active' : ''}" data-action="home">${icon('library', 21)}<span>Library</span></button>
      <button class="side-link ${S.page.kind === 'downloads' ? 'active' : ''}" data-action="downloads">${icon('download', 21)}<span>Downloads</span></button>
      <button class="side-link ${S.page.kind === 'assist' ? 'active' : ''}" data-action="assist-library">${icon('zap', 21)}<span>Cheat library</span></button>
      <button class="side-link" data-action="add-game">${icon('plus', 21)}<span>Add game</span></button>
    </nav>
    <div class="side-section">
      <div class="side-section-head">${icon('gamepad', 17)}<span>MY GAMES</span><span class="n">${games.length}</span></div>
      ${
        games.length
          ? games
              .map(
                (x) => `<button class="side-game-link ${g?.id === x.id ? 'active' : ''}" data-action="open-game" data-id="${h(x.id)}">
                ${coverTile(x.id, x.name, 'sm')}<span class="name">${h(x.name)}</span>
                ${x.enabled ? `<span class="pill-count">${x.enabled}</span>` : ''}
              </button>`,
              )
              .join('')
          : `<div class="side-empty">No games yet.</div>`
      }
    </div>`;
}

const ENGINE_LABEL: Record<Engine, string> = {
  're-engine': 'RE Engine',
  unreal: 'Unreal',
  'unity-mono': 'Unity',
  'unity-il2cpp': 'Unity (IL2CPP)',
  'rpg-maker': 'RPG Maker MV/MZ',
  unknown: '',
};
const SOURCE_LABEL: Record<DetectSource, string> = {
  steam: 'Steam',
  epic: 'Epic',
  gog: 'GOG',
  ubisoft: 'Ubisoft',
  'game-bar': 'Played',
  scan: 'Found on disk',
  manual: 'Added',
};

let scanProgress: { dirs: number; found: number } | null = null;

function progressText() {
  if (!scanProgress) return 'Checking stores…';
  const n = scanProgress.found;
  return `${scanProgress.dirs.toLocaleString()} folders · ${n} game${n === 1 ? '' : 's'}`;
}

// The scan reports every ~2,000 folders. Update the one line instead of re-rendering the page.
void listen<{ dirs: number; found: number }>('detect-progress', (e) => {
  scanProgress = e.payload;
  const el = document.getElementById('detect-progress');
  if (el) el.textContent = progressText();
});

function detectRow(d: Detected) {
  const meta = [ENGINE_LABEL[d.engine], ...d.sources.map((s) => SOURCE_LABEL[s])].filter(Boolean).join(' · ');
  const blocked = d.antiCheat.length > 0;
  const action = d.added
    ? `<span class="tag ok">${icon('check', 14)}Added</span>`
    : d.exe
      ? `<button class="pill primary sm" data-action="add-detected" data-exe="${h(d.exe)}" data-name="${h(d.name)}">Add</button>`
      : `<span class="tag" title="No exe found in this folder. Use Pick game exe.">No exe</span>`;
  return `<div class="detect-row">
    ${icon('gamepad', 20)}
    <div class="grow">
      <div class="t">${h(d.name)}${blocked ? ` <span class="tag warn" title="Online anti-cheat found. Hilt won't use cheats in this game.">${h(d.antiCheat.join(', '))}</span>` : ''}</div>
      <div class="s">${h(meta)}</div>
      <div class="s mono">${h(d.exe || d.dir)}</div>
    </div>
    ${action}
  </div>`;
}

// ---------------- render: library page ----------------

function renderLibrary() {
  const games = S.overview.games.filter(g => g.name.toLowerCase().includes(S.libraryQuery.toLowerCase())
    && (S.libraryFilter === 'all' || (S.libraryFilter === 'modded' ? g.mods > 0 : g.enabled > 0)));
  const det = S.detected;
  return `
  <section class="page library">
    <div class="lib-head">
      <div>
        <h1>Library</h1>
        <p class="sub">Your games and their mods. Hilt keeps every mod in its own library and copies files into the game only while the mod is on.</p>
      </div>
      <button class="pill primary" data-action="add-game">${icon('plus', 18)}Add game</button>
    </div>
    ${S.overview.games.length ? `<nav class="dl-switch lib-filters">${[['all','All games'],['modded','With mods'],['enabled','Mods enabled']].map(([id,name])=>`<button class="pill ${S.libraryFilter===id?'white':'ghost'} sm" data-action="library-filter" data-id="${id}">${name}</button>`).join('')}</nav>`:''}
    ${S.overview.games.length && !games.length ? '<div class="empty-line">No games match this filter.</div>' : ''}
    ${
      games.length
        ? `<div class="game-grid">${games
            .map(
              (g) => `<button class="game-card" data-action="open-game" data-id="${h(g.id)}">
              <div class="game-card-art" ${S.art[g.id]?.wallpaper ? `style="background-image:url('${S.art[g.id]!.wallpaper}')"` : ''}></div>
              <div class="game-card-body">
                ${coverTile(g.id, g.name, 'sm')}
                <div class="game-card-text"><div class="t">${h(g.name)}</div><div class="s">${g.mods} mod${g.mods === 1 ? '' : 's'} · ${g.enabled} on</div></div>
              </div>
            </button>`,
            )
            .join('')}</div>`
        : ''
    }
    <div class="panel detect">
      <div class="panel-head">
        <div><h3>Games on this PC</h3><p class="sub">From Steam, Epic, GOG, Ubisoft, Windows' own game list and a scan of every drive.</p></div>
        ${
          S.detecting
            ? `<div class="detect-actions"><div class="detect-busy" role="status" aria-live="polite">${icon('spinner', 16, 'spin')}<span id="detect-progress">${progressText()}</span></div>
               <button class="pill ghost" data-action="detect-cancel">Cancel</button></div>`
            : `<button class="pill ghost" data-action="detect">${icon('refresh', 16)}Scan all drives</button>`
        }
      </div>
      ${
        det === null
          ? ''
          : det.length === 0
            ? `<div class="empty-line">No games found. Use <b>Pick game exe</b> to add one by hand.</div>`
            : det.map(detectRow).join('')
      }
      <div class="detect-foot"><button class="pill ghost sm" data-action="pick-exe">${icon('folderOpen', 16)}Pick game exe…</button></div>
    </div>
  </section>`;
}

// ---------------- render: game page ----------------

const GROUPS: { id: Group; title: string; icon: IconName; hint: string }[] = [
  { id: 'reframework', title: 'REFramework mods', icon: 'puzzle', hint: 'Plugins and Lua scripts' },
  { id: 'pak', title: 'PAK mods', icon: 'archive', hint: 'Loaded from pak_mods by REFramework' },
  { id: 'natives', title: 'Loose file mods', icon: 'files', hint: 'natives folder, needs Loose File Loader' },
  { id: 'other', title: 'Other files', icon: 'package', hint: 'Copied into the game folder as-is' },
];

function seg(on: boolean, attrs: string, busy = false, disabled = false) {
  return `<div class="seg ${busy ? 'busy' : ''} ${disabled ? 'disabled' : ''}" ${attrs}>
    <button class="seg-opt ${!on ? 'sel' : ''}" data-val="off" ${disabled ? 'disabled' : ''}>Off</button>
    <button class="seg-opt ${on ? 'sel on' : ''}" data-val="on" ${disabled ? 'disabled' : ''}>On</button>
    ${busy ? `<span class="seg-spin">${icon('spinner', 16, 'spin')}</span>` : ''}
  </div>`;
}

function modRow(m: ModView) {
  const sel = S.selectedMod === m.id;
  const warn = m.warnings.length > 0 || m.conflicts.length > 0;
  const tip = [m.description, m.version && `Version ${m.version}`, m.author && `By ${m.author}`].filter(Boolean).join('\n');
  return `<div class="row ${sel ? 'selected' : ''} ${m.enabled ? 'is-on' : ''}" data-action="select-mod" data-mod="${h(m.id)}">
    <span class="row-bolt">${icon('zap', 16)}</span>
    <span class="row-name">${h(m.name)}</span>
    <span class="row-info" title="${h(tip || m.source)}">${icon('info', 15)}</span>
    ${warn ? `<span class="row-warn" title="${h([...m.warnings, ...m.conflicts.map((c) => 'Overwrites ' + c)].join('\n'))}">${icon('warn', 15)}</span>` : ''}
    <span class="grow"></span>
    ${seg(m.enabled, `data-toggle="${h(m.id)}"`, S.busy.has(m.id), !!S.view?.running)}
    <span class="chip">${h(m.kind_label)}</span>
  </div>`;
}

function renderGame() {
  const v = S.view;
  if (!v) return `<section class="page"><div class="loading">${icon('spinner', 28, 'spin')}</div></section>`;
  const art = S.art[v.id];
  const stopping = S.busy.has('stop:' + v.id);
  const q = S.search.trim().toLowerCase();
  const mods = q ? v.mods.filter((m) => m.name.toLowerCase().includes(q) || m.source.toLowerCase().includes(q)) : v.mods;
  const sel = v.mods.find((m) => m.id === S.selectedMod) ?? null;

  const sections = GROUPS.map((gr) => {
    const list = mods.filter((m) => m.group === gr.id);
    if (!list.length) return '';
    const collapsed = S.collapsed.has(gr.id);
    return `<div class="section ${collapsed ? 'collapsed' : ''}">
      <button class="section-head" data-action="toggle-section" data-group="${gr.id}">
        ${icon(gr.icon, 17)}<span class="t">${gr.title}</span><span class="hint">${gr.hint}</span>
        <span class="grow"></span><span class="n">${list.filter((m) => m.enabled).length}/${list.length} on</span>${icon('chevronDown', 18, 'caret')}
      </button>
      <div class="rows">${list.map(modRow).join('')}</div>
    </div>`;
  }).join('');

  const fluffyBanner = S.fluffy.length
    ? `<div class="banner">
        ${icon('archive', 20)}
        <div class="grow"><b>${S.fluffy.length} mod archive${S.fluffy.length === 1 ? '' : 's'} found in Fluffy's Mods folder</b>
        <div class="s">${S.fluffy.map((f) => h(f.name)).join('<br/>')}</div></div>
        <button class="pill primary sm" data-action="import-fluffy">Import</button>
      </div>`
    : '';

  const empty = !v.mods.length
    ? `<button class="dropzone" data-action="install">
        ${icon('upload', 28)}
        <div class="t">Add your first mod</div>
        <div class="s">Drop .zip or .7z files anywhere in this window, or click to pick them.</div>
      </button>`
    : q && !mods.length
      ? `<div class="empty-line">No mods match “${h(S.search)}”.</div>`
      : '';

  return `<section class="page game">
    <div class="hero">
      <div class="hero-art" ${art?.wallpaper ? `style="background-image:url('${art.wallpaper}')"` : ''}></div>
      <div class="hero-inner">
        ${coverTile(v.id, v.name, 'lg')}
        <div class="hero-text">
          <h1>${h(v.name)}</h1>
          <div class="hero-actions">
            <button class="pill white" data-action="install">${icon('folderPlus', 19)}Install mod</button>
            <div class="pill-group">
              ${v.running || stopping
                ? `<button class="pill dark" data-action="stop-game" ${stopping ? 'disabled' : ''}>${icon(stopping ? 'spinner' : 'square', 17, stopping ? 'spin' : '')}${stopping ? 'Stopping…' : 'Stop game'}</button>`
                : `<button class="pill dark" data-action="play">${icon('play', 17)}Play</button>`}
              <button class="pill dark icon-only" data-action="game-menu" title="More">${icon('chevronDown', 18)}</button>
            </div>
          </div>
        </div>
        <span class="grow"></span>
        <button class="icon-btn round" data-action="refresh" title="Refresh">${icon('refresh', 18)}</button>
      </div>
    </div>
    ${v.running && S.tab === 'mods' ? `<div class="banner warn">${icon('warn', 20)}<div class="grow"><b>The game is running.</b><div class="s">Mods can be turned on or off after you close it.</div></div></div>` : ''}
    <div class="content">
      <div class="col-main">${
        S.tab === 'looks'
          ? renderLooks(S.looks)
          : S.tab === 'cheats'
            ? S.cheats?.supported ? `<div id="cheat-panel">${renderCheats(S.cheats)}</div>` : noCheats()
            : fluffyBanner + sections + empty
      }</div>
      <div class="col-side">${S.tab === 'looks' ? looksCard(S.looks) : ''}${statusCard(v)}${S.tab === 'cheats' && S.cheats?.supported ? cheatInfoCard(S.cheats) : S.tab === 'mods' ? detailCard(sel) : ''}</div>
    </div>
  </section>`;
}

function statusRow(label: string, value: string, good: boolean | null) {
  const ic = good === null ? '' : icon(good ? 'ok' : 'no', 16, good ? 'good' : 'bad');
  return `<div class="st-row"><span class="st-label">${label}</span><span class="st-val">${ic}${value}</span></div>`;
}

/** `nightly-01394-ec6c81f…` → `nightly 1394`. */
function shortRelease(tag: string) {
  const m = /^nightly-0*(\d+)/.exec(tag);
  return m ? `nightly ${m[1]}` : tag === 'local' ? 'from your zip' : tag;
}

function refStatus(f: GameView['frameworks']) {
  if (!f.reframework) return 'Not found';
  if (f.hilt_reframework !== null) return `Installed by Hilt${f.hilt_reframework ? ` · ${h(shortRelease(f.hilt_reframework))}` : ''}`;
  return `Installed${f.reframework_revision ? ` · ${h(f.reframework_revision)}` : ''}`;
}

function refActions(v: GameView) {
  const f = v.frameworks;
  const busy = S.busy.has('framework');
  const off = busy || v.running;
  if (!f.re_engine) return '';
  if (!f.reframework) {
    return `<div class="st-actions">
      <button class="pill primary sm" data-action="fw-install" ${off ? 'disabled' : ''}>${icon(busy ? 'spinner' : 'download', 15, busy ? 'spin' : '')}${busy ? 'Installing…' : 'Install REFramework'}</button>
      <button class="pill ghost sm" data-action="fw-install-zip" ${off ? 'disabled' : ''}>Use a zip…</button>
    </div>`;
  }
  if (f.hilt_reframework !== null) {
    return `<div class="st-actions">
      <button class="pill ghost sm" data-action="fw-install" ${off ? 'disabled' : ''}>${icon(busy ? 'spinner' : 'refresh', 15, busy ? 'spin' : '')}Update</button>
      <button class="pill ghost sm" data-action="fw-remove" ${off ? 'disabled' : ''}>Remove</button>
    </div>`;
  }
  return '';
}

/** BepInEx row actions (Unity Mono games). Hilt only removes a BepInEx it installed itself. */
function bepActions(v: GameView) {
  const f = v.frameworks;
  const busy = S.busy.has('framework');
  const off = busy || v.running;
  if (!f.bepinex) {
    return `<div class="st-actions">
      <button class="pill primary sm" data-action="fw-install" ${off ? 'disabled' : ''}>${icon(busy ? 'spinner' : 'download', 15, busy ? 'spin' : '')}${busy ? 'Installing…' : 'Install BepInEx'}</button>
    </div>`;
  }
  if (f.hilt_bepinex !== null) {
    return `<div class="st-actions"><button class="pill ghost sm" data-action="fw-remove" ${off ? 'disabled' : ''}>Remove</button></div>`;
  }
  return '';
}

function statusCard(v: GameView) {
  const f = v.frameworks;
  const refOpt = (label: string, key: string, val: boolean | null, help: string) =>
    `<div class="st-row toggle"><span class="st-label">${label}<span class="help">${help}</span></span>
      ${val === null ? `<span class="st-val muted">—</span>` : seg(val, `data-ref="${key}"`, S.busy.has(key), v.running || !f.reframework)}</div>`;
  const ref = f.re_engine || f.reframework;
  const bep = f.unity_mono || f.bepinex;
  return `<div class="card">
    <div class="card-head">${icon('layers', 18)}<span>Game status</span></div>
    <div class="card-group">
      <div class="group-label">FRAMEWORKS</div>
      ${ref ? `${statusRow('REFramework', refStatus(f), f.reframework)}${refActions(v)}` : ''}
      ${bep ? `${statusRow('BepInEx', !f.bepinex ? 'Not installed' : f.hilt_bepinex !== null ? `Installed by Hilt · ${h(f.hilt_bepinex)}` : 'Installed', f.bepinex ? true : null)}${bepActions(v)}` : ''}
      ${statusRow('ReShade', f.reshade ? 'Installed' : 'Not found', f.reshade ? true : null)}
      ${f.fluffy_version !== null ? statusRow('Fluffy Mod Manager', `${h(f.fluffy_version || 'Found')} · not used by Hilt`, null) : ''}
      ${f.vortex_files ? statusRow('Vortex', `${f.vortex_files} files managed`, null) : ''}
    </div>
    ${ref ? `<div class="card-group">
      <div class="group-label">REFRAMEWORK SETTINGS</div>
      ${refOpt('Loose File Loader', 'LooseFileLoader_Enabled', f.loose_file_loader, 'Needed for natives mods')}
      ${refOpt('Load PAK folder', 'IntegrityCheckBypass_LoadPakDirectory', f.load_pak_directory, 'Needed for PAK mods')}
    </div>` : ''}
    <button class="path-link" data-action="open-game-folder" title="Open folder">${icon('folderOpen', 15)}<span>${h(v.dir)}</span></button>
  </div>`;
}

function detailCard(m: ModView | null) {
  if (!m) {
    return `<div class="card hint-card">${icon('info', 18)}<span>Select a mod to see its details, files and warnings.</span></div>`;
  }
  const meta = [m.version && `v${m.version.replace(/^v/i, '')}`, m.author && `by ${m.author}`, m.nexus_id && `Nexus #${m.nexus_id}`]
    .filter(Boolean)
    .map((x) => h(x))
    .join(' · ');
  const shown = m.files.slice(0, 10);
  return `<div class="card detail">
    ${m.screenshot ? `<div class="shot"><img src="${m.screenshot}" alt="" /></div>` : ''}
    <div class="detail-head">
      <h3>${h(m.name)}</h3>
      ${meta ? `<div class="meta">${meta}</div>` : ''}
      <div class="chips">${m.kinds.map((k) => `<span class="chip sm">${h(kindName(k))}</span>`).join('')}${m.enabled ? `<span class="chip sm on">On</span>` : ''}</div>
    </div>
    ${m.description ? `<p class="desc">${h(m.description)}</p>` : ''}
    ${m.options.length ? `<div class="card-group"><div class="group-label">VERSION</div>
      <div class="opt-list">${m.options
        .map((o) => `<button class="opt ${m.option === o ? 'sel' : ''}" data-action="pick-option" data-mod="${h(m.id)}" data-opt="${h(o)}" ${m.enabled ? 'disabled' : ''}>${h(o)}</button>`)
        .join('')}</div></div>` : ''}
    ${m.warnings.map((w) => `<div class="note warn">${icon('warn', 16)}<span>${h(w)}</span></div>`).join('')}
    ${
      m.conflicts.length
        ? `<div class="card-group"><div class="group-label">${m.enabled ? 'COVERED BY OTHER MODS' : 'WILL OVERWRITE (BACKED UP)'}</div>
        <ul class="files">${m.conflicts.slice(0, 8).map((c) => `<li>${h(c)}</li>`).join('')}${m.conflicts.length > 8 ? `<li class="more">and ${m.conflicts.length - 8} more</li>` : ''}</ul></div>`
        : ''
    }
    <div class="card-group"><div class="group-label">${m.enabled ? 'INSTALLED FILES' : 'WILL INSTALL'} · ${m.files.length}</div>
      <ul class="files">${shown.map((f) => `<li>${h(f)}</li>`).join('')}${m.files.length > shown.length ? `<li class="more">and ${m.files.length - shown.length} more</li>` : ''}</ul>
    </div>
    <div class="detail-actions">
      <button class="pill ghost sm" data-action="open-mod-folder" data-mod="${h(m.id)}">${icon('folderOpen', 15)}Mod files</button>
      <button class="pill ghost sm danger" data-action="delete-mod" data-mod="${h(m.id)}">${icon('trash', 15)}Remove</button>
    </div>
    <div class="source">From ${h(m.source)}</div>
  </div>`;
}

function kindName(k: string) {
  return (
    { ref_plugin: 'Plugin', ref_script: 'Lua script', ref_data: 'Data', pak: 'PAK', natives: 'Loose files', root_dll: 'DLL', loose: 'Files' } as Record<string, string>
  )[k] ?? k;
}

function cheatsOnCount() {
  return S.cheats?.cheats.filter((c) => c.on).length ?? 0;
}

function pair(v: unknown): [number, number] | null {
  if (Array.isArray(v) && typeof v[0] === 'number' && typeof v[1] === 'number') return [v[0], v[1]];
  return null;
}

function fmt(n: number) {
  return Number.isInteger(n) ? String(n) : n.toFixed(0);
}

/** Live readout next to a cheat, from the game script's status file (shape set in cheats.toml). */
function cheatReadout(cs: CheatState, c: CheatRow): string {
  const r = c.readout;
  if (!r || !cs.live || !cs.in_game) return '';
  const v = cs.values ?? {};
  switch (r.type) {
    case 'gauge': {
      const p = pair(v[r.key]);
      return p ? `${fmt(p[0])} / ${fmt(p[1])}` : '';
    }
    case 'counter': {
      const n = cs.counters?.[r.key];
      return n ? r.text.replace('{n}', String(n)) : '';
    }
    case 'number': {
      const n = v[r.key];
      return typeof n === 'number' ? r.text.replace('{n}', fmt(n)) : '';
    }
  }
}

function cheatBanner(cs: CheatState): string {
  if (!cs.framework_ok) {
    const busy = S.busy.has('framework');
    return `<div class="banner">${icon('zap', 20)}<div class="grow"><b>Set up cheats for this game</b><div class="s">Hilt installs ${h(cs.framework)}, which the cheats run inside, then its cheats. Everything can be removed again under Game status.</div></div>
      <button class="pill primary sm" data-action="fw-install" ${busy || S.view?.running ? 'disabled' : ''}>${icon(busy ? 'spinner' : 'download', 15, busy ? 'spin' : '')}${busy ? 'Setting up…' : 'Set up'}</button></div>`;
  }
  if (!cs.installed) {
    return `<div class="banner">${icon('zap', 20)}<div class="grow"><b>Install Hilt's cheat engine into the game</b><div class="s">Adds one file, ${h(cs.script_path)}. You can remove it any time.</div></div><button class="pill primary sm" data-action="install-cheats">Install</button></div>`;
  }
  if (cs.outdated) {
    return `<div class="banner">${icon('refresh', 20)}<div class="grow"><b>A newer cheat engine is available</b><div class="s">Update it${cs.reload_hint ? `, then ${h(cs.reload_hint)}` : '.'}</div></div><button class="pill primary sm" data-action="install-cheats">Update</button></div>`;
  }
  if (cs.live && cs.in_game) {
    return `<div class="live-pill on"><span class="dot"></span>Running in game</div>`;
  }
  if (cs.live) {
    return `<div class="live-pill"><span class="dot"></span>Game is open. Load a save and cheats switch on.</div>`;
  }
  if (S.view?.running) {
    const what = cs.in_hilt ? 'Hilt is connecting to it' : 'Waiting for the cheat engine';
    return `<div class="live-pill"><span class="dot"></span>Game is running. ${what}.</div>`;
  }
  return `<div class="live-pill off"><span class="dot"></span>Game isn't running. Set your cheats now; they apply when you load in.</div>`;
}

/** Checked in game: the player's own ✓ / ✗ after trying the cheat. Clicking the mark clears it. */
function checkMark(c: CheatRow): string {
  const old = c.report_old_build ? ' · older game version' : '';
  const clear = `data-action="cheat-report" data-key="${h(c.id)}" data-result=""`;
  if (c.report === 'works') {
    return `<button class="chip works" ${clear} title="You checked this in game${old ? ' on an older game version' : ''}. Click to clear.">${icon('check', 13)}Works${old}</button>`;
  }
  if (c.report === 'broken') {
    return `<button class="chip broken" ${clear} title="You marked this as not working${old ? ' on an older game version' : ''}. Click to clear.">${icon('x', 13)}Not working${old}</button>`;
  }
  const ask = `<span class="mark-ask">
      <button class="mark-btn yes" data-action="cheat-report" data-key="${h(c.id)}" data-result="works" title="I tried it in game and it works">${icon('check', 14)}</button>
      <button class="mark-btn no" data-action="cheat-report" data-key="${h(c.id)}" data-result="broken" title="I tried it in game and it doesn't work">${icon('x', 14)}</button>
    </span>`;
  return `${c.verified ? '' : `<span class="chip untested" title="Not checked in game yet. Try it, then tick ✓ or ✗.">untested</span>`}${ask}`;
}

function cheatRow(cs: CheatState, c: CheatRow): string {
  const readout = cheatReadout(cs, c);
  const tip = c.notes ? `${c.help}\n\n${c.verified ? 'Checked in game' : 'Not checked in game yet'}: ${c.notes}` : c.help;
  return `<div class="row ${c.on ? 'is-on' : ''}">
    <span class="row-bolt">${icon('zap', 16)}</span>
    <span class="row-name">${h(c.label)}</span>
    <span class="row-info" title="${h(tip)}">${icon('info', 15)}</span>
    ${checkMark(c)}
    <span class="grow"></span>
    ${readout ? `<span class="readout">${h(readout)}</span>` : ''}
    ${cheatControl(cs, c)}
    ${keyChips(c)}
  </div>`;
}

/** `2.5`, `-15`, `0.1`: no float noise, no trailing zeros. */
function num(v: number) {
  return String(Math.round(v * 1000) / 1000);
}

function keyChips(c: CheatRow) {
  if (!c.key) return '';
  if (c.control === 'number' || c.control === 'slider') {
    return `<span class="chip key pair" title="${h(c.key)} steps up, Shift + ${h(c.key)} steps down">${h(c.key)}<i>±</i></span>`;
  }
  return `<span class="chip key">${h(c.key)}</span>`;
}

function cheatControl(cs: CheatState, c: CheatRow) {
  const busy = S.busy.has('cheat:' + c.id);
  const off = !cs.installed || busy;
  const a = c.args;
  switch (c.control) {
    case 'toggle':
      return seg(c.on, `data-cheat="${h(c.id)}"`, busy, !cs.installed);
    case 'button':
      return `<button class="pill ghost sm cheat-apply" data-action="cheat-apply" data-id="${h(c.id)}" ${off ? 'disabled' : ''}>Apply</button>`;
    case 'number':
      return `<div class="stepper ${off ? 'disabled' : ''}" data-cheatval="${h(c.id)}">
        <button data-step="-1" aria-label="Less" ${off || !a || c.value <= a.min ? 'disabled' : ''}>${icon('minus', 15)}</button>
        <input type="number" inputmode="decimal" value="${num(c.value)}" ${a ? `min="${a.min}" max="${a.max}" step="${a.step}"` : ''} aria-label="${h(c.label)}" ${off ? 'disabled' : ''}/>
        <span class="unit">${h(a?.unit ?? '')}</span>
        <button data-step="1" aria-label="More" ${off || !a || c.value >= a.max ? 'disabled' : ''}>${icon('plus', 15)}</button>
      </div>`;
    case 'slider':
      return `<div class="slider ${off ? 'disabled' : ''}" data-cheatval="${h(c.id)}">
        <input type="range" ${a ? `min="${a.min}" max="${a.max}" step="${a.step}"` : ''} value="${c.value}" aria-label="${h(c.label)}" ${off ? 'disabled' : ''}/>
        <span class="slider-val">${num(c.value)}${h(a?.unit ?? '')}</span>
      </div>`;
  }
}

async function setCheatValue(key: string, value: number) {
  const v = S.view;
  if (!v || !S.cheats || S.busy.has('cheat:' + key)) return;
  S.busy.add('cheat:' + key);
  try {
    S.cheats = await api.setCheatValue(v.id, key, value);
  } catch (e) {
    toast(errText(e), 'error');
  } finally {
    S.busy.delete('cheat:' + key);
    updateCheatPanel();
  }
}

// Number boxes and sliders send their value when you let go / leave the box (or press Enter).
document.addEventListener('change', (e) => {
  const input = e.target as HTMLInputElement;
  const box = input.closest<HTMLElement>('[data-cheatval]');
  if (!box || input.tagName !== 'INPUT') return;
  const v = Number(input.value);
  if (Number.isFinite(v)) void setCheatValue(box.dataset.cheatval!, v);
});
// While dragging, only the label moves.
document.addEventListener('input', (e) => {
  const input = e.target as HTMLInputElement;
  const box = input.closest<HTMLElement>('.slider[data-cheatval]');
  if (!box) return;
  const c = S.cheats?.cheats.find((x) => x.id === box.dataset.cheatval);
  const label = box.querySelector('.slider-val');
  if (label) label.textContent = `${num(Number(input.value))}${c?.args?.unit ?? ''}`;
});

// ---------------- render: cheats tab extras ----------------

function hasCheats(): boolean {
  return !!S.cheats?.supported;
}
function cheatCount(): number {
  return S.cheats?.supported ? S.cheats.cheats.length : 0;
}
function allOn(): number {
  return cheatsOnCount();
}

/** Cheats tab for a game Hilt has no cheats for yet. */
function noCheats(): string {
  return `<div class="empty-state">${icon('zap', 28)}<div class="t">No cheats for this game yet</div>
    <div class="s">Hilt’s cheats run inside the game and are added one game at a time. This one isn’t in the library yet.</div></div>`;
}

// ---------------- render: looks (ReShade) ----------------

function renderLooks(r: ReshadeView | null): string {
  if (!r) return `<div class="loading">${icon('spinner', 24, 'spin')}</div>`;
  const busy = S.busy.has('looks');
  // Marketplace first: one click adds ReShade, the preset and its shaders (no file pickers).
  const market = S.view ? marketHtml(S.view.id, r.running) : '';
  const actions = `<div class="looks-actions">
      <button class="pill ghost sm" data-action="rs-import" ${busy ? 'disabled' : ''}>${icon('plus', 15)}Add a preset file…</button>
      ${r.nexus_url ? `<button class="pill ghost sm" data-action="rs-nexus">${icon('external', 15)}Find presets on Nexus</button>` : ''}
    </div>`;
  const rows = r.presets
    .map((p) => {
      const miss = p.missing.length
        ? `<span class="chip untested" title="Missing shader files: ${h(p.missing.join(', '))}. Add a preset pack that includes them, or the shader pack it names.">needs ${p.missing.length} shader${p.missing.length === 1 ? '' : 's'}</span>`
        : '';
      return `<div class="row ${p.active ? 'is-on' : ''}">
        <span class="row-bolt">${icon('sparkles', 16)}</span>
        <span class="row-name" title="${h(p.rel)}">${h(p.name)}</span>
        <span class="row-info" title="${h(p.effects.join(', ') || 'No effects')}">${icon('info', 15)}</span>
        ${miss}
        <span class="grow"></span>
        <span class="readout">${p.effects.length} effect${p.effects.length === 1 ? '' : 's'}</span>
        ${p.active ? `<span class="tag ok">${icon('check', 14)}In use</span>` : `<button class="pill ghost sm" data-action="rs-use" data-rel="${h(p.rel)}" ${busy ? 'disabled' : ''}>Use</button>`}
      </div>`;
    })
    .join('');
  const list = r.presets.length
    ? `<div class="section"><div class="section-head static">${icon('sparkles', 17)}<span class="t">In this game</span><span class="hint">ReShade loads the one in use</span><span class="grow"></span><span class="n">${r.presets.length}</span></div><div class="rows">${rows}</div></div>`
    : '';
  return `${market}${list}${actions}`;
}

function looksCard(r: ReshadeView | null): string {
  if (!r) return '';
  return `<div class="card">
    <div class="card-head">${icon('sparkles', 18)}<span>ReShade</span></div>
    <div class="card-group">
      ${statusRow('ReShade', r.installed ? `Installed${r.dll ? ` · ${h(r.dll)}` : ''}${r.by_hilt ? ' · by Hilt' : ''}` : 'Not found', r.installed)}
      ${statusRow('Shaders', `${r.shader_count} effect files`, null)}
      ${r.installed ? statusRow('In game', 'Home opens ReShade', null) : ''}
    </div>
    <p class="desc small">Switching presets takes effect the next time the game starts, or straight away if you press ReShade's reload key. Shaders that come with a preset are only added, never written over.</p>
    ${r.by_hilt ? `<button class="pill ghost sm danger" data-action="rs-remove" ${r.running ? 'disabled' : ''}>${icon('trash', 15)}Remove ReShade</button>` : ''}
  </div>`;
}

async function importLooks(paths: string[]) {
  const v = S.view;
  if (!v) return;
  S.busy.add('looks');
  render();
  try {
    for (const p of paths) {
      const r = await api.reshadeImport(v.id, p);
      S.looks = r.view;
      const n = r.imported.presets.length;
      const sh = r.imported.shaders_added ? `, ${r.imported.shaders_added} shader file${r.imported.shaders_added === 1 ? '' : 's'} added` : '';
      toast(`Added ${n} preset${n === 1 ? '' : 's'}${sh}.`);
    }
  } catch (e) {
    toast(errText(e), 'error');
  } finally {
    S.busy.delete('looks');
    render();
  }
}

async function useLook(rel: string) {
  const v = S.view;
  if (!v || S.busy.has('looks')) return;
  S.busy.add('looks');
  render();
  try {
    S.looks = await api.reshadeUse(v.id, rel);
    const p = S.looks.presets.find((x) => x.active);
    toast(p?.missing.length ? `${p.name} is in use, but ${p.missing.length} of its shaders are missing.` : `${p?.name ?? 'Preset'} is in use.`, p?.missing.length ? 'warn' : undefined);
  } catch (e) {
    toast(errText(e), 'error');
  } finally {
    S.busy.delete('looks');
    render();
  }
}

async function looksAction(kind: string | undefined) {
  const v = S.view;
  if (!v || S.busy.has('looks')) return;
  if (kind === 'rs-import') {
    const res = await open({ multiple: true, title: 'Choose ReShade presets', filters: [{ name: 'ReShade preset', extensions: ['ini', 'zip', '7z'] }] });
    if (!res) return;
    return importLooks(Array.isArray(res) ? res : [res]);
  }
  S.busy.add('looks');
  render();
  try {
    // Installing downloads ReShade itself (pinned build from reshade.me), no file to pick.
    S.looks = kind === 'rs-remove' ? await api.reshadeRemove(v.id) : await installReshade(v.id);
    S.view = await api.gameView(v.id);
    toast(kind === 'rs-remove' ? 'ReShade removed. Your presets and shaders are still in the game folder.' : 'ReShade installed. Press Home in game to open it.');
  } catch (e) {
    toast(errText(e), 'error');
  } finally {
    S.busy.delete('looks');
    render();
  }
}

function renderCheats(cs: CheatState): string {
  // Sections in the order categories first appear in cheats.toml.
  const groups = new Map<string, CheatRow[]>();
  for (const c of cs.cheats) groups.set(c.category, [...(groups.get(c.category) ?? []), c]);
  const sections = [...groups]
    .map(
      ([cat, list]) => `<div class="section">
      <div class="section-head static">${icon('zap', 17)}<span class="t">${h(cat)}</span><span class="hint">${cs.in_hilt ? 'Run by Hilt while the game is open' : `Runs inside ${h(cs.framework)}`}</span><span class="grow"></span><span class="n">${list.filter((c) => c.on).length}/${list.length} on</span></div>
      <div class="rows">${list.map((c) => cheatRow(cs, c)).join('')}</div>
    </div>`,
    )
    .join('');
  return `${cheatBanner(cs)}
    ${sections}
    ${cs.problems.length ? `<div class="note warn">${icon('warn', 16)}<span>${cs.problems.map(h).join('<br/>')}</span></div>` : ''}`;
}

function hotkeyRange(cs: CheatState): string {
  const keys = cs.cheats.map((c) => c.key).filter(Boolean);
  return keys.length > 1 ? `${keys[0]} to ${keys[keys.length - 1]}` : (keys[0] ?? '');
}

function cheatInfoCard(cs: CheatState): string {
  return `<div class="card">
    <div class="card-head">${icon('zap', 18)}<span>Cheat engine</span></div>
    <div class="card-group">
      <div class="st-row toggle"><span class="st-label">Hotkeys<span class="help">${h(hotkeyRange(cs))} work in game</span></span>
        ${seg(cs.hotkeys, 'data-cheat="hotkeys"', S.busy.has('cheat:hotkeys'), !cs.installed)}</div>
      ${cs.menu_hint ? `<div class="st-row"><span class="st-label">In-game menu</span><span class="st-val">${h(cs.menu_hint)}</span></div>` : ''}
      <div class="st-row"><span class="st-label">Checked in game</span><span class="st-val">${cs.cheats.filter((c) => c.report === 'works' || (c.verified && c.report !== 'broken')).length} of ${cs.cheats.length}</span></div>
    </div>
    <p class="desc small">Hilt's own cheats, written for this game. They change values only while the game runs and never touch your save files directly. Turning a cheat off stops it straight away. Tried one in game? Tick ✓ if it works or ✗ if it doesn't; that's what marks it as checked.</p>
    ${cs.in_hilt ? `<p class="desc small">Nothing is added to the game folder: Hilt changes the running game directly and puts everything back when you close Hilt or turn a cheat off.</p>` : ''}
    ${cs.installed && !cs.in_hilt ? `<button class="pill ghost sm danger" data-action="remove-cheats">${icon('trash', 15)}Remove cheat engine</button>` : ''}
  </div>`;
}

let enter = true;
let enterTimer = 0;
function render() {
  const main = $('#main');
  if (enter) {
    enter = false;
    main.classList.remove('enter');
    void main.offsetWidth; // restart the entrance animation
    main.classList.add('enter');
    clearTimeout(enterTimer);
    enterTimer = window.setTimeout(() => main.classList.remove('enter'), 700);
    main.scrollTop = 0;
  }
  renderSidebar();
  if (S.page.kind === 'assist') mountAssist();
  else if (S.page.kind === 'downloads') mountDownloads();
  else $('#main').innerHTML = S.page.kind === 'library' ? renderLibrary() : renderGame();
  const search = $<HTMLInputElement>('#search');
  search.disabled = false;
  search.value = S.page.kind === 'library' ? S.libraryQuery : S.page.kind === 'downloads' ? downloadQuery() : S.page.kind === 'assist' ? assistQuery() : S.search;
  search.placeholder = S.page.kind === 'downloads' ? 'Search your sources' : S.page.kind === 'assist' ? 'Search games and cheat names' : S.page.kind === 'game' ? (S.tab === 'cheats' ? 'Search cheats' : S.tab === 'looks' ? 'Search presets' : 'Search mods') : 'Search library';
  updateArrows();
}

// ---------------- actions ----------------

async function stopGame() {
  const game = S.view;
  if (!game?.running || S.busy.has('stop:' + game.id)) return;
  const result = await modal(`Stop ${game.name}?`, '<p>This will force the game to close. Unsaved progress may be lost.</p>', [
    { label: 'Cancel', value: 'cancel' },
    { label: 'Stop game', value: 'stop', style: 'danger' },
  ]);
  if (result?.value !== 'stop') return;
  const key = 'stop:' + game.id;
  S.busy.add(key);
  render();
  try {
    await api.stopGame(game.id);
    toast(`${game.name} stopped.`);
  } catch (e) {
    toast(errText(e), 'error');
  } finally {
    if (S.page.kind === 'game' && S.page.id === game.id) await loadGame(game.id);
    S.busy.delete(key);
    if (S.page.kind === 'game' && S.page.id === game.id) render();
  }
}

async function installFlow(paths?: string[]) {
  if (S.page.kind !== 'game') {
    toast('Open a game first, then add mods to it.', 'warn');
    return;
  }
  const id = S.page.id;
  let picked = paths;
  if (!picked) {
    const res = await open({ multiple: true, title: 'Choose mod archives', filters: [{ name: 'Mod archives', extensions: ['zip', '7z'] }] });
    if (!res) return;
    picked = Array.isArray(res) ? res : [res];
  }
  if (!picked.length) return;
  try {
    const out = await api.importMods(id, picked);
    const ok = out.filter((o) => o.ok);
    const bad = out.filter((o) => !o.ok);
    if (ok.length) toast(`Added ${ok.map((o) => o.name).join(', ')} to the library. Turn it on to install.`);
    bad.forEach((b) => toast(`${b.source}: ${b.error}`, 'error'));
    await refresh();
    const first = ok[0];
    if (first?.mod_id) {
      S.selectedMod = first.mod_id;
      render();
      if (first.needs_option) await chooseOption(first.mod_id);
    }
  } catch (e) {
    toast(errText(e), 'error');
  }
}

async function chooseOption(modId: string) {
  const v = S.view;
  const m = v?.mods.find((x) => x.id === modId);
  if (!v || !m || !m.options.length) return false;
  const body = `<p class="sub">This archive has ${m.options.length} versions. Pick the one to install.</p>
    <div class="radio-list">${m.options
      .map((o, i) => `<label class="radio"><input type="radio" name="opt" value="${h(o)}" ${m.option === o || (!m.option && i === 0) ? 'checked' : ''}/><span>${h(o)}</span></label>`)
      .join('')}</div>`;
  const r = await modal(`Choose a version of ${m.name}`, body, [
    { label: 'Cancel', value: 'cancel' },
    { label: 'Use this version', value: 'ok', style: 'primary' },
  ]);
  if (!r || r.value !== 'ok') return false;
  const val = r.form.querySelector<HTMLInputElement>('input[name=opt]:checked')?.value;
  if (!val) return false;
  try {
    S.view = await api.setModOption(v.id, modId, val);
    render();
    return true;
  } catch (e) {
    toast(errText(e), 'error');
    return false;
  }
}

async function toggleMod(modId: string, on: boolean) {
  const v = S.view;
  const m = v?.mods.find((x) => x.id === modId);
  if (!v || !m || m.enabled === on || S.busy.has(modId)) return;
  if (on && m.needs_option) {
    if (!(await chooseOption(modId))) return;
  }
  if (on) {
    try {
      const chk = await api.checkInstall(v.id, modId);
      if (chk.conflicts.length) {
        const body = `<p>Turning on <b>${h(m.name)}</b> will overwrite ${chk.conflicts.length} file${chk.conflicts.length === 1 ? '' : 's'}. Hilt backs them up and puts them back when you turn the mod off.</p>
          ${chk.vortex ? `<div class="note warn">${icon('warn', 16)}<span>${chk.vortex} of these are managed by Vortex. If Vortex redeploys, it may undo this mod's version.</span></div>` : ''}
          <ul class="files boxed">${chk.conflicts.map((c) => `<li>${h(c)}</li>`).join('')}</ul>`;
        const r = await modal('Some files will be overwritten', body, [
          { label: 'Cancel', value: 'cancel' },
          { label: 'Turn on anyway', value: 'ok', style: 'primary' },
        ]);
        if (!r || r.value !== 'ok') return;
      }
    } catch (e) {
      toast(errText(e), 'error');
      return;
    }
  }
  S.busy.add(modId);
  render();
  try {
    S.view = await api.setModEnabled(v.id, modId, on);
    await loadOverview();
    toast(on ? `${m.name} is on.` : `${m.name} is off. Its files were removed from the game folder.`);
  } catch (e) {
    toast(errText(e), 'error');
  } finally {
    S.busy.delete(modId);
    render();
  }
}

async function frameworkAction(kind: 'install' | 'zip' | 'remove') {
  const v = S.view;
  if (!v || S.busy.has('framework')) return;
  let zip: string | undefined;
  if (kind === 'zip') {
    const res = await open({ multiple: false, title: 'Choose a REFramework zip', filters: [{ name: 'REFramework', extensions: ['zip'] }] });
    if (typeof res !== 'string') return;
    zip = res;
  }
  const bep = v.frameworks.unity_mono || v.frameworks.bepinex;
  const name = bep ? 'BepInEx' : 'REFramework';
  if (kind === 'remove') {
    const r = await modal(
      `Remove ${name}?`,
      bep
        ? `<p>Hilt takes out the BepInEx files it installed and puts back anything that was there before. Hilt's cheats for this game are switched off and removed with it. BepInEx's own settings and logs stay.</p>`
        : `<p>Hilt takes out the <b>dinput8.dll</b> it installed and puts back whatever was there before. REFramework's own <b>reframework</b> folder (settings and logs) stays, so a reinstall picks up where you left off. Mods and cheats that need REFramework stop working until it's back.</p>`,
      [{ label: 'Cancel', value: 'cancel' }, { label: 'Remove', value: 'ok', style: 'primary' }],
    );
    if (!r || r.value !== 'ok') return;
  }
  S.busy.add('framework');
  render();
  try {
    S.view = kind === 'remove' ? await api.frameworkRemove(v.id) : await api.frameworkInstall(v.id, zip);
    S.cheats = await api.cheatState(v.id).catch(() => S.cheats);
    // One click sets up cheats: once the framework is in, put Hilt's cheats in too.
    if (kind !== 'remove' && S.cheats?.supported && S.cheats.framework_ok && !S.cheats.installed) {
      S.cheats = await api.installCheats(v.id);
    }
    toast(
      kind === 'remove'
        ? `${name} removed.`
        : bep
          ? S.cheats?.installed ? 'Cheats are set up. Start the game and load a save.' : 'BepInEx installed.'
          : 'REFramework installed. Start the game once and it sets itself up.',
    );
  } catch (e) {
    toast(errText(e), 'error');
  } finally {
    S.busy.delete('framework');
    render();
  }
}

async function toggleRef(key: string, on: boolean) {
  const v = S.view;
  if (!v || S.busy.has(key)) return;
  S.busy.add(key);
  render();
  try {
    S.view = await api.setRefOption(v.id, key, on);
    toast('REFramework setting saved. It applies the next time the game starts.');
  } catch (e) {
    toast(errText(e), 'error');
  } finally {
    S.busy.delete(key);
    render();
  }
}

async function toggleCheat(key: string, on: boolean) {
  const v = S.view;
  const cs = S.cheats;
  if (!v || !cs) return;
  const current = key === 'hotkeys' ? cs.hotkeys : cs.cheats.find((c) => c.id === key)?.on;
  if (current === on || S.busy.has('cheat:' + key)) return;
  S.busy.add('cheat:' + key);
  updateCheatPanel();
  try {
    S.cheats = await api.setCheat(v.id, key, on);
  } catch (e) {
    toast(errText(e), 'error');
  } finally {
    S.busy.delete('cheat:' + key);
    render();
  }
}

/** Refresh only the cheat panel and side card, so polling doesn't disturb the page. */
function updateCheatPanel() {
  if (S.page.kind !== 'game' || S.tab !== 'cheats' || !S.cheats) return;
  // Don't redraw under the cursor while a number is being typed or a slider dragged.
  const active = document.activeElement;
  if (active instanceof HTMLInputElement && active.closest('#cheat-panel')) return;
  const panel = document.getElementById('cheat-panel');
  if (panel) panel.innerHTML = renderCheats(S.cheats);
  renderSidebar();
}

setInterval(async () => {
  if (S.page.kind !== 'game' || !S.cheats?.supported || document.hidden || S.busy.size) return;
  const id = S.page.id;
  try {
    const cs = await api.cheatState(id);
    if (S.page.kind === 'game' && S.page.id === id && !S.busy.size) {
      S.cheats = cs;
      updateCheatPanel();
    }
  } catch {
    /* game folder briefly unavailable; try again next tick */
  }
}, 1500);

// Track external launches and exits even for games without a cheat engine.
setInterval(async () => {
  const view = S.view;
  if (!view || S.page.kind !== 'game' || S.page.id !== view.id || document.hidden || S.busy.size) return;
  try {
    const running = await api.gameRunning(view.id);
    if (S.view === view && S.page.kind === 'game' && S.page.id === view.id && !S.busy.size && running !== view.running) {
      view.running = running;
      if (S.looks) S.looks.running = running;
      render();
    }
  } catch {
    /* retry on the next tick */
  }
}, 2000);

async function addGameFromExe(exe: string, name?: string) {
  try {
    const id = await api.addGame(exe, name);
    await loadOverview();
    S.detected = S.detected?.map((d) => (d.exe === exe ? { ...d, added: true } : d)) ?? null;
    await go({ kind: 'game', id });
  } catch (e) {
    toast(errText(e), 'error');
  }
}

async function detect(rescan = false) {
  S.detecting = true;
  scanProgress = null;
  render();
  try {
    S.detected = await api.detectGames(rescan);
  } catch (e) {
    toast(errText(e), 'error');
  } finally {
    S.detecting = false;
    render();
  }
}

function gameMenu(anchor: HTMLElement) {
  if (S.page.kind !== 'game') return;
  const id = S.page.id;
  showMenu(anchor, [
    { label: 'Open game folder', icon: 'folderOpen', run: () => api.openGameFolder(id).catch((e) => toast(errText(e), 'error')) },
    { label: 'Save backups…', icon: 'archive', run: () => saveBackups(id) },
    { label: 'Import a mod folder…', icon: 'folderPlus', run: () => importFolder() },
    { label: 'Refresh', icon: 'refresh', run: () => refresh() },
    { label: 'Uninstall game…', icon: 'trash', danger: true, run: () => uninstallGame(id) },
    {
      label: 'Remove game from Hilt',
      icon: 'trash',
      danger: true,
      run: async () => {
        const r = await modal(
          'Remove this game from Hilt?',
          `<p>The game itself isn't touched. Hilt keeps its mod library, so adding the game again brings the mods back.</p>`,
          [
            { label: 'Cancel', value: 'cancel' },
            { label: 'Remove', value: 'ok', style: 'danger' },
          ],
        );
        if (!r || r.value !== 'ok') return;
        try {
          await api.removeGame(id);
          await loadOverview();
          await go({ kind: 'library' });
        } catch (e) {
          toast(errText(e), 'error');
        }
      },
    },
  ]);
}

function sizeText(n: number) {
  const i = Math.min(4, Math.floor(Math.log(Math.max(n, 1)) / Math.log(1024)));
  return (n / 1024 ** i).toFixed(i > 2 ? 2 : 0) + ' ' + ['B', 'KB', 'MB', 'GB', 'TB'][i];
}

async function uninstallGame(id: string) {
  let info: Awaited<ReturnType<typeof api.uninstallInfo>>;
  try {
    info = await api.uninstallInfo(id);
  } catch (e) {
    return toast(errText(e), 'error');
  }
  const p = info.plan;
  const body =
    p.kind === 'steam'
      ? `<p>${h(info.name)} was installed by Steam, so Steam removes it. Steam will ask you to confirm.</p>`
      : p.kind === 'uninstaller'
        ? `<p>${h(info.name)} has its own uninstaller. Hilt starts it and removes the game from the library when it's done.</p><p class="mono">${h(p.exe)}</p>`
        : `<p>This folder goes to the Recycle Bin${p.bytes ? ` (${sizeText(p.bytes)})` : ''}${p.download ? ', including the files Hilt downloaded' : ''}. Saves kept in Documents or AppData aren't touched.</p><p class="mono">${h(p.path)}</p>`;
  const r = await modal(`Uninstall ${info.name}?`, body, [
    { label: 'Cancel', value: 'cancel' },
    { label: p.kind === 'steam' ? 'Open Steam' : 'Uninstall', value: 'ok', style: 'danger' },
  ]);
  if (!r || r.value !== 'ok') return;
  try {
    toast(p.kind === 'folder' ? 'Moving to the Recycle Bin…' : 'Starting the uninstaller…');
    const msg = await api.uninstallGame(id);
    toast(msg);
    await loadOverview();
    if (!S.overview.games.some((g) => g.id === id)) await go({ kind: 'library' });
    else render();
  } catch (e) {
    toast(errText(e), 'error');
  }
}

async function saveBackups(id: string) {
  const game = S.overview.games.find(g => g.id === id);
  if (!game || S.busy.has('saves')) return;
  S.busy.add('saves');
  try {
    const backups = await api.saves(id, 'list');
    const choice = await modal(`Save backups · ${game.name}`, backups.length
      ? `<label>Backup to restore <select id="save-version">${backups.map(b=>`<option value="${h(b.name)}">${h(new Date(b.when).toLocaleString())}</option>`).join('')}</select></label>`
      : '<p>Back up this game’s saves on this PC. Hilt keeps up to five full backups.</p>', [
      {label:'Close',value:'close'}, ...(backups.length ? [{label:'Restore…',value:'restore'}] : []),
      {label:'Back up saves',value:'backup',style:'primary'}
    ]);
    if (!choice || choice.value === 'close') return;
    const selected = choice.form.querySelector<HTMLSelectElement>('#save-version');
    const version = selected?.value;
    if (choice.value === 'restore') {
      const confirm=await modal(`Restore saves for ${game.name}?`,`<p>The backup from ${h(selected?.selectedOptions[0]?.text)} will replace the current saved progress.</p>`,[
        {label:'Cancel',value:'cancel'},{label:'Restore saves',value:'restore',style:'danger'}
      ]);
      if(confirm?.value!=='restore')return;
    }
    toast(choice.value==='backup'?'Backing up saves…':'Restoring saves…');
    await api.saves(id, choice.value==='backup'?'backup':'restore', version);
    toast(choice.value==='backup'?'Save backup complete.':'Saves restored.');
  } catch(e) {toast(errText(e),'error');}
  finally {S.busy.delete('saves');}
}

async function importFolder() {
  const res = await open({ directory: true, multiple: false, title: 'Choose an extracted mod folder' });
  if (typeof res === 'string') await installFlow([res]);
}

async function deleteMod(modId: string) {
  const v = S.view;
  const m = v?.mods.find((x) => x.id === modId);
  if (!v || !m) return;
  const r = await modal(
    `Remove ${m.name}?`,
    `<p>${m.enabled ? 'Its files are taken out of the game folder first, and anything it replaced is restored. ' : ''}Then it's deleted from Hilt's library. The original download isn't touched.</p>`,
    [
      { label: 'Cancel', value: 'cancel' },
      { label: 'Remove mod', value: 'ok', style: 'danger' },
    ],
  );
  if (!r || r.value !== 'ok') return;
  try {
    S.view = await api.deleteMod(v.id, modId);
    S.selectedMod = null;
    await loadOverview();
    render();
    toast(`${m.name} removed.`);
  } catch (e) {
    toast(errText(e), 'error');
  }
}

document.addEventListener('click', async (e) => {
  const stepBtn = (e.target as HTMLElement).closest<HTMLButtonElement>('[data-cheatval] [data-step]');
  if (stepBtn && !stepBtn.disabled) {
    const box = stepBtn.closest<HTMLElement>('[data-cheatval]')!;
    const c = S.cheats?.cheats.find((x) => x.id === box.dataset.cheatval);
    if (c?.args) await setCheatValue(c.id, c.value + Number(stepBtn.dataset.step) * c.args.step);
    return;
  }
  const t = e.target as HTMLElement;

  const segBtn = t.closest<HTMLElement>('.seg-opt');
  if (segBtn) {
    e.stopPropagation();
    const segEl = segBtn.closest<HTMLElement>('.seg')!;
    const on = segBtn.dataset.val === 'on';
    if (!segBtn.classList.contains('sel') && !segEl.classList.contains('disabled')) {
      play(on ? 'on' : 'off');
      segEl.querySelectorAll('.seg-opt').forEach((b) => b.classList.toggle('sel', b === segBtn));
      segBtn.classList.toggle('on', on);
    }
    if (segEl.dataset.cheat) await toggleCheat(segEl.dataset.cheat, on);
    else if (segEl.dataset.toggle) await toggleMod(segEl.dataset.toggle, on);
    else if (segEl.dataset.ref) await toggleRef(segEl.dataset.ref, on);
    return;
  }

  if (t.closest('[data-sfx]')) {
    setMuted(!sfxMuted());
    sfxButton();
    if (!sfxMuted()) play('ok');
    return;
  }

  const win = t.closest<HTMLElement>('[data-win]');
  if (win) {
    const w = getCurrentWindow();
    if (win.dataset.win === 'min') await w.minimize();
    else if (win.dataset.win === 'max') await w.toggleMaximize();
    else await w.close();
    return;
  }

  const el = t.closest<HTMLElement>('[data-action]');
  if (!el) return;
  const a = el.dataset.action;
  switch (a) {
    case 'home':
      return go({ kind: 'library' });
    case 'downloads':
      return go({ kind: 'downloads' });
    case 'library-filter':
      S.libraryFilter=el.dataset.id??'all';return render();
    case 'assist-library':
      if (S.page.kind === 'game' && S.view) searchGameAcrossCollections(S.view.name);
      return go({ kind: 'assist' });
    case 'back': {
      const p = S.history.pop();
      if (p) {
        S.future.push(S.page);
        await go(p, false);
      }
      return;
    }
    case 'forward': {
      const p = S.future.pop();
      if (p) {
        S.history.push(S.page);
        await go(p, false);
      }
      return;
    }
    case 'open-game':
      return go({ kind: 'game', id: el.dataset.id! });
    case 'add-game':
      if (S.page.kind !== 'library') await go({ kind: 'library' });
      if (S.detected === null && !S.detecting) await detect();
      return;
    case 'detect':
      return detect(true);
    case 'detect-cancel':
      await api.cancelDetect();
      return;
    case 'add-detected':
      return addGameFromExe(el.dataset.exe!, el.dataset.name);
    case 'pick-exe': {
      const res = await open({ multiple: false, title: "Choose the game's .exe", filters: [{ name: 'Game', extensions: ['exe'] }] });
      if (typeof res === 'string') await addGameFromExe(res);
      return;
    }
    case 'install':
      return installFlow();
    case 'import-fluffy':
      return installFlow(S.fluffy.map((f) => f.path));
    case 'play':
      if (S.view) {
        try {
          await api.launchGame(S.view.id);
          toast('Starting the game…');
        } catch (err) {
          toast(errText(err), 'error');
        }
      }
      return;
    case 'stop-game':
      return stopGame();
    case 'game-menu':
      return gameMenu(el);
    case 'refresh':
      await refresh();
      return toast('Refreshed.');
    case 'cheat-apply': {
      await setCheatValue(el.dataset.id!, 1);
      const c = S.cheats?.cheats.find((x) => x.id === el.dataset.id);
      if (c) toast(`${c.label}: done.`);
      return;
    }
    case 'fw-install':
      return frameworkAction('install');
    case 'fw-install-zip':
      return frameworkAction('zip');
    case 'fw-remove':
      return frameworkAction('remove');
    case 'open-game-folder':
      if (S.view) api.openGameFolder(S.view.id).catch((err) => toast(errText(err), 'error'));
      return;
    case 'toggle-section': {
      const g = el.dataset.group!;
      if (S.collapsed.has(g)) S.collapsed.delete(g);
      else S.collapsed.add(g);
      return render();
    }
    case 'select-mod':
      S.selectedMod = S.selectedMod === el.dataset.mod ? null : el.dataset.mod!;
      return render();
    case 'pick-option':
      if (S.view) {
        try {
          S.view = await api.setModOption(S.view.id, el.dataset.mod!, el.dataset.opt!);
          render();
        } catch (err) {
          toast(errText(err), 'error');
        }
      }
      return;
    case 'open-mod-folder':
      if (S.view) api.openModFolder(S.view.id, el.dataset.mod!).catch((err) => toast(errText(err), 'error'));
      return;
    case 'delete-mod':
      return deleteMod(el.dataset.mod!);
    case 'tab':
      S.tab = el.dataset.tab === 'cheats' ? 'cheats' : el.dataset.tab === 'looks' ? 'looks' : 'mods';
      S.pickedTab = true;
      return render();
    case 'rs-install':
    case 'rs-import':
    case 'rs-remove':
      return looksAction(el.dataset.action);
    case 'rs-use':
      return useLook(el.dataset.rel!);
    case 'lm-apply':
    case 'lm-filter':
    case 'lm-refresh':
    case 'lm-reshade':
      if (S.view) {
        const out = await marketClick(el, S.view.id);
        if (out?.view) {
          S.looks = out.view;
          S.view = await api.gameView(S.view.id).catch(() => S.view);
        }
        if (out) toast(out.message, out.kind);
        render();
      }
      return;
    case 'rs-nexus':
      if (S.looks?.nexus_url) api.openNexus(S.looks.nexus_url).catch((err) => toast(errText(err), 'error'));
      return;
    case 'cheat-report':
      if (S.view) {
        const result = el.dataset.result === 'works' || el.dataset.result === 'broken' ? el.dataset.result : null;
        try {
          S.cheats = await api.reportCheat(S.view.id, el.dataset.key!, result);
          if (result === 'broken') toast('Marked as not working. Thanks, that tells Hilt which cheats need fixing.', 'warn');
        } catch (err) {
          toast(errText(err), 'error');
        }
        render();
      }
      return;
    case 'install-cheats':
      if (S.view) {
        try {
          S.cheats = await api.installCheats(S.view.id);
          toast(S.cheats?.reload_hint ? `Cheat engine installed. If the game is open, ${S.cheats.reload_hint}` : 'Cheat engine installed.');
        } catch (err) {
          toast(errText(err), 'error');
        }
        render();
      }
      return;
    case 'remove-cheats':
      if (S.view) {
        const r = await modal('Remove the cheat engine?', `<p>All cheats are switched off and ${h(S.cheats?.script_path ?? 'the script')} is deleted from the game. You can install it again any time.</p>`, [
          { label: 'Cancel', value: 'cancel' },
          { label: 'Remove', value: 'ok', style: 'danger' },
        ]);
        if (!r || r.value !== 'ok') return;
        try {
          S.cheats = await api.removeCheats(S.view.id);
          toast('Cheat engine removed.');
        } catch (err) {
          toast(errText(err), 'error');
        }
        render();
      }
      return;
  }
});

$<HTMLInputElement>('#search').addEventListener('input', (e) => {
  if(S.page.kind==='library'){S.libraryQuery=(e.target as HTMLInputElement).value;$('#main').innerHTML=renderLibrary();return;}
  if (S.page.kind === 'downloads') { downloadQuery((e.target as HTMLInputElement).value); return; }
  if (S.page.kind === 'assist') { assistQuery((e.target as HTMLInputElement).value); return; }
  S.search = (e.target as HTMLInputElement).value;
  if (S.page.kind === 'game') {
    $('#main').innerHTML = renderGame();
  }
});

document.addEventListener('keydown', (e) => {
  if (e.ctrlKey && e.key.toLowerCase() === 'f') {
    e.preventDefault();
    $<HTMLInputElement>('#search').focus();
  }
});

// Drag and drop files from Explorer.
getCurrentWebview()
  .onDragDropEvent((ev) => {
    const overlay = $('#drop-overlay');
    if (ev.payload.type === 'over' || ev.payload.type === 'enter') {
      if (S.page.kind === 'game') overlay.classList.add('show');
    } else if (ev.payload.type === 'drop') {
      overlay.classList.remove('show');
      if (S.page.kind === 'game' && S.tab === 'looks') void importLooks(ev.payload.paths);
      else if (S.page.kind === 'game') installFlow(ev.payload.paths);
      else toast('Open a game first, then drop mods on it.', 'warn');
    } else {
      overlay.classList.remove('show');
    }
  })
  .catch(() => {});

// ---------------- start ----------------

async function downloadsChanged() {
  await loadOverview();
  renderSidebar();
  if (S.page.kind === 'library') render();
  await refreshDownloads();
}
initSfx();
initDownloads(toast, downloadsChanged);
// Looks marketplace: re-render when its list, thumbnails or apply progress change.
initMarket(() => {
  if (S.page.kind === 'game' && S.tab === 'looks') render();
});
void listen('downloads-updated', downloadsChanged);
void listen<Parameters<typeof captureDownload>[0]>('download-link', async ({payload}) => {
  captureDownload(payload);
  await go({kind:'downloads'});
});

(async () => {
  renderChrome();
  try {
    await loadOverview();
  } catch (e) {
    toast(errText(e), 'error');
  }
  const sel = S.overview.selected;
  if (sel && S.overview.games.some((g) => g.id === sel)) {
    S.page = { kind: 'game', id: sel };
    render();
    await loadGame(sel);
  } else {
    render();
    if (!S.overview.games.length) await detect();
  }
  // Fetch artwork for the library cards in the background.
  for (const g of S.overview.games) {
    if (!S.art[g.id]) {
      api.gameArt(g.id).then((a) => {
        S.art[g.id] = a;
        render();
      }).catch(() => {});
    }
  }
})();
