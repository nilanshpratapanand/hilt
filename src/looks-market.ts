// Looks marketplace: presets to apply in one click. Hilt downloads ReShade, the preset and the
// shaders it needs, then switches it on (src-tauri/src/looks_market.rs does the work).
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { icon } from './icons';
import type { ReshadeView } from './api';
import './looks-market.css';

export interface MarketPreset {
  key: string;
  source: string;
  title: string;
  author: string;
  description: string;
  added: string;
  downloads: number | null;
  screenshots: number;
  page: string | null;
  installed: boolean;
  active: boolean;
}

interface Market {
  presets: MarketPreset[];
  sfx_error: string | null;
  sfx_games: string[];
  reshade_installed: boolean;
  reshade_version: string;
  blocked: string | null;
}

interface Applied {
  view: ReshadeView;
  report: { reshade_installed: string | null; preset: string; packages: string[]; shaders_added: number; unknown: string[] };
}

export interface Outcome {
  view?: ReshadeView;
  message: string;
  kind?: 'warn' | 'error';
}

type Filter = 'all' | 'hilt' | 'community';

let market: Market | null = null;
let marketFor = '';
let loading = false;
let error = '';
let filter: Filter = 'all';
let applying: { key: string; text: string } | null = null;
const thumbs = new Map<string, string[] | 'loading'>();
let changed: () => void = () => {};

const esc = (s: string) => s.replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[c]!);

/** Call once: `onChange` re-renders the page when the list, thumbnails or progress change. */
export function initMarket(onChange: () => void) {
  changed = onChange;
  void listen<{ game: string; key: string; text: string }>('looks-progress', (e) => {
    if (applying && e.payload.game === marketFor) {
      applying = { key: applying.key, text: e.payload.text };
      changed();
    }
  });
}

/** Forget cached state (another game opened, or a refresh was asked for). */
export function resetMarket() {
  market = null;
  marketFor = '';
  error = '';
}

async function load(gameId: string) {
  if (loading) return;
  loading = true;
  error = '';
  try {
    market = await invoke<Market>('looks_market', { id: gameId });
    marketFor = gameId;
  } catch (e) {
    error = String(e);
  } finally {
    loading = false;
    changed();
  }
}

async function loadThumbs(gameId: string, key: string) {
  thumbs.set(key, 'loading');
  try {
    thumbs.set(key, await invoke<string[]>('looks_preview', { id: gameId, key }));
  } catch {
    thumbs.set(key, []);
  }
  changed();
}

function fmtCount(n: number) {
  return n >= 1000 ? `${(n / 1000).toFixed(n >= 10000 ? 0 : 1)}k` : String(n);
}

function cover(gameId: string, p: MarketPreset): string {
  if (p.source === 'Hilt') {
    const id = p.key.slice(5);
    return `<div class="lm-cover lm-hilt lm-${esc(id)}"><span class="lm-mark">${icon('sparkles', 16)}Hilt</span></div>`;
  }
  const t = thumbs.get(p.key);
  if (t === undefined && p.screenshots > 0) void loadThumbs(gameId, p.key);
  if (Array.isArray(t) && t.length) {
    return `<div class="lm-cover"><img src="${t[0]}" alt="" loading="lazy" draggable="false"/>${t.length > 1 ? `<span class="lm-shots">${t.length} shots</span>` : ''}</div>`;
  }
  return `<div class="lm-cover lm-empty ${t === 'loading' ? 'is-loading' : ''}">${t === 'loading' ? '' : icon('sparkles', 26)}</div>`;
}

function card(gameId: string, p: MarketPreset, busy: boolean): string {
  const mine = applying?.key === p.key;
  const meta = p.source === 'Hilt'
    ? 'Made by Hilt · standard shaders'
    : `${esc(p.author)}${p.downloads !== null ? ` · ${fmtCount(p.downloads)} downloads` : ''}${p.added ? ` · ${esc(p.added)}` : ''}`;
  const action = p.active
    ? `<span class="lm-inuse">${icon('check', 14)}In use</span>`
    : `<button class="pill ${p.installed ? 'ghost' : 'primary'} sm" data-action="lm-apply" data-key="${esc(p.key)}" data-title="${esc(p.title)}" ${busy ? 'disabled' : ''}>${p.installed ? 'Use' : `${icon('download', 15)}Apply`}</button>`;
  return `<article class="lm-card ${p.active ? 'is-active' : ''} ${mine ? 'is-busy' : ''}">
    ${cover(gameId, p)}
    ${mine ? `<div class="lm-progress"><span class="lm-bar"></span><span class="lm-step">${icon('spinner', 14, 'spin')}${esc(applying!.text)}</span></div>` : ''}
    <div class="lm-body">
      <div class="lm-title" title="${esc(p.title)}">${esc(p.title)}</div>
      <div class="lm-meta">${meta}</div>
      ${p.description ? `<p class="lm-desc">${esc(p.description)}</p>` : ''}
    </div>
    <div class="lm-foot"><span class="lm-src">${esc(p.source)}</span><span class="grow"></span>${action}</div>
  </article>`;
}

/** The marketplace section of the Looks tab. */
export function marketHtml(gameId: string, running: boolean): string {
  if (marketFor !== gameId && !loading) {
    market = null;
    void load(gameId);
  }
  if (!market) {
    return `<section class="lm"><div class="lm-head"><div><h2>Presets</h2><p>Looking for presets for this game…</p></div></div>
      <div class="lm-grid">${'<div class="lm-card lm-skeleton"><div class="lm-cover"></div><div class="lm-body"><div class="lm-line"></div><div class="lm-line short"></div></div></div>'.repeat(3)}</div>
      ${error ? `<div class="note warn">${icon('warn', 16)}<span>${esc(error)}</span></div>` : ''}</section>`;
  }
  const busy = applying !== null;
  const list = market.presets.filter((p) => filter === 'all' || (filter === 'hilt' ? p.source === 'Hilt' : p.source !== 'Hilt'));
  const counts = { all: market.presets.length, hilt: market.presets.filter((p) => p.source === 'Hilt').length };
  const tab = (f: Filter, label: string, n: number) =>
    `<button class="lm-tab ${filter === f ? 'on' : ''}" data-action="lm-filter" data-filter="${f}">${label}<span>${n}</span></button>`;
  const reshadeLine = market.blocked
    ? `<div class="note warn">${icon('warn', 16)}<span>${esc(market.blocked)}</span></div>`
    : market.reshade_installed
      ? ''
      : `<div class="lm-hint">${icon('info', 15)}<span>ReShade ${esc(market.reshade_version)} is downloaded from reshade.me and added the first time you apply a preset${running ? ' (close the game first)' : ''}.</span>
          <button class="lm-link" data-action="lm-reshade" ${busy || running ? 'disabled' : ''}>Add ReShade only</button></div>`;
  const community = market.sfx_error
    ? `<div class="note warn">${icon('warn', 16)}<span>Community presets couldn't be loaded: ${esc(market.sfx_error)}</span></div>`
    : filter !== 'hilt' && !market.presets.some((p) => p.source !== 'Hilt')
      ? `<p class="lm-empty-note">No community presets for this game in the SFX database yet. Hilt's own presets work in any game.</p>`
      : '';
  return `<section class="lm">
    <div class="lm-head">
      <div><h2>Presets</h2><p>Pick one and Hilt adds ReShade, the preset and every shader it needs.</p></div>
      <span class="grow"></span>
      <div class="lm-tabs">${tab('all', 'All', counts.all)}${tab('hilt', 'By Hilt', counts.hilt)}${tab('community', 'Community', counts.all - counts.hilt)}</div>
      <button class="lm-icon" data-action="lm-refresh" title="Refresh the list" ${busy ? 'disabled' : ''}>${icon('refresh', 16)}</button>
    </div>
    ${reshadeLine}
    <div class="lm-grid">${list.map((p) => card(gameId, p, busy)).join('')}</div>
    ${community}
    ${market.sfx_games.length ? `<p class="lm-credit">Community presets from the SFX preset database (sfx.thelazy.net), downloaded from there when you apply one. Shaders come from ReShade's own package list on GitHub.</p>` : ''}
  </section>`;
}

/** Add ReShade without a preset (the pinned build, downloaded by Hilt). */
export function installReshade(gameId: string): Promise<ReshadeView> {
  return invoke<ReshadeView>('looks_install_reshade', { id: gameId });
}

/** Handle an `lm-*` click. Returns what the page should show afterwards, if anything. */
export async function marketClick(el: HTMLElement, gameId: string): Promise<Outcome | null> {
  const action = el.dataset.action;
  if (action === 'lm-filter') {
    filter = (el.dataset.filter as Filter) ?? 'all';
    changed();
    return null;
  }
  if (action === 'lm-refresh') {
    resetMarket();
    changed();
    return null;
  }
  if (applying) return null;
  if (action === 'lm-reshade') {
    applying = { key: '', text: 'Downloading ReShade' };
    changed();
    try {
      const view = await invoke<ReshadeView>('looks_install_reshade', { id: gameId });
      if (market) market.reshade_installed = true;
      return { view, message: 'ReShade added. Press Home in game to open it.' };
    } catch (e) {
      return { message: String(e), kind: 'error' };
    } finally {
      applying = null;
      changed();
    }
  }
  if (action === 'lm-apply') {
    const key = el.dataset.key ?? '';
    const title = el.dataset.title ?? 'Preset';
    applying = { key, text: 'Starting' };
    changed();
    try {
      const r = await invoke<Applied>('looks_apply', { id: gameId, key, title });
      if (market) {
        market.reshade_installed = true;
        for (const p of market.presets) {
          p.active = p.key === key;
          if (p.key === key) p.installed = true;
        }
      }
      const parts = [`${title} is on`];
      if (r.report.reshade_installed) parts.push(`ReShade added as ${r.report.reshade_installed}`);
      if (r.report.shaders_added) parts.push(`${r.report.shaders_added} shader files added`);
      const warn = r.report.unknown.length > 0;
      const tail = warn
        ? `. ${r.report.unknown.length} effect${r.report.unknown.length === 1 ? '' : 's'} it uses (${r.report.unknown.slice(0, 3).join(', ')}) aren't in ReShade's shader list, so they stay off.`
        : '. Start the game, or press ReShade\'s reload key if it is running.';
      return { view: r.view, message: parts.join(', ') + tail, kind: warn ? 'warn' : undefined };
    } catch (e) {
      return { message: String(e), kind: 'error' };
    } finally {
      applying = null;
      changed();
    }
  }
  return null;
}
