import '@fontsource-variable/plus-jakarta-sans';
import './styles.css';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { getCurrentWebview } from '@tauri-apps/api/webview';
import { open } from '@tauri-apps/plugin-dialog';
import { api, type Art, type CheatRow, type CheatState, type Detected, type FoundArchive, type GameView, type Group, type ModView, type Overview } from './api';
import { icon, mark, type IconName } from './icons';

// ---------------- state ----------------

type Page = { kind: 'library' } | { kind: 'game'; id: string };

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
  collapsed: new Set<string>(),
  busy: new Set<string>(),
  tab: 'mods' as 'mods' | 'cheats',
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
    const done = (v: string | null) => {
      const form = root.querySelector<HTMLElement>('.modal-body')!;
      root.classList.remove('open');
      setTimeout(() => (root.innerHTML = ''), 150);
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
  return a.kind === b.kind && (a.kind === 'library' || (b.kind === 'game' && a.id === b.id));
}

async function go(p: Page, push = true) {
  if (push && !samePage(p, S.page)) {
    S.history.push(S.page);
    S.future = [];
  }
  S.page = p;
  S.selectedMod = null;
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
    const [view, fluffy, cheats] = await Promise.all([
      api.gameView(id),
      api.fluffyArchives(id),
      api.cheatState(id).catch(() => null),
    ]);
    S.view = view;
    S.fluffy = fluffy;
    if (S.cheatsFor !== id) {
      // First time on this game: open the Cheats tab if this game has cheats.
      S.tab = cheats?.supported ? 'cheats' : 'mods';
      S.cheatsFor = id;
    }
    S.cheats = cheats;
    if (!S.art[id]) S.art[id] = await api.gameArt(id).catch(() => ({ wallpaper: null, logo: null }));
  } catch (e) {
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
}

function updateArrows() {
  const [back, fwd] = document.querySelectorAll<HTMLButtonElement>('.nav-arrows .icon-btn');
  back.disabled = S.history.length === 0;
  fwd.disabled = S.future.length === 0;
}

function coverTile(id: string, name: string, size: 'sm' | 'lg') {
  const logo = S.art[id]?.logo;
  if (logo) return `<div class="cover ${size}"><img src="${logo}" alt="" /></div>`;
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
        ${S.cheats?.supported ? `<button class="side-item ${S.tab === 'cheats' ? 'active' : ''}" data-action="tab" data-tab="cheats">${icon('zap', 19)}<span>Cheats</span>${cheatsOnCount() ? `<span class="count on">${cheatsOnCount()} on</span>` : ''}</button>` : ''}
        <button class="side-item ${S.tab === 'mods' ? 'active' : ''}" data-action="tab" data-tab="mods">${icon('sliders', 19)}<span>Mods</span><span class="count">${S.view?.mods.length ?? g.mods}</span></button>
        <button class="side-item" data-action="open-game-folder">${icon('folderOpen', 19)}<span>Game folder</span>${icon('external', 14, 'trail')}</button>
      </div>`
        : ''
    }
    <nav class="side-nav">
      <button class="side-link ${S.page.kind === 'library' ? 'active' : ''}" data-action="home">${icon('library', 21)}<span>Library</span></button>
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

// ---------------- render: library page ----------------

function renderLibrary() {
  const games = S.overview.games;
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
        <div><h3>Find games on this PC</h3><p class="sub">Looks on your Desktop, Downloads, Games folders and Steam libraries.</p></div>
        <button class="pill ghost" data-action="detect" ${S.detecting ? 'disabled' : ''}>${icon(S.detecting ? 'spinner' : 'refresh', 16, S.detecting ? 'spin' : '')}${S.detecting ? 'Scanning…' : 'Scan'}</button>
      </div>
      ${
        det === null
          ? ''
          : det.length === 0
            ? `<div class="empty-line">No supported games found. Use <b>Pick game exe</b> to add one by hand.</div>`
            : det
                .map(
                  (d) => `<div class="detect-row">
                  ${icon('gamepad', 20)}
                  <div class="grow"><div class="t">${h(d.name)}</div><div class="s mono">${h(d.exe)}</div></div>
                  ${d.added ? `<span class="tag ok">${icon('check', 14)}Added</span>` : `<button class="pill primary sm" data-action="add-detected" data-exe="${h(d.exe)}">Add</button>`}
                </div>`,
                )
                .join('')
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
              <button class="pill dark" data-action="play" ${v.running ? 'disabled' : ''}>${icon('play', 17)}${v.running ? 'Running' : 'Play'}</button>
              <button class="pill dark icon-only" data-action="game-menu" title="More">${icon('chevronDown', 18)}</button>
            </div>
          </div>
        </div>
        <span class="grow"></span>
        <button class="icon-btn round" data-action="refresh" title="Refresh">${icon('refresh', 18)}</button>
      </div>
    </div>
    ${v.running && S.tab !== 'cheats' ? `<div class="banner warn">${icon('warn', 20)}<div class="grow"><b>The game is running.</b><div class="s">Mods can be turned on or off after you close it.</div></div></div>` : ''}
    <div class="content">
      <div class="col-main">${S.tab === 'cheats' && S.cheats?.supported ? `<div id="cheat-panel">${renderCheats(S.cheats)}</div>` : fluffyBanner + sections + empty}</div>
      <div class="col-side">${statusCard(v)}${S.tab === 'cheats' && S.cheats?.supported ? cheatInfoCard(S.cheats) : detailCard(sel)}</div>
    </div>
  </section>`;
}

function statusRow(label: string, value: string, good: boolean | null) {
  const ic = good === null ? '' : icon(good ? 'ok' : 'no', 16, good ? 'good' : 'bad');
  return `<div class="st-row"><span class="st-label">${label}</span><span class="st-val">${ic}${value}</span></div>`;
}

function statusCard(v: GameView) {
  const f = v.frameworks;
  const refOpt = (label: string, key: string, val: boolean | null, help: string) =>
    `<div class="st-row toggle"><span class="st-label">${label}<span class="help">${help}</span></span>
      ${val === null ? `<span class="st-val muted">—</span>` : seg(val, `data-ref="${key}"`, S.busy.has(key), v.running || !f.reframework)}</div>`;
  return `<div class="card">
    <div class="card-head">${icon('layers', 18)}<span>Game status</span></div>
    <div class="card-group">
      <div class="group-label">FRAMEWORKS</div>
      ${statusRow('REFramework', f.reframework ? `Installed${f.reframework_revision ? ` · ${h(f.reframework_revision)}` : ''}` : 'Not found', f.reframework)}
      ${statusRow('ReShade', f.reshade ? 'Installed' : 'Not found', f.reshade ? true : null)}
      ${f.fluffy_version !== null ? statusRow('Fluffy Mod Manager', `${h(f.fluffy_version || 'Found')} · not used by Hilt`, null) : ''}
      ${f.vortex_files ? statusRow('Vortex', `${f.vortex_files} files managed`, null) : ''}
    </div>
    <div class="card-group">
      <div class="group-label">REFRAMEWORK SETTINGS</div>
      ${refOpt('Loose File Loader', 'LooseFileLoader_Enabled', f.loose_file_loader, 'Needed for natives mods')}
      ${refOpt('Load PAK folder', 'IntegrityCheckBypass_LoadPakDirectory', f.load_pak_directory, 'Needed for PAK mods')}
    </div>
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
    return `<div class="banner warn">${icon('warn', 20)}<div class="grow"><b>${h(cs.framework)} isn't installed in this game folder.</b><div class="s">Hilt's cheats for this game run inside ${h(cs.framework)}. Install it as a mod first.</div></div></div>`;
  }
  if (!cs.installed) {
    return `<div class="banner">${icon('zap', 20)}<div class="grow"><b>Install Hilt's cheat engine into the game</b><div class="s">Adds one script, ${h(cs.script_path)}. You can remove it any time.</div></div><button class="pill primary sm" data-action="install-cheats">Install</button></div>`;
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
  return `<div class="live-pill off"><span class="dot"></span>Game isn't running. Set your cheats now; they apply when you load in.</div>`;
}

function cheatRow(cs: CheatState, c: CheatRow): string {
  const readout = cheatReadout(cs, c);
  const tip = c.notes ? `${c.help}\n\n${c.verified ? 'Checked in game' : 'Not checked in game yet'}: ${c.notes}` : c.help;
  return `<div class="row ${c.on ? 'is-on' : ''}">
    <span class="row-bolt">${icon('zap', 16)}</span>
    <span class="row-name">${h(c.label)}</span>
    <span class="row-info" title="${h(tip)}">${icon('info', 15)}</span>
    ${c.verified ? '' : `<span class="chip untested" title="Not checked in game yet">untested</span>`}
    <span class="grow"></span>
    ${readout ? `<span class="readout">${h(readout)}</span>` : ''}
    ${seg(c.on, `data-cheat="${h(c.id)}"`, S.busy.has('cheat:' + c.id), !cs.installed)}
    <span class="chip key">${h(c.key)}</span>
  </div>`;
}

function renderCheats(cs: CheatState): string {
  // Sections in the order categories first appear in cheats.toml.
  const groups = new Map<string, CheatRow[]>();
  for (const c of cs.cheats) groups.set(c.category, [...(groups.get(c.category) ?? []), c]);
  const sections = [...groups]
    .map(
      ([cat, list]) => `<div class="section">
      <div class="section-head static">${icon('zap', 17)}<span class="t">${h(cat)}</span><span class="hint">Applied by Hilt's ${h(cs.framework)} script</span><span class="grow"></span><span class="n">${list.filter((c) => c.on).length}/${list.length} on</span></div>
      <div class="rows">${list.map((c) => cheatRow(cs, c)).join('')}</div>
    </div>`,
    )
    .join('');
  return `${cheatBanner(cs)}
    ${sections}
    ${cs.problems.length ? `<div class="note warn">${icon('warn', 16)}<span>${cs.problems.map(h).join('<br/>')}</span></div>` : ''}`;
}

function hotkeyRange(cs: CheatState): string {
  const keys = cs.cheats.map((c) => c.key);
  return keys.length > 1 ? `${keys[0]} to ${keys[keys.length - 1]}` : (keys[0] ?? '');
}

function cheatInfoCard(cs: CheatState): string {
  return `<div class="card">
    <div class="card-head">${icon('zap', 18)}<span>Cheat engine</span></div>
    <div class="card-group">
      <div class="st-row toggle"><span class="st-label">Hotkeys<span class="help">${h(hotkeyRange(cs))} toggle cheats in game</span></span>
        ${seg(cs.hotkeys, 'data-cheat="hotkeys"', S.busy.has('cheat:hotkeys'), !cs.installed)}</div>
      ${cs.menu_hint ? `<div class="st-row"><span class="st-label">In-game menu</span><span class="st-val">${h(cs.menu_hint)}</span></div>` : ''}
      <div class="st-row"><span class="st-label">Checked in game</span><span class="st-val">${cs.cheats.filter((c) => c.verified).length} of ${cs.cheats.length}</span></div>
    </div>
    <p class="desc small">Hilt's own cheats, written for this game. They change values only while the game runs and never touch your save files directly. Turning a cheat off stops it straight away. Cheats marked untested haven't been confirmed in game yet.</p>
    ${cs.installed ? `<button class="pill ghost sm danger" data-action="remove-cheats">${icon('trash', 15)}Remove cheat engine</button>` : ''}
  </div>`;
}

function render() {
  renderSidebar();
  $('#main').innerHTML = S.page.kind === 'library' ? renderLibrary() : renderGame();
  const search = $<HTMLInputElement>('#search');
  search.disabled = S.page.kind !== 'game';
  search.placeholder = S.page.kind === 'game' ? 'Search mods' : 'Open a game to search its mods';
  updateArrows();
}

// ---------------- actions ----------------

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

async function addGameFromExe(exe: string) {
  try {
    const id = await api.addGame(exe);
    await loadOverview();
    S.detected = S.detected?.map((d) => (d.exe === exe ? { ...d, added: true } : d)) ?? null;
    await go({ kind: 'game', id });
  } catch (e) {
    toast(errText(e), 'error');
  }
}

async function detect() {
  S.detecting = true;
  render();
  try {
    S.detected = await api.detectGames();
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
    { label: 'Import a mod folder…', icon: 'folderPlus', run: () => importFolder() },
    { label: 'Refresh', icon: 'refresh', run: () => refresh() },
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
  const t = e.target as HTMLElement;

  const segBtn = t.closest<HTMLElement>('.seg-opt');
  if (segBtn) {
    e.stopPropagation();
    const segEl = segBtn.closest<HTMLElement>('.seg')!;
    const on = segBtn.dataset.val === 'on';
    if (segEl.dataset.cheat) await toggleCheat(segEl.dataset.cheat, on);
    else if (segEl.dataset.toggle) await toggleMod(segEl.dataset.toggle, on);
    else if (segEl.dataset.ref) await toggleRef(segEl.dataset.ref, on);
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
      return detect();
    case 'add-detected':
      return addGameFromExe(el.dataset.exe!);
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
          setTimeout(() => S.page.kind === 'game' && loadGame(S.page.id), 4000);
        } catch (err) {
          toast(errText(err), 'error');
        }
      }
      return;
    case 'game-menu':
      return gameMenu(el);
    case 'refresh':
      await refresh();
      return toast('Refreshed.');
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
      S.tab = el.dataset.tab === 'cheats' ? 'cheats' : 'mods';
      return render();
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
      if (S.page.kind === 'game') installFlow(ev.payload.paths);
      else toast('Open a game first, then drop mods on it.', 'warn');
    } else {
      overlay.classList.remove('show');
    }
  })
  .catch(() => {});

// ---------------- start ----------------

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
