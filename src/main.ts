import '@fontsource-variable/plus-jakarta-sans';
import './styles.css';
import { invoke } from '@tauri-apps/api/core';
import { captureDownload, downloadQuery, enterFind, initDownloads, mountDownloads, refreshDownloads } from './downloads';
import { assistQuery, mountAssist, searchGameAcrossCollections } from './assist-library';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { getCurrentWebview } from '@tauri-apps/api/webview';
import { listen } from '@tauri-apps/api/event';
import { open } from '@tauri-apps/plugin-dialog';
import { api, type Art, type CheatRow, type CheatState, type Detected, type DetectSource, type Engine, type FoundArchive, type GameView, type Group, type ModView, type Overview, type ReshadeView } from './api';
import { icon, mark, type IconName } from './icons';
import { mountControllers } from './controllers';
import { allQuery, mountAllGames, mountGameEntry } from './all-games';
import { initPadNav } from './padnav';
import { initMarket, installReshade, marketClick, marketHtml } from './looks-market';
import './cheat-reports.css';
import './motion.css';
import './cloud-fixes.css';
import { initAccount, mountAccount } from './account';
import { cloudSaves } from './cloud-saves';
import { gameFixes } from './fixes-ui';
import { initSfx, play, setMuted, sfxMuted, setVolume, sfxVolume, soundNames, type Sfx } from './sfx';

// ---------------- state ----------------

type Page = { kind: 'account' } | { kind: 'overlay' } | { kind: 'controllers' } | { kind: 'library' } | { kind: 'assist' } | { kind: 'downloads' } | { kind: 'all' } | { kind: 'entry'; n: number } | { kind: 'game'; id: string };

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
  if (a.kind === 'entry' && b.kind === 'entry') return a.n === b.n;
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

type WidgetPrefs = {
  Background: string;
  FontFamily: string;
  FontSize: number;
  Height: number;
  CornerRadius: number;
  DesktopPosition: string;
  HorizontalMargin: number;
  HorizontalPadding: number;
  AccentColor: string;
  WarningColor: string;
  CriticalColor: string;
  FollowWindowsTheme: boolean;
  PinnedTrayIcons: string[];
  ClockFormat: string;
  ClockLocale: string;
  Cpu: boolean;
  Memory: boolean;
  Gpu: boolean;
  Battery: boolean;
  Tray: boolean;
  Workspaces: boolean;
  WorkspaceNames: string;
  Media: boolean;
  MediaWidth: number;
  InlineStats: boolean;
  WarningPercent: number;
  CriticalPercent: number;
  SampleSeconds: number;
  Weather: boolean;
  WeatherCity: string;
  EstimateWeatherByIP: boolean;
  Fahrenheit: boolean;
  Widgets?: { Id: string; Show: boolean; Color: string }[];
  BarCornerRadius?: number;
  EdgeGap?: number;
  SyncTaskbar?: boolean;
  SolidBar?: boolean;
  KeepWindowsTaskbar?: boolean;
  FloatOverWindows?: boolean;
  ExtraApps?: string[];
  HiddenApps?: string[];
};

type OverlayStatus = {
  hidden_metrics: string[]; running: boolean; gaming: boolean;
  temperatures: boolean; desktop: boolean; layout: string; style: string; hud: boolean; memory_card: boolean; position: string; startup: boolean;
  widgets: WidgetPrefs;
};

const DEFAULT_WIDGETS: WidgetPrefs = {
  Background: '#20252b',
  FontFamily: 'Consolas',
  FontSize: 10,
  Height: 36,
  CornerRadius: 7,
  DesktopPosition: 'top',
  HorizontalMargin: 0,
  HorizontalPadding: 5,
  AccentColor: '#91c290',
  WarningColor: '#F0AD4E',
  CriticalColor: '#DE676A',
  FollowWindowsTheme: false,
  PinnedTrayIcons: [],
  ClockFormat: 'ddd dd MMM h:mm tt',
  ClockLocale: 'en-GB',
  Cpu: true,
  Memory: true,
  Gpu: true,
  Battery: true,
  Tray: true,
  Workspaces: true,
  WorkspaceNames: '1,2,3,4,5,6,7,8,9',
  Media: true,
  MediaWidth: 240,
  InlineStats: false,
  WarningPercent: 75,
  CriticalPercent: 90,
  SampleSeconds: 3,
  Weather: true,
  WeatherCity: '',
  EstimateWeatherByIP: true,
  Fahrenheit: false,
};

async function mountOverlay() {
  const main = $('#main');
  if (main.querySelector('[data-overlay-page]')) return;
  main.innerHTML = '<section class="overlay-page" data-overlay-page><h1>Overlay settings</h1><div class="card" data-overlay-body>Loading settings…</div></section>';
  const body = main.querySelector<HTMLElement>('[data-overlay-body]')!;
  try {
    const status = await invoke<OverlayStatus>('overlay_status');
    const w: WidgetPrefs = { ...DEFAULT_WIDGETS, ...(status.widgets || {}) };
    const metrics = ["FPS", "CPU", "GPU", "VRAM", "RAM", "Battery", "Clock"];
    const describe = (s: OverlayStatus) => s.gaming ? 'Game mode active' :
      s.running ? (s.desktop ? 'Desktop bar active' : 'Desktop bar disabled') : 'Overlay stopped';
    const actions: [string, string][] = [
      ['toggle', status.running ? 'Stop overlay' : 'Start overlay'],
      ['toggle-visibility', 'Show / hide'],
      ['preview', 'Preview game HUD'],
      ['system-stats', 'System stats'],
      ['script-launcher', 'Script launcher'],
      ['config-widget', 'Native panel'],
    ];
    body.innerHTML = `
      <div class="overlay-head">
        <div>
          <p class="overlay-hint">Toggle the running overlay anytime with <kbd>Ctrl</kbd> + <kbd>Alt</kbd> + <kbd>H</kbd>.</p>
          <p class="overlay-status-row">
            <span class="overlay-badge" role="status" data-overlay-status>${h(describe(status))}</span>
            <span class="overlay-live" data-overlay-live>Live · Changes apply automatically</span>
          </p>
        </div>
        <button class="pill ghost" type="button" data-reset-overlay>Reset overlay defaults</button>
      </div>
      <label class="overlay-setting"><input type="checkbox" name="startup" ${status.startup ? 'checked' : ''}> Start overlay when Hilt opens</label>
      <div class="overlay-tools">${actions.map(([id, label]) =>
        `<button class="pill ghost" type="button" data-overlay-tool="${id}">${label}</button>`).join('')}</div>
      <nav class="overlay-tools overlay-tabs" aria-label="Settings sections">${['Desktop overlay','Game HUD','UI sounds'].map((name,i) => `<button type="button" class="pill ghost" data-settings-view="${i}" aria-pressed="${i === 0}">${name}</button>`).join('')}</nav>
      <div data-settings-panel="0"><div class="overlay-preview-wrap">
        <div class="overlay-preview-label" data-preview-caption>Desktop bar layout preview</div>
        <div class="desktop-stage"><img data-native-bar hidden alt="Live desktop overlay">
        <div class="overlay-preview-bar" data-overlay-preview></div></div>
      </div>


        <section class="overlay-section">
          <h2>Desktop bar appearance</h2>
          <label class="overlay-setting"><span>Desktop bar position</span><select name="desktop-edge"><option value="top">Top of screen</option><option value="bottom" ${w.DesktopPosition === 'bottom' ? 'selected' : ''}>Bottom of screen</option><option value="left" ${w.DesktopPosition === 'left' ? 'selected' : ''}>Left edge (vertical)</option><option value="right" ${w.DesktopPosition === 'right' ? 'selected' : ''}>Right edge (vertical)</option></select></label>
          <label class="overlay-setting"><input type="checkbox" name="desktop" ${status.desktop ? 'checked' : ''}> Show the desktop bar outside games</label>
          <label class="overlay-range"><span>Bar size</span><input type="range" name="w-height" min="16" max="60" value="${w.Height}"><output data-out="w-height">${w.Height} px</output></label>
          <label class="overlay-range"><span>Corner radius</span><input type="range" name="w-radius" min="1" max="25" value="${w.CornerRadius}"><output data-out="w-radius">${w.CornerRadius} px</output></label>
          <label class="overlay-range"><span>Font size</span><input type="range" name="w-font" min="8" max="16" value="${w.FontSize}"><output data-out="w-font">${w.FontSize} pt</output></label>
          <label class="overlay-range"><span>Side margin</span><input type="range" name="w-margin" min="0" max="80" value="${w.HorizontalMargin}"><output data-out="w-margin">${w.HorizontalMargin} px</output></label>
          <div class="overlay-colors">
            <label class="overlay-color"><span>Bar color</span><input type="color" name="w-bg" value="${h(w.Background)}"><code data-out="w-bg">${h(w.Background)}</code></label>
            <label class="overlay-color"><span>Accent color</span><input type="color" name="w-accent" value="${h(w.AccentColor)}"><code data-out="w-accent">${h(w.AccentColor)}</code></label>
          </div>
          <label class="overlay-setting"><input type="checkbox" name="w-theme" ${w.FollowWindowsTheme ? 'checked' : ''}> Follow Windows light/dark theme</label>
        </section>

      </div><div data-settings-panel="1" hidden><section class="overlay-section">
          <h2>Game HUD &amp; behavior</h2>
          <label class="overlay-setting"><input type="checkbox" name="hud" ${status.hud ? 'checked' : ''}> Show the click-through HUD while gaming</label>
          <div class="overlay-chips-grid">${metrics.map(name => `<label class="overlay-check-card"><input type="checkbox" name="metric-${name}" ${status.hidden_metrics.includes(name.toLowerCase()) ? '' : 'checked'}>${name}</label>`).join('')}</div>
          <label class="overlay-setting"><span>Game HUD style</span><select name="style"><option value="pill">Compact pill (one line)</option><option value="rings" ${status.style === 'rings' ? 'selected' : ''}>Pill with rings</option><option value="card" ${status.style === 'card' ? 'selected' : ''}>Large card</option></select></label>
          <label class="overlay-setting" data-card-only><input type="checkbox" name="memory-card" ${status.memory_card ? 'checked' : ''}> Memory card in game HUD</label>
          <label class="overlay-setting"><input type="checkbox" name="temperatures" ${status.temperatures ? 'checked' : ''}> Show CPU &amp; GPU temperatures</label>
          <label class="overlay-setting" data-card-only><span>Card layout</span><select name="layout"><option value="strip">Horizontal strip</option><option value="grid" ${status.layout === 'grid' ? 'selected' : ''}>Two-column cards</option></select></label>
          <label class="overlay-setting"><span>HUD position</span><select name="position">${['top-left','top-center','top-right','bottom-left','bottom-center','bottom-right'].map(p =>
            `<option value="${p}" ${p === status.position ? 'selected' : ''}>${p.replace('top-', 'Top ').replace('bottom-', 'Bottom ')}</option>`).join('')}</select></label>
        </section>
      </div>

      <section data-settings-panel="0" class="overlay-section">
        <h2>Desktop bar widgets</h2>
        <div class="overlay-chips-grid">
          <label class="overlay-check-card"><input type="checkbox" name="w-media" ${w.Media ? 'checked' : ''}><span><strong>Media &amp; controls</strong><small>Track title + prev / play-pause / next</small></span></label>
          <label class="overlay-check-card"><input type="checkbox" name="w-cpu" ${w.Cpu ? 'checked' : ''}><span><strong>CPU</strong><small>Processor load meter</small></span></label>
          <label class="overlay-check-card"><input type="checkbox" name="w-memory" ${w.Memory ? 'checked' : ''}><span><strong>RAM</strong><small>Memory usage meter</small></span></label>
          <label class="overlay-check-card"><input type="checkbox" name="w-gpu" ${w.Gpu ? 'checked' : ''}><span><strong>GPU</strong><small>Graphics temperature</small></span></label>
          <label class="overlay-check-card"><input type="checkbox" name="w-battery" ${w.Battery ? 'checked' : ''}><span><strong>Battery</strong><small>Charge percentage</small></span></label>
          <label class="overlay-check-card"><input type="checkbox" name="w-weather" ${w.Weather ? 'checked' : ''}><span><strong>Weather</strong><small>Local forecast pill</small></span></label>
          <label class="overlay-check-card"><input type="checkbox" name="w-workspaces" ${w.Workspaces ? 'checked' : ''}><span><strong>Workspaces</strong><small>Active workspace chip</small></span></label>
          <label class="overlay-check-card"><input type="checkbox" name="w-tray" ${w.Tray ? 'checked' : ''}><span><strong>System tray</strong><small>Tray chevron &amp; pinned icons</small></span></label>
        </div>
        <div class="overlay-subgrid">
          <label class="overlay-setting"><input type="checkbox" name="w-inline" ${w.InlineStats ? 'checked' : ''}> Inline text stats (instead of rings)</label>
          <label class="overlay-setting"><input type="checkbox" name="w-fahrenheit" ${w.Fahrenheit ? 'checked' : ''}> Weather in °F</label>
          <label class="overlay-range"><span>Sample interval</span><input type="range" name="w-sample" min="2" max="30" value="${w.SampleSeconds}"><output data-out="w-sample">${w.SampleSeconds} s</output></label>
          <label class="overlay-range"><span>Media width</span><input type="range" name="w-media-w" min="80" max="400" value="${w.MediaWidth}"><output data-out="w-media-w">${w.MediaWidth} px</output></label>
          <label class="overlay-setting"><span>Weather city</span><input type="text" class="overlay-text" name="w-city" value="${h(w.WeatherCity)}" placeholder="Auto (Windows location / IP)"></label>
        </div>
        <h2>Widget details</h2>
        <label class="overlay-setting"><span>Pinned tray icons (comma-separated)</span><input class="overlay-text" name="pins" value="${h(w.PinnedTrayIcons.join(', '))}"></label>
        <label class="overlay-setting"><input type="checkbox" name="estimate" ${w.EstimateWeatherByIP ? 'checked' : ''}> Estimate weather location by IP</label>
        ${([['HorizontalPadding','Bar padding',1,40],['WarningPercent','Warning threshold (%)',10,99],['CriticalPercent','Critical threshold (%)',10,100]] as const).map(([key,label,min,max]) => `<label class="overlay-range"><span>${label}</span><input type="range" name="${key}" min="${min}" max="${max}" value="${w[key]}"><output data-out="${key}">${w[key]}</output></label>`).join('')}
        ${(['WarningColor','CriticalColor'] as const).map(key => `<label class="overlay-color"><span>${key === 'WarningColor' ? 'Warning color' : 'Critical color'}</span><input type="color" name="${key}" value="${h(w[key])}"></label>`).join('')}
        ${[['ClockFormat','Clock format'],['ClockLocale','Clock locale'],['WorkspaceNames','Workspace names'],['FontFamily','Font family']].map(([key,label]) => `<label class="overlay-setting"><span>${label}</span><input class="overlay-text" name="${key}" value="${h(String(w[key as keyof WidgetPrefs]))}"></label>`).join('')}
      </section>
      <section data-settings-panel="2" hidden class="overlay-section"><h2>UI sounds</h2>
      <label class="overlay-setting"><input type="checkbox" name="sound-enabled" ${sfxMuted() ? '' : 'checked'}> Enable interface sounds</label>
      <label class="overlay-range">Volume<input name="sound-volume" type="range" min="0" max="100" value="${Math.round(sfxVolume()*100)}"><output>${Math.round(sfxVolume()*100)}%</output></label>
      <div class="overlay-tools">${soundNames().map(name => `<button class="pill ghost" data-audition="${name}">Play ${name}</button>`).join('')}</div></section>`;

    const q = <T extends HTMLElement>(sel: string) => body.querySelector<T>(sel)!;
    const val = (name: string) => q<HTMLInputElement>(`[name="${name}"]`).value;
    const chk = (name: string) => q<HTMLInputElement>(`[name="${name}"]`).checked;
    // Memory card and card layout only apply to the large card style.
    const syncStyle = () => {
      const card = q<HTMLSelectElement>('[name=style]').value === 'card';
      body.querySelectorAll<HTMLElement>('[data-card-only]').forEach(el => { el.hidden = !card; });
    };
    q<HTMLSelectElement>('[name=style]').addEventListener('change', syncStyle);
    syncStyle();

    const readWidgets = (): WidgetPrefs => ({
      ...w,
      WarningPercent: Number(val('WarningPercent')), CriticalPercent: Math.max(Number(val('CriticalPercent')), Number(val('WarningPercent'))),
      HorizontalPadding: Number(val('HorizontalPadding')), EstimateWeatherByIP: chk('estimate'),
      PinnedTrayIcons: val('pins').split(',').map(s => s.trim()).filter(Boolean), WarningColor: val('WarningColor'), CriticalColor: val('CriticalColor'),
      ClockFormat: val("ClockFormat"), ClockLocale: val("ClockLocale"), WorkspaceNames: val("WorkspaceNames"), FontFamily: val("FontFamily"),
      DesktopPosition: val('desktop-edge'),
      Height: Number(val('w-height')),
      CornerRadius: Number(val('w-radius')),
      FontSize: Number(val('w-font')),
      HorizontalMargin: Number(val('w-margin')),
      Background: val('w-bg'),
      AccentColor: val('w-accent'),
      FollowWindowsTheme: chk('w-theme'),
      Media: chk('w-media'),
      MediaWidth: Number(val('w-media-w')),
      Cpu: chk('w-cpu'),
      Memory: chk('w-memory'),
      Gpu: chk('w-gpu'),
      Battery: chk('w-battery'),
      Weather: chk('w-weather'),
      WeatherCity: val('w-city').trim(),
      Fahrenheit: chk('w-fahrenheit'),
      Workspaces: chk('w-workspaces'),
      Tray: chk('w-tray'),
      InlineStats: chk('w-inline'),
      SampleSeconds: Number(val('w-sample')),
    });

    const frame = q<HTMLImageElement>('[data-native-bar]');
    const stage = q<HTMLElement>('.desktop-stage');
    const layout = q<HTMLElement>('[data-overlay-preview]');
    const caption = q<HTMLElement>('[data-preview-caption]');
    let revision = 0;
    const renderPreview = () => {
      revision++;
      frame.hidden = true;
      layout.hidden = false;
      caption.textContent =  'Desktop bar layout preview';
      const cur = readWidgets();
      for (const key of ['WarningPercent','CriticalPercent','HorizontalPadding'] as const) q(`[data-out="${key}"]`).textContent = String(cur[key]);
      q<HTMLInputElement>('[name=CriticalPercent]').value = String(cur.CriticalPercent);
      q('[data-out="w-height"]').textContent = `${cur.Height} px`;
      q('[data-out="w-radius"]').textContent = `${cur.CornerRadius} px`;
      q('[data-out="w-font"]').textContent = `${cur.FontSize} pt`;
      q('[data-out="w-margin"]').textContent = `${cur.HorizontalMargin} px`;
      q('[data-out="w-bg"]').textContent = cur.Background;
      q('[data-out="w-accent"]').textContent = cur.AccentColor;
      q('[data-out="w-sample"]').textContent = `${cur.SampleSeconds} s`;
      q('[data-out="w-media-w"]').textContent = `${cur.MediaWidth} px`;

      const bar = q<HTMLElement>('[data-overlay-preview]');
      stage.style.justifyContent = cur.DesktopPosition === 'bottom' ? 'flex-end' : 'flex-start';
      const vertical = cur.DesktopPosition === 'left' || cur.DesktopPosition === 'right';
      stage.dataset.edge = cur.DesktopPosition;
      stage.style.alignItems = vertical ? (cur.DesktopPosition === 'left' ? 'flex-start' : 'flex-end') : 'stretch';
      stage.style.paddingBlock = (vertical ? cur.HorizontalMargin : 0) + 'px';
      stage.style.paddingInline = (vertical ? 0 : cur.HorizontalMargin) + 'px';
      const lightTheme = cur.FollowWindowsTheme && matchMedia('(prefers-color-scheme: light)').matches;
      const bg = lightTheme ? '#eceef2' : cur.Background;
      const light = parseInt(bg.slice(1,3),16)*0.299 + parseInt(bg.slice(3,5),16)*0.587 + parseInt(bg.slice(5,7),16)*0.114 > 145;
      bar.style.fontFamily = cur.FontFamily;
      bar.style.paddingInline = cur.HorizontalPadding + "px";
      bar.style.background = bg;
      bar.style.color = light ? '#181b20' : '#e6e8eb';
      bar.style.borderRadius = `${cur.CornerRadius}px`;
      bar.style.minHeight = `${cur.Height}px`;
      bar.style.fontSize = cur.FontSize + 'pt';
      bar.style.opacity = chk('desktop') ? '1' : '0.45';

      const pillStyle = `border-radius:${Math.max(3, cur.CornerRadius - 1)}px;background:${light ? 'rgba(0,0,0,0.08)' : 'rgba(255,255,255,0.08)'}`;
      bar.innerHTML = `
        <div class="op-group">
          <span class="op-chip" style="${pillStyle};color:${cur.AccentColor}">⌂</span>
          ${cur.Workspaces ? `<span class="op-chip" style="${pillStyle}">${h(cur.WorkspaceNames.split(',')[0])}</span>` : ''}
          ${cur.Media ? `<span class="op-chip op-media" style="${pillStyle};max-width:${cur.MediaWidth + 70}px"><span>Now Playing…</span><span class="op-media-btns"><span class="op-btn">⏮</span><span class="op-btn" style="color:${cur.AccentColor}">⏯</span><span class="op-btn">⏭</span></span></span>` : ''}
        </div>
        <div class="op-group">
          ${cur.Cpu ? `<span class="op-chip" style="${pillStyle}">${cur.InlineStats ? 'CPU 24%' : 'CPU ○'}</span>` : ''}
          ${cur.Memory ? `<span class="op-chip" style="${pillStyle}">${cur.InlineStats ? 'RAM 48%' : 'RAM ○'}</span>` : ''}
          ${cur.Gpu ? `<span class="op-chip" style="${pillStyle}">GPU 54°C</span>` : ''}
          ${cur.Weather ? `<span class="op-chip" style="${pillStyle};color:#ff7f50">☀ ${cur.Fahrenheit ? '72°F' : '22°C'}</span>` : ''}
          ${cur.Battery ? `<span class="op-chip" style="${pillStyle}">79%</span>` : ''}
          ${cur.Tray ? `<span class="op-chip" style="${pillStyle}">⌃</span>` : ''}
          <span class="op-clock">${h(new Date().toLocaleTimeString(undefined, {hour:"numeric",minute:"2-digit"}))}</span>
        </div>`;
    };

    renderPreview();

    let saveTimer: number | undefined;
    const liveEl = q<HTMLElement>('[data-overlay-live]');
    const statusEl = q<HTMLElement>('[data-overlay-status]');

    let saving = false;
    let queued = false;
    const pollPreview = async () => {
      if (!body.isConnected) return;
      const requested = revision;
      if (!document.hidden && !stage.closest('[hidden]') && !saving && !saveTimer) {
        const image = await invoke<string | null>('desktop_preview').catch(() => null);
        if (body.isConnected && requested === revision && !saving && !saveTimer) {
          if (image) frame.src = image;
          frame.hidden = !image;
          layout.hidden = !!image;
          caption.textContent = image ? 'Live desktop bar preview' : 'Desktop bar layout preview';
        }
      }
      if (body.isConnected) window.setTimeout(pollPreview, 1000);
    };
    void pollPreview();

    const applyLive = async () => {
      saveTimer = undefined;
      if (saving) { queued = true; return; }
      saving = true;
      liveEl.textContent = 'Applying…';
      liveEl.dataset.state = 'saving';
      try {
        const nextWidgets = readWidgets();
        await invoke('overlay_save', {
          hiddenMetrics: metrics.filter(name => !chk('metric-' + name)).map(name => name.toLowerCase()),
          hud: chk('hud'),
          temperatures: chk('temperatures'),
          desktop: chk('desktop'),
          layout: q<HTMLSelectElement>('[name=layout]').value,
          style: q<HTMLSelectElement>('[name=style]').value,
          memoryCard: chk('memory-card'),
          position: q<HTMLSelectElement>('[name=position]').value,
          startup: chk('startup'),
          widgets: nextWidgets,
        });
        Object.assign(w, nextWidgets);
        const current = await invoke<OverlayStatus>('overlay_status');
        statusEl.textContent = describe(current);
        liveEl.textContent = current.running ? 'Live · Applied to overlay' : 'Saved · Start overlay to preview on screen';
        liveEl.dataset.state = 'ok';
      } catch (e) {
        liveEl.textContent = errText(e);
        liveEl.dataset.state = 'err';
      } finally {
        saving = false;
        if (queued) { queued = false; void applyLive(); }
      }
    };

    const scheduleSave = (delayMs: number) => {
      renderPreview();
      if (saveTimer) window.clearTimeout(saveTimer);
      saveTimer = window.setTimeout(() => { void applyLive(); }, delayMs);
    };

    body.querySelectorAll<HTMLButtonElement>('[data-settings-view]').forEach(button => button.onclick = () => {
      body.querySelectorAll<HTMLElement>('[data-settings-panel]').forEach(panel => panel.hidden = panel.dataset.settingsPanel !== button.dataset.settingsView);
      body.querySelectorAll('[data-settings-view]').forEach(tab => tab.setAttribute('aria-pressed', String(tab === button)));
    });
    q('[name=sound-enabled]').onchange = () => {
      setMuted(!chk('sound-enabled'));
      sfxButton();
    };
    q('[name=sound-volume]').oninput = () => {
      setVolume(Number(val('sound-volume')) / 100);
      q('[data-settings-panel="2"] output').textContent = val('sound-volume') + '%';
    };
    body.querySelectorAll<HTMLButtonElement>('[data-audition]').forEach(button => button.onclick = () => play(button.dataset.audition as Sfx));
    body.querySelectorAll<HTMLInputElement | HTMLSelectElement>('input:not([name^=sound-]), select').forEach(el => {
      const isContinuous = el.type === 'range' || el.type === 'color' || el.type === 'text';
      el.addEventListener('input', () => {
        if (el.name === 'w-bg') q<HTMLInputElement>('[name=w-theme]').checked = false;
        scheduleSave(isContinuous ? 140 : 0);
      });
      if (!isContinuous) el.addEventListener('change', () => scheduleSave(0));
    });

    q('[data-reset-overlay]').addEventListener('click', () => {
      Object.assign(w, DEFAULT_WIDGETS);
      q<HTMLSelectElement>('[name=desktop-edge]').value = w.DesktopPosition;
      for (const key of ['ClockFormat','ClockLocale','WorkspaceNames','FontFamily','WarningColor','CriticalColor'] as const) q<HTMLInputElement>(`[name="${key}"]`).value = w[key];
      for (const key of ['WarningPercent','CriticalPercent','HorizontalPadding'] as const) q<HTMLInputElement>(`[name="${key}"]`).value = String(w[key]);
      q<HTMLInputElement>('[name=pins]').value = w.PinnedTrayIcons.join(', ');
      q<HTMLInputElement>('[name=estimate]').checked = w.EstimateWeatherByIP;
      for (const key of [...metrics.map(name => 'metric-' + name),'desktop','hud','startup','temperatures','memory-card']) q<HTMLInputElement>(`[name="${key}"]`).checked = true;
      q<HTMLSelectElement>('[name=position]').value = 'top-right';
      q<HTMLSelectElement>('[name=layout]').value = 'strip';
      q<HTMLSelectElement>('[name=style]').value = 'pill';
      syncStyle();
      q<HTMLInputElement>('[name="w-height"]').value = String(w.Height);
      q<HTMLInputElement>('[name="w-radius"]').value = String(w.CornerRadius);
      q<HTMLInputElement>('[name="w-font"]').value = String(w.FontSize);
      q<HTMLInputElement>('[name="w-margin"]').value = String(w.HorizontalMargin);
      q<HTMLInputElement>('[name="w-bg"]').value = w.Background;
      q<HTMLInputElement>('[name="w-accent"]').value = w.AccentColor;
      q<HTMLInputElement>('[name="w-theme"]').checked = w.FollowWindowsTheme;
      q<HTMLInputElement>('[name="w-media"]').checked = w.Media;
      q<HTMLInputElement>('[name="w-media-w"]').value = String(w.MediaWidth);
      q<HTMLInputElement>('[name="w-cpu"]').checked = w.Cpu;
      q<HTMLInputElement>('[name="w-memory"]').checked = w.Memory;
      q<HTMLInputElement>('[name="w-gpu"]').checked = w.Gpu;
      q<HTMLInputElement>('[name="w-battery"]').checked = w.Battery;
      q<HTMLInputElement>('[name="w-weather"]').checked = w.Weather;
      q<HTMLInputElement>('[name="w-city"]').value = w.WeatherCity;
      q<HTMLInputElement>('[name="w-fahrenheit"]').checked = w.Fahrenheit;
      q<HTMLInputElement>('[name="w-workspaces"]').checked = w.Workspaces;
      q<HTMLInputElement>('[name="w-tray"]').checked = w.Tray;
      q<HTMLInputElement>('[name="w-inline"]').checked = w.InlineStats;
      q<HTMLInputElement>('[name="w-sample"]').value = String(w.SampleSeconds);
      scheduleSave(0);
    });

    const buttons = Array.from(body.querySelectorAll<HTMLButtonElement>('[data-overlay-tool]'));
    for (const button of buttons) button.addEventListener('click', async () => {
      const previous = buttons.map(b => b.disabled);
      buttons.forEach(b => b.disabled = true);
      statusEl.textContent = button.dataset.overlayTool === 'preview' ? 'Showing the game HUD for 4s…' : 'Updating overlay…';
      try {
        const action = button.dataset.overlayTool === 'toggle' ? (status.running ? 'stop' : 'start') : button.dataset.overlayTool;
        await invoke('overlay_action', { action });
        const current = await invoke<OverlayStatus>('overlay_status');
        statusEl.textContent = describe(current);
        status.running = current.running;
        buttons[0].textContent = current.running ? 'Stop overlay' : 'Start overlay';
      } catch (e) { statusEl.textContent = errText(e); }
      finally { buttons.forEach((b, i) => b.disabled = previous[i]); }
    });
  } catch (e) { body.textContent = errText(e); }
}

function sfxButton() {
  const b = $('[data-sfx]');
  b.innerHTML = icon(sfxMuted() ? 'mute' : 'volume', 18);
  const enabled = document.querySelector<HTMLInputElement>('[name=sound-enabled]');
  if (enabled) enabled.checked = !sfxMuted();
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
      <button class="side-link ${S.page.kind === 'library' ? 'active' : ''}" data-action="library">${icon('library', 21)}<span>Library</span></button>
      <button class="side-link ${S.page.kind === 'downloads' ? 'active' : ''}" data-action="downloads">${icon('download', 21)}<span>Downloads</span></button>
      <button class="side-link ${S.page.kind === 'overlay' ? 'active' : ''}" data-action="overlay">${icon('layers', 21)}<span>Overlay settings</span></button>
      <button class="side-link ${S.page.kind === 'controllers' ? 'active' : ''}" data-action="controllers">${icon('gamepad', 21)}<span>Controllers</span></button>
      <button class="side-link ${S.page.kind === 'assist' ? 'active' : ''}" data-action="assist-library">${icon('zap', 21)}<span>Cheat library</span></button>
      <button class="side-link ${S.page.kind === 'account' ? 'active' : ''}" data-action="account">${icon('sparkles', 21)}<span>Account</span></button>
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
        <p class="sub">Select a game to play or manage its mods.</p>
      </div>
      <button class="pill ghost" data-action="all-games">All games</button>
      <button class="pill ghost" data-action="library-fullscreen" title="Toggle full screen (F11)">Full screen</button>
      <button class="pill primary" data-action="add-game">${icon('plus', 18)}Add game</button>
    </div>
    ${S.overview.games.length ? `<nav class="dl-switch lib-filters">${[['all','All games'],['modded','With mods'],['enabled','Mods enabled']].map(([id,name])=>`<button class="pill ${S.libraryFilter===id?'white':'ghost'} sm" data-action="library-filter" data-id="${id}">${name}</button>`).join('')}</nav>`:''}
    ${S.overview.games.length && !games.length ? '<div class="empty-line">No games match this filter.</div>' : ''}
    ${
      games.length
        ? `<div class="game-grid">${games
            .map(
              (g) => {
                const art = S.art[g.id];
                const artwork = art?.cover || art?.wallpaper || art?.header;
                return `<button class="game-card" data-action="open-game" data-id="${h(g.id)}">
              <div class="game-card-art" ${artwork ? `style="background-image:url('${h(artwork)}')"` : ''}></div>
              <div class="game-card-body">
                <div class="game-card-text"><div class="t">${h(g.name)}</div><div class="s">${g.mods} mod${g.mods === 1 ? '' : 's'} · ${g.enabled} on</div></div>
              </div>
            </button>`;
              },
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

function autoMods() {
  return localStorage.getItem('hilt.autoMods') !== 'off';
}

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

type OnlineMod = { name: string; author: string; image: string; url: string };
type ModFeed = { cards?: OnlineMod[]; error?: string };
const modFeeds = new Map<string, ModFeed>();
const modSources = new Map<string, string>();
const modFeedKey = (game: GameView, source: string) => JSON.stringify([game.id, game.name, source]);

function renderModFeed(game: GameView) {
  const source = modSources.get(game.id) ?? 'nexus';
  const key = modFeedKey(game, source);
  if (!modFeeds.has(key) && source !== 'gtagarage') {
    modFeeds.set(key, {});
    void invoke<OnlineMod[]>('game_mod_feed', { id: game.id, source })
      .then(cards => modFeeds.set(key, { cards }))
      .catch(error => modFeeds.set(key, { error: errText(error) }))
      .finally(() => { if (S.page.kind === 'game' && S.page.id === game.id && S.tab === 'mods') render(); });
  }
  const feed = modFeeds.get(key);
  const query = S.search.trim().toLowerCase();
  const cards = feed?.cards?.filter(card => card.name.toLowerCase().includes(query));
  const message = source === 'gtagarage' ? 'Browse GTAGarage by game and category.' : feed?.error
    ? 'The mod library could not be loaded.' : !cards ? 'Loading mods…' : query ? 'No matching mods in this list.' : 'No matching mods found for this game.';
  return `<section class="card mod-feed"><div class="mod-feed-heading"><h2>Discover mods</h2>
    <button class="pill ghost sm" data-action="browse-mod-source" data-source="${h(source)}">Browse library ${icon('external',14)}</button>
    <button class="pill ${autoMods() ? 'white' : 'ghost'} sm" aria-pressed="${autoMods()}" data-action="mod-auto">Auto-install downloads: ${autoMods() ? 'On' : 'Off'}</button></div>
    <div class="overlay-tools">${game.mod_sources.map(item => `<button class="pill ${item.key === source ? 'white' : 'ghost'} sm" aria-pressed="${item.key === source}" data-action="mod-feed-source" data-source="${h(item.key)}">${h(item.label)}</button>`).join('')}</div>
    ${cards?.length ? `<div class="mod-feed-grid">${cards.map(card => `<button class="mod-feed-card" data-action="browse-mod-source" data-source="${h(source)}" data-link="${h(card.url)}">
      ${card.image ? `<img src="${h(card.image)}" loading="lazy" alt="">` : ''}<strong>${h(card.name)}</strong>${card.author ? `<small>${h(card.author)}</small>` : ''}</button>`).join('')}</div>`
      : `<p role="status">${message} ${feed?.error ? '<button class="pill ghost sm" data-action="mod-feed-retry">Retry</button>' : ''}</p>`}</section>`;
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
            : renderModFeed(v) + fluffyBanner + sections + empty
      }</div>
      <div class="col-side">${S.tab === 'looks' ? looksCard(S.looks) : ''}${statusCard(v)}${smoothCard()}${S.tab === 'cheats' && S.cheats?.supported ? cheatInfoCard(S.cheats) : S.tab === 'mods' ? detailCard(sel) : ''}</div>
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

function smoothCard() {
  const btn = (fps: number, label: string) => `<button class="pill ghost sm" data-action="smooth-cap" data-id="${fps}">${label}</button>`;
  return `<div class="card">
    <div class="card-head">${icon('play', 18)}<span>Smooth FPS</span></div>
    <div class="card-group">
      <div class="st-actions">${btn(30, '30')}${btn(40, '40')}${btn(60, '60')}${btn(70, '70')}</div>
      <div class="st-actions">${btn(90, '90')}${btn(100, '100')}${btn(120, '120')}${btn(144, '144')}${btn(0, 'Off')}</div>
      <div class="st-actions">${btn(15, '15 FPS warm-up')}</div>
      <div class="help">Needs RTSS running. For steady frames, pick "front edge sync" in RTSS settings. 40 works best on a 120 Hz screen. Warm-up: play at 15 for a minute, then press 30.</div>
    </div>
  </div>`;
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
  if (S.page.kind === 'account') void mountAccount(toast);
  else if (S.page.kind === 'assist') mountAssist();
  else if (S.page.kind === 'downloads') mountDownloads();
  else if (S.page.kind === 'overlay') void mountOverlay();
  else if (S.page.kind === 'controllers') void mountControllers(toast);
  else if (S.page.kind === 'all') mountAllGames((n) => void go({ kind: 'entry', n }));
  else if (S.page.kind === 'entry') void mountGameEntry(S.page.n, S.overview.games, {
    open: (id) => void go({ kind: 'game', id }),
    add: (exe, name) => void addGameFromExe(exe, name),
  });
  else $('#main').innerHTML = S.page.kind === 'library' ? renderLibrary() : renderGame();
  const search = $<HTMLInputElement>('#search');
  search.disabled = S.page.kind === 'account' || S.page.kind === 'overlay' || S.page.kind === 'controllers';
  search.value = S.page.kind === 'all' ? allQuery() : S.page.kind === 'library' ? S.libraryQuery : S.page.kind === 'downloads' ? downloadQuery() : S.page.kind === 'assist' ? assistQuery() : S.search;
  search.placeholder = S.page.kind === 'all' ? 'Search all games' : S.page.kind === 'account' ? 'Account' : S.page.kind === 'controllers' ? 'Controllers' : S.page.kind === 'overlay' ? 'Overlay settings' : S.page.kind === 'downloads' ? 'Search your sources' : S.page.kind === 'assist' ? 'Search games and cheat names' : S.page.kind === 'game' ? (S.tab === 'cheats' ? 'Search cheats' : S.tab === 'looks' ? 'Search presets' : 'Search mods') : 'Search library';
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
    const risky = await api.inspectArchives(picked);
    if (risky.length) {
      const body =
        `<p class="sub">These mods contain programs or scripts that can run on your PC. Add them only if you trust where they came from.</p>` +
        risky
          .map(
            (a) =>
              `<p><b>${h(a.source)}</b> (${a.programs.length} of ${a.files} files)<br>${a.programs.slice(0, 8).map(h).join('<br>')}${a.programs.length > 8 ? `<br>and ${a.programs.length - 8} more` : ''}</p>`,
          )
          .join('');
      const r = await modal('Check before adding', body, [
        { label: 'Cancel', value: 'cancel' },
        { label: 'Add to library', value: 'ok', style: 'primary' },
      ]);
      if (r?.value !== 'ok') return;
    }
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
    { label: 'Automatically identify game', icon: 'search', run: async () => {
      try {
        const title = await invoke<string>('identify_game', { id });
        delete S.art[id];
        await refresh();
        toast(`Identified as ${title}`);
      } catch (e) { toast(errText(e), 'error'); }
    } },
    { label: 'Open game folder', icon: 'folderOpen', run: () => api.openGameFolder(id).catch((e) => toast(errText(e), 'error')) },
    { label: 'Save backups…', icon: 'archive', run: () => saveBackups(id) },
    { label: 'Cloud saves…', icon: 'archive', run: () => cloudSaves({ modal, toast, errText, h }, id, S.overview.games.find((g) => g.id === id)?.name ?? 'this game') },
    { label: 'Fixes…', icon: 'sliders', run: () => gameFixes({ modal, toast, errText, h }, id, S.overview.games.find((g) => g.id === id)?.name ?? 'this game') },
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
      ? `<p>${h(info.name)} was installed by Steam, so Steam removes it. Steam will ask you to confirm. If files remain afterward, choose Uninstall game again to review and permanently delete the folder.</p>`
      : p.kind === 'uninstaller'
        ? `<p>${h(info.name)} has its own uninstaller. After it succeeds, Hilt permanently deletes the following folder and everything left inside it, bypassing the Recycle Bin.</p><p class="mono">${h(p.path)}</p>`
        : `<p>Hilt permanently deletes this folder${p.bytes ? ` (${sizeText(p.bytes)})` : ''}${p.download ? ', including the files Hilt downloaded' : ''}. This bypasses the Recycle Bin. Saves kept in Documents or AppData aren't touched.</p><p class="mono">${h(p.path)}</p>`;
  const r = await modal(`Uninstall ${info.name}?`, body, [
    { label: 'Cancel', value: 'cancel' },
    { label: p.kind === 'steam' ? 'Open Steam' : 'Uninstall', value: 'ok', style: 'danger' },
  ]);
  if (!r || r.value !== 'ok') return;
  try {
    toast(p.kind === 'folder' ? 'Permanently deleting the game folder…' : 'Starting the uninstaller…');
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

  if (t.closest('[data-overlay]')) return go({ kind: 'overlay' });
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
    case 'library':
      return go({ kind: 'library' });
    case 'home':
    case 'downloads':
      enterFind();
      return go({ kind: 'downloads' });
    case 'overlay': return go({ kind: 'overlay' });
    case 'account': return go({ kind: 'account' });
    case 'controllers': return go({ kind: 'controllers' });
    case 'all-games': return go({ kind: 'all' });
    case 'library-fullscreen': return fullscreenLibrary(true);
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
    case 'mod-feed-source':
      if (S.view) modSources.set(S.view.id, el.dataset.source!);
      return render();
    case 'mod-auto':
      localStorage.setItem('hilt.autoMods', autoMods() ? 'off' : 'on');
      return render();
    case 'mod-feed-retry':
      if (S.view) modFeeds.delete(modFeedKey(S.view, modSources.get(S.view.id) ?? 'nexus'));
      return render();
    case 'browse-mod-source':
      if (S.view) await invoke('browse_mod_source', { id: S.view.id, source: el.dataset.source, link: el.dataset.link ?? null }).catch(e => toast(errText(e), 'error'));
      return;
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
    case 'smooth-cap':
      if (S.view) {
        try {
          const fps = await api.smoothCap(S.view.id, Number(el.dataset.id));
          toast(fps ? `Capped at ${fps} FPS.` : 'FPS cap removed.');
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
  if(S.page.kind==='all'){allQuery((e.target as HTMLInputElement).value);return;}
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
initAccount(() => S.overview.games, toast);
initDownloads(toast, downloadsChanged);
// Looks marketplace: re-render when its list, thumbnails or apply progress change.
initMarket(() => {
  if (S.page.kind === 'game' && S.tab === 'looks') render();
});
void listen('downloads-updated', downloadsChanged);

// A mod downloaded in the mod library window: import it, and turn it on if nothing needs a decision.
let modQueue = Promise.resolve();
void listen<{ id: string; name: string; path: string | null; ok: boolean }>('mod-download', ({ payload }) => {
  const { id, name, path, ok } = payload;
  if (!ok) return toast(`Download failed: ${name}`, 'error');
  if (!path) return toast(`Downloading ${name}…`);
  modQueue = modQueue.then(() => addDownloadedMod(id, path, name)).catch(e => toast(`${name}: ${errText(e)}`, 'error'));
});
async function addDownloadedMod(id: string, path: string, name: string) {
  const programs = await invoke<unknown[]>('inspect_archives', { paths: [path] });
  const [done] = await invoke<{ ok: boolean; mod_id: string | null; needs_option: boolean; error: string | null }[]>('import_mods', { id, paths: [path] });
  if (!done?.ok || !done.mod_id) throw done?.error ?? 'Import failed.';
  let held = '';
  if (!autoMods()) held = 'auto-install is off';
  else if (programs.length) held = 'it contains programs or scripts, so check it first';
  else if (done.needs_option) held = 'pick a version first';
  else {
    const check = await invoke<{ files: number; conflicts: string[] }>('check_install', { id, modId: done.mod_id });
    if (!check.files) held = 'Hilt found no files it can install';
    else if (check.conflicts.length) held = `${check.conflicts.length} file conflict(s)`;
    else await invoke('set_mod_enabled', { id, modId: done.mod_id, enabled: true }).catch(e => { held = errText(e); });
  }
  if (S.view?.id === id) {
    S.view = await invoke<NonNullable<typeof S.view>>('game_view', { id });
    render();
  }
  toast(held ? `${name} added but left off: ${held}` : `${name} installed and turned on`, held ? 'warn' : 'ok');
}
async function fullscreenLibrary(toggle = false) {
  try {
    const win = getCurrentWindow();
    if (toggle && await win.isFullscreen()) {
      await win.setFullscreen(false);
      return;
    }
    await go({ kind: 'library' });
    await win.setFullscreen(true);
  } catch (e) { toast(errText(e), 'error'); }
}

document.addEventListener('keydown', e => {
  if (e.key !== 'F11') return;
  e.preventDefault();
  if (!e.repeat) void fullscreenLibrary(true);
});
void listen('big-picture', () => void fullscreenLibrary());
initPadNav(toast, () => void fullscreenLibrary(true));
// If Hilt was closed or crashed in the middle of an install, put the game folder back now.
void api
  .recoverInstalls()
  .then(async (notes) => {
    for (const n of notes) {
      if (n.problems.length) toast(`${n.game}: an interrupted mod change couldn't be fully undone. ${n.problems[0]}`, 'error');
      else toast(`${n.game}: a mod change was cut off last time. Hilt put the files back as they were.`, 'warn');
    }
    if (notes.length) await loadOverview();
  })
  .catch(() => {});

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
  render();
  invoke<boolean>('launch_flags').then((on) => { if (on) void fullscreenLibrary(); }).catch(() => {});
  if (!S.overview.games.length) void detect();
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
