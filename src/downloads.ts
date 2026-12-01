import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { open } from '@tauri-apps/plugin-dialog';
import { icon } from './icons';
import './downloads.css';
import { play } from './sfx';

// ---------- types ----------
const labels = {
  moving: 'Relocating',
  queued: 'Queued',
  preparing: 'Preparing',
  downloading: 'Downloading',
  pausing: 'Pausing',
  paused: 'Paused',
  extracting: 'Unpacking',
  importing: 'Adding to library',
  ready: 'Files ready',
  complete: 'In library',
  failed: 'Failed',
};
type Stage = keyof typeof labels;
type Engine = 'hilt' | 'idm';
type Job = {
  id: string;
  name: string;
  stage: Stage;
  detail: string;
  game: string | null;
  folder: string;
  part: number;
  parts: number;
  mirrors: number;
  source: string | null;
  engine: Engine;
  scores: { source: string; speed: number | null }[];
  progress: { done: number; total: number; speed: number; connections: number; seeders?: number; metadata?: boolean; estimated?: boolean; phase?: string };
};
type Kind = 'direct' | 'hoster' | 'torrent' | 'unsupported';
type Mirror = { host: string; kind: Kind; uris: string[]; provider: string; release: string; size: string | null };
type Hit = { title: string; providers: string[]; app_id: number | null; mirrors: Mirror[] };
type DlFile = { name: string; urls: string[]; referer: string | null };
type Probe = { host: string; kind: Kind; speed: number | null; size: number | null; files: DlFile[]; error: string | null };
type Probes = { probes: Probe[]; recommended: number | null };
type Source = { url: string; name: string; count: number; fetched: number };
type AddReport = { added: Source[]; failed: [string, string][] };

// ---------- state ----------
type View = 'find' | 'queue' | 'sources';
let view: View = 'find';
let jobs: Job[] = [];
let sources: Source[] = [];
let hits: Hit[] = [];
let query = '';
let queueQuery = '';
let searchSeq = 0;
let searching = false;
let sourcesReady = false;
let browseLoaded = false;
export function enterFind() { view = 'find'; }
let open_: number | null = null; // expanded result
const probes = new Map<number, Probes | 'loading' | string>();
const busy = new Set<string>();
// Files the user clicked in Hilt's browser window. Split-archive parts wait here until the set
// is queued as one download; anything else is queued the moment it's caught.
type Caught = { url: string; name: string; referer: string | null; error: string | null };
let caughtParts: Caught[] = [];
// A download page opened in Hilt's window listed a game's files: its split sets and loose extras.
type PageLink = { name: string; url: string };
type PageFiles = { page: string; sets: { base: string; parts: PageLink[]; missing: string | null }[]; extras: PageLink[] };
let pageFiles: PageFiles | null = null;
const pageExtras = new Set<string>();
// Repack extras: optional content and other languages stay off unless picked; English is on.
const extraOnByDefault = (name: string) => !/optional|selective/i.test(name) || /selective-english/i.test(name);
const PART_NAME = /\.part\d+\.rar$|\.(?:7z|zip|rar)\.\d{3}$|\.r\d{2,3}$|\.z\d{2,3}$/i;
const releaseName = (file: string) => file.replace(/(?:\.part\d+)?\.(?:7z|zip|rar|torrent|exe|iso|bin)(?:\.\d+)?$/i, '').replace(/[._-]+/g, ' ').trim() || 'Download';
const hostOf = (url: string) => { try { return new URL(url).hostname.replace(/^www\./, ''); } catch { return 'Browser'; } };
const updates = new Map<string, boolean>();
const history = new Map<string, number[]>(); // bytes/s, one sample per second
const peaks = new Map<string, number>();
const HIST = 90;
const stages = new Map<string, Stage>();
let selectedId = '';
let idm = false;
let engine: Engine = (localStorage.getItem('hilt.dl.engine') as Engine) === 'idm' ? 'idm' : 'hilt';
let destination: string | null = localStorage.getItem('hilt.dl.folder');
// Guided: the game's installer opens with its options and progress. Silent: it runs unattended.
let installMode: 'guided' | 'silent' = localStorage.getItem('hilt.dl.install') === 'silent' ? 'silent' : 'guided';
let pasted = '';
let addMsg = '';
let failedSources: [string, string][] = [];
type DirectorySource = { title: string; url: string; status: string[] };
let directory: DirectorySource[] = [];
let directoryOpen = false;
function alternateSources(url: string) {
  if (!url.startsWith('https://hydralinks.cloud/sources/')) return [];
  const slug = url.split('/').pop()?.replace(/\.json$/, '').replace(/[^a-z0-9]/gi, '').toLowerCase();
  if (!slug) return [];
  return directory.filter(s => s.url !== url && s.title.toLowerCase().replace(/[^a-z0-9]/g, '').includes(slug));
}
let notify: (msg: string, kind?: 'ok' | 'error') => void = () => {};
let changed: () => Promise<void> = async () => {};

const esc = (s: string) =>
  s.replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[c]!);
const main = () => document.querySelector<HTMLElement>('#main')!;
const error = (e: unknown) => String(e instanceof Error ? e.message : e);
const active = (j: Job) => ['queued', 'preparing', 'downloading', 'pausing', 'extracting', 'importing', 'moving'].includes(j.stage);

function bytes(n: number) {
  if (n < 1024) return n + ' B';
  const i = Math.min(4, Math.floor(Math.log(n) / Math.log(1024)));
  return (n / 1024 ** i).toFixed(i > 2 ? 2 : 1) + ' ' + ['B', 'KB', 'MB', 'GB', 'TB'][i];
}
function ago(sec: number) {
  const d = Date.now() / 1000 - sec;
  if (d < 90) return 'just now';
  if (d < 3600) return Math.round(d / 60) + ' min ago';
  if (d < 86400) return Math.round(d / 3600) + ' h ago';
  return Math.round(d / 86400) + ' days ago';
}
function eta(j: Job) {
  const p = j.progress;
  if (!p.speed || !p.total || p.done >= p.total) return '';
  const s = (p.total - p.done) / p.speed;
  return s < 60 ? `${Math.ceil(s)} s left` : s < 3600 ? `${Math.ceil(s / 60)} min left` : `${(s / 3600).toFixed(1)} h left`;
}
const isLink = (q: string) => /^(https?:\/\/\S+|magnet:\?\S*xt=urn:btih:\S+)$/i.test(q.trim());
function fileName(link: string) {
  try {
    const u = new URL(link);
    if (u.protocol === 'magnet:') return 'torrent';
    return decodeURIComponent(u.pathname.split('/').filter(Boolean).pop() || '');
  } catch {
    return '';
  }
}
const kindIcon = (k: Kind) => icon(k === 'torrent' ? 'magnet' : k === 'unsupported' ? 'no' : 'link', 13);

// ---------- pieces ----------
function tabs() {
  const running = jobs.filter(active).length;
  const tab = (v: View, label: string, count?: number) =>
    `<button role="tab" aria-selected="${view === v}" class="dl-tab ${view === v ? 'on' : ''}" data-dl="view" data-view="${v}">${label}${count ? `<span class="dl-count">${count}</span>` : ''}</button>`;
  return `<div class="dl-tabs" role="tablist">${tab('find', 'Find')}${tab('queue', 'Queue', running || undefined)}${tab('sources', 'Sources', sources.length || undefined)}</div>`;
}

function engineSwitch() {
  return `<div class="dl-engine" role="radiogroup" aria-label="Download with">
    <span>Download with</span>
    <button role="radio" aria-checked="${engine === 'hilt'}" class="${engine === 'hilt' ? 'on' : ''}" data-dl="engine" data-engine="hilt">Hilt</button>
    <button role="radio" aria-checked="${engine === 'idm'}" class="${engine === 'idm' ? 'on' : ''}" data-dl="engine" data-engine="idm" ${idm ? '' : 'disabled title="Internet Download Manager is not installed"'}>IDM</button>
  </div>`;
}

function installSwitch() {
  const b = (m: typeof installMode, label: string, tip: string) =>
    `<button role="radio" aria-checked="${installMode === m}" class="${installMode === m ? 'on' : ''}" data-dl="install-mode" data-mode="${m}" title="${tip}">${label}</button>`;
  return `<div class="dl-engine" role="radiogroup" aria-label="Install">
    <span>Install</span>${b('guided', 'Guided', "The game's installer opens with its options and progress")}${b('silent', 'Silent', 'The installer runs unattended in the background')}
  </div>`;
}

function folderButton() {
  const label = destination ? destination.split(/[\\/]/).filter(Boolean).slice(-2).join(' › ') : 'Downloads › Hilt';
  return `<button class="dl-folder" data-dl="folder-pick" title="${esc(destination ?? 'Downloads\\Hilt')}">${icon('drive', 15)}<span>${esc(label)}</span></button>`;
}

function pasteBox(compact = false) {
  return `<form id="dl-add" class="dl-add ${compact ? 'compact' : ''}">
    <textarea id="dl-paste" rows="${compact ? 2 : 4}" spellcheck="false" placeholder="Paste a publisher website or feed URL, one per line&#10;https://example.com/source.json">${esc(pasted)}</textarea>
    <div class="dl-add-row">
      <button type="submit" class="pill primary" ${busy.has('add') ? 'disabled' : ''}>${busy.has('add') ? icon('spinner', 16, 'spin') + 'Adding…' : icon('plus', 16) + 'Add sources'}</button>
      <button type="button" class="pill ghost" data-dl="directory">Hydra directory</button>
      <button type="button" class="pill ghost" data-dl="import-json">Import JSON</button>
      <span class="dl-add-msg" role="status">${esc(addMsg)}</span>
    </div>
    ${failedSources.map(([url, cause]) => `<div class="dl-source"><div class="dl-source-text"><strong>${esc(url)}</strong><span>${esc(cause)}</span></div>
      ${url.startsWith('https://') ? `<button type="button" class="pill ghost sm" data-dl="verify-source" data-url="${esc(url)}">Import in browser</button>` : ''}
      ${/^https?:\/\//i.test(url) ? `<button type="button" class="pill ghost sm" data-dl="open-link" data-url="${esc(url)}">Open original</button>` : ''}</div>
      ${alternateSources(url).map(s => `<div class="dl-source"><div class="dl-source-text"><strong>${esc(s.title)}</strong><span>${esc(s.url)} · ${esc(s.status.join(', '))}</span></div>
        <button type="button" class="pill ghost sm" data-dl="alternate" data-url="${esc(s.url)}">Add alternative</button></div>`).join('')}`).join('')}
    ${directoryOpen ? `<select id="dl-directory-choice" aria-label="Hydra Library source"><option value="">Choose a Hydra Library source</option>${directory.map(s => `<option value="${esc(s.url)}">${esc(s.title)} · ${esc(s.status.join(', '))}</option>`).join('')}</select>
      <button type="button" class="pill ghost sm" data-dl="directory-add">Add selected source</button>` : ''}
  </form>`;
}

function welcome() {
  return `<div class="dl-welcome">
    <div class="dl-welcome-text">
      <h2>Add a source to start</h2>
      <p>A source is a list of downloads in Hydra's format. Paste one or more links and Hilt reads them all, then you can search every list at once.</p>
    </div>
    ${pasteBox()}
  </div>`;
}

const manualErrors = new WeakMap<Mirror, string>();
function mirrorPanel(i: number) {
  const options = hits[i].mirrors;
  const measured = probes.get(i);
  return `<section class="dl-choices" aria-label="Choose a download">
    ${options.map((m, k) => {
      const p = measured && typeof measured !== 'string' ? measured.probes[k] : undefined;
      const issue = manualErrors.get(m) ?? (isReleasePage(m) ? undefined : p?.error);
      const verify = issue && (m.host === 'DataNodes' || m.host.startsWith('FuckingFast'));
      const pending = busy.has('manual-' + i + '-' + k);
      return `<article class="dl-choice"><div><strong>${esc(m.provider)}</strong><span class="dl-choice-host">${kindIcon(m.kind)}${esc(m.host)}</span>
        <small>${esc(m.release)}${m.size ? ` · ${esc(m.size)}` : ''}${m.uris.length > 1 ? ` · ${m.uris.length} parts` : ''}</small>
        ${issue ? `<small class="dl-err">${esc(issue)}</small>` : isReleasePage(m) ? '<small>Download all reads the page and fetches every part from FuckingFast, one after another.</small>' : ''}</div>
        ${p?.speed ? `<span>${bytes(p.speed)}/s</span>` : ''}
        <span class="dl-hit-actions">${(issue || m.kind === 'unsupported') && m.kind !== 'torrent' ? `<button class="pill ghost sm" data-dl="catch-mirror" data-index="${i}" data-option="${k}" title="Opens the host page in Hilt. Click its download button and Hilt takes the file.">${icon('external', 14)}Open page</button>` : ''}
        ${isReleasePage(m) ? `<button class="pill primary sm" data-dl="page-auto" data-index="${i}" data-option="${k}" ${pending ? 'disabled' : ''}
          title="Reads the page and downloads every part, one after another.">${pending ? 'Reading page…' : 'Download all'}</button>` : ''}
        ${m.kind === 'unsupported' ? '' : `<button class="pill ghost sm" data-dl="${verify ? 'verify-mirror' : 'manual'}" data-index="${i}" data-option="${k}"
          ${pending || (engine === 'idm' && m.kind === 'torrent') ? 'disabled' : ''}>
          ${pending ? 'Checking…' : verify ? 'Verify in Hilt' : 'Download'}</button>`}</span></article>`;
    }).join('')}
  </section>`;
}


let spotlight = 0;
let recent = false;
let shelfSource: string | null = null;
let shelfOffset = 0;
let shelfTotal = 0;
type Shelf = { total: number; offset: number; games: Hit[] };
const banners = new Map<string, string>();
const artQueue = new Map<string, number | null>();
const loadingArt = new Set<string>();
const retryArt = new Map<string, number>();
const failedArt = new Set<string>();
const imageUrl = (id: number, hero: boolean) => `https://shared.fastly.steamstatic.com/store_item_assets/steam/apps/${id}/${hero ? 'library_hero.jpg' : 'header.jpg'}`;

function gameImage(h: Hit, hero: boolean) {
  const guess = h.app_id ? imageUrl(h.app_id, hero) : '';
  const url = guess && !failedArt.has(guess) ? guess : banners.get(h.title);
  return `<span class="dl-art" data-art-title="${esc(h.title)}" data-app="${h.app_id ?? ''}">${url ? `<img src="${esc(url)}" decoding="async" loading="${hero ? 'eager' : 'lazy'}" alt="">` : ''}</span>`;
}

let artworkObserver: IntersectionObserver | undefined;
let activeArt = 0;
function observeArtwork() {
  artworkObserver?.disconnect();
  artworkObserver = new IntersectionObserver(entries => {
    for (const e of entries) {
      if (!e.isIntersecting) continue;
      const el = e.target as HTMLElement;
      artworkObserver?.unobserve(el);
      const title = el.dataset.artTitle!;
      if (!loadingArt.has(title) && (retryArt.get(title) ?? 0) <= Date.now())
        artQueue.set(title, Number(el.dataset.app) || null);
    }
    pumpArt();
  }, {rootMargin: '220px'});
  document.querySelectorAll('.dl-art:empty').forEach(el => artworkObserver!.observe(el));
}
document.addEventListener('error', event => {
  const img = event.target;
  if (!(img instanceof HTMLImageElement) || !img.parentElement?.matches('.dl-art')) return;
  const el = img.parentElement;
  const title = el.dataset.artTitle!;
  failedArt.add(img.src);
  if (img.src === banners.get(title)) retryArt.set(title, Date.now() + 60000);
  img.remove();
  artworkObserver?.observe(el);
}, true);
function pumpArt() {
  while (activeArt < 3 && artQueue.size) {
    const [title, appId] = artQueue.entries().next().value!;
    artQueue.delete(title);
    loadingArt.add(title);
    activeArt++;
    void invoke<string | null>('download_game_banner', { title, appId }).then(url => {
      if (!url) { retryArt.set(title, Date.now() + 60000); return; }
      banners.set(title, url);
      document.querySelectorAll<HTMLElement>('.dl-art:empty').forEach(el => {
        if (el.dataset.artTitle !== title) return;
        const img = document.createElement('img');
        img.alt = '';
        img.src = url;
        el.append(img);
      });
    }).catch(() => { retryArt.set(title, Date.now() + 30000); }).finally(() => {
      loadingArt.delete(title); activeArt--; pumpArt();
    });
  }
}

const fetchMessages = new Map<string, string>();

function fetching(title: string, message: string) {
  fetchMessages.set(title, message);
  if (view === 'find') redrawResults();
}

function cardDownloadSize(game: Hit) {
  const sizes = game.mirrors.flatMap(({ size }) => {
    const match = size?.trim().match(/^(\d+(?:\.\d+)?)\s*([kmgt]?)(i?)b$/i);
    if (!match || Number(match[1]) <= 0) return [];
    const power = ['', 'k', 'm', 'g', 't'].indexOf(match[2].toLowerCase());
    return [{ bytes: Number(match[1]) * (match[3] ? 1024 : 1000) ** power, label: size!.trim() }];
  }).sort((a, b) => a.bytes - b.bytes);
  if (!sizes.length) return 'Download size unavailable';
  const first = sizes[0], last = sizes[sizes.length - 1];
  return first.bytes === last.bytes ? `Download · ${first.label}` : `Download · ${first.label}–${last.label}`;
}

function shelf() {
  const i = Math.min(spotlight, hits.length - 1);
  const game = hits[i];
  const tags = (g: Hit) => g.providers.slice(0, 3).map(p => `<span>${esc(p)}</span>`).join('') +
    (g.providers.length > 3 ? `<span>+${g.providers.length - 3}</span>` : '');
  return `<section class="dl-feature">
    ${gameImage(game, true)}
    <div class="dl-feature-copy"><div class="dl-provider-tags">${tags(game)}</div><h2>${esc(game.title)}</h2>
    <div class="dl-card-size">${esc(cardDownloadSize(game))}</div>
    <div class="dl-feature-actions"><button class="pill primary" data-dl="quick" data-index="${i}" ${busy.has('quick-' + i) ? 'disabled' : ''}>${icon('download',17)}${busy.has('quick-' + i) ? 'Fetching…' : 'Auto download'}</button>
    <button class="pill ghost" data-dl="mirrors" data-index="${i}" aria-expanded="${open_ === i}">${icon('gauge',16)}Choose source</button></div>
    <div role="status" class="dl-meta">${esc(fetchMessages.get(game.title) ?? '')}</div></div></section>
    ${open_ === i ? mirrorPanel(i) : ''}
    <div class="dl-shelf-tools"><div><button data-dl="sort" data-sort="featured" aria-pressed="${!recent}">Featured</button><button data-dl="sort" data-sort="recent" aria-pressed="${recent}">Recently added</button></div>
    <button data-dl="surprise">${icon('zap',14)} Surprise me</button></div>
    <div class="dl-card-grid">${hits.map((h,k) => `<button class="dl-game-card" data-dl="spotlight" data-index="${k}" aria-pressed="${k === i}">
    ${gameImage(h,false)}<span class="dl-card-copy"><strong>${esc(h.title)}</strong><span class="dl-card-size">${esc(cardDownloadSize(h))}</span><span class="dl-provider-tags">${tags(h)}</span></span></button>`).join('')}</div>
    <nav class="dl-shelf-tools" aria-label="Catalog pages">
      <button data-dl="previous" ${shelfOffset === 0 || searching ? 'disabled' : ''}>Previous</button>
      <span class="dl-meta">${(shelfOffset + 1).toLocaleString()}–${(shelfOffset + hits.length).toLocaleString()} of ${shelfTotal.toLocaleString()} games</span>
      <button data-dl="next" ${shelfOffset + hits.length >= shelfTotal || searching ? 'disabled' : ''}>Next</button></nav>`;
}

function pageTray() {
  if (!pageFiles) return '';
  const f = pageFiles;
  const extras = f.extras.length ? `<div class="dl-extras">${f.extras.map(x => `<label><input type="checkbox" data-dl="page-extra" data-name="${esc(x.name)}" ${pageExtras.has(x.name) ? 'checked' : ''}>${esc(x.name)}</label>`).join('')}</div>` : '';
  const sets = f.sets.map((s, k) => `<div class="dl-hit-main"><div class="dl-hit-text"><strong>${esc(releaseName(s.parts[0]?.name ?? s.base))}</strong>
    <span class="dl-meta">${s.parts.length} part${s.parts.length > 1 ? 's' : ''} · ${esc(hostOf(s.parts[0]?.url ?? f.page))}${pageExtras.size ? ` · +${pageExtras.size} extra file${pageExtras.size > 1 ? 's' : ''}` : ''}</span>
    ${s.missing ? `<small class="dl-err">${esc(s.missing)}</small>` : ''}</div>
    <div class="dl-hit-actions"><button class="pill primary sm" data-dl="page-queue" data-index="${k}" ${s.missing || busy.has('page') ? 'disabled' : ''}>${busy.has('page') ? icon('spinner', 15, 'spin') : icon('download', 15)}Download all</button></div></div>`).join('');
  const loose = f.sets.length ? '' : `<div class="dl-hit-main"><div class="dl-hit-text"><strong>${f.extras.length} files on ${esc(hostOf(f.page))}</strong><span class="dl-meta">Pick the ones you want.</span></div>
    <div class="dl-hit-actions"><button class="pill primary sm" data-dl="page-queue" data-index="-1" ${!pageExtras.size || busy.has('page') ? 'disabled' : ''}>${icon('download', 15)}Download selected</button></div></div>`;
  return `<article class="dl-hit open dl-page-files">${sets}${loose}${extras}
    <div class="dl-extras-foot"><span class="dl-meta">Found on ${esc(hostOf(f.page))}. Hilt fetches each part's page in turn.</span><button class="pill ghost sm" data-dl="page-clear">Dismiss</button></div></article>`;
}

function onPageFiles(f: PageFiles) {
  const same = pageFiles?.page === f.page;
  pageFiles = f;
  if (!same) {
    pageExtras.clear();
    for (const x of f.extras) if (extraOnByDefault(x.name)) pageExtras.add(x.name);
  }
  const parts = f.sets.reduce((n, s) => n + s.parts.length, 0);
  if (!same) notify(parts ? `Found ${parts} parts${f.extras.length ? ` and ${f.extras.length} extra files` : ''} on the page. Download them from Hilt's Downloads tab.` : `Found ${f.extras.length} files on the page.`);
  view = 'find';
  if (document.querySelector('.dl-page')) mountDownloads();
}

async function queuePage(k: number, title?: string) {
  const f = pageFiles;
  if (!f) return;
  const set = f.sets[k];
  const extras = f.extras.filter(x => pageExtras.has(x.name));
  const files = [...(set?.parts ?? []), ...extras].map(x => ({ name: x.name, urls: [x.url], referer: f.page }));
  if (!files.length) return;
  const name = title ?? releaseName(set?.parts[0]?.name ?? extras[0].name);
  await enqueue(name, { host: hostOf(files[0].urls[0]), kind: 'direct', speed: null, size: null, error: null, files });
  notify(`Downloading ${name}: ${files.length} file${files.length > 1 ? 's' : ''}.`);
  pageFiles = null;
}

// FitGirl posts list every part as a plain link, so Hilt can read them without a window.
// AnkerGames pages hide the file behind a button and countdown: those stay on Open page.
const isReleasePage = (m: Mirror) => m.kind === 'unsupported' && m.uris.some(u => /^https?:\/\/(?:www\.)?fitgirl-repacks\.site\//i.test(u));
const OPTIONAL_SET = /^fg-(?:optional|selective)/i;

/** Read a release page (FitGirl's post) in the background and queue its main part set plus the
 * extra files that are on by default. Parts download one after another in a single job. */
async function autoPage(m: Mirror, title: string) {
  let f: PageFiles | null = null;
  let last = '';
  for (const u of m.uris.filter(u => /^https?:/i.test(u))) {
    try {
      f = await invoke<PageFiles | null>('read_page_files', { page: u });
      if (f) break;
    } catch (e) { last = error(e); }
  }
  if (!f) throw new Error(last || "The page doesn't list files Hilt can fetch. Use Open page.");
  pageFiles = f;
  pageExtras.clear();
  for (const x of f.extras) if (extraOnByDefault(x.name)) pageExtras.add(x.name);
  const k = f.sets.findIndex(s => !OPTIONAL_SET.test(s.base) || /selective-english/i.test(s.base));
  const set = f.sets[k];
  if (!set) throw new Error('No part set on the page. Pick files below.');
  if (set.missing) throw new Error(set.missing);
  const optional = f.sets.filter(s => s !== set).length + f.extras.length - pageExtras.size;
  await queuePage(k, title);
  if (optional > 0) notify(`Downloading ${title}: ${set.parts.length + pageExtras.size} files. Skipped ${optional} optional download${optional > 1 ? 's' : ''}.`);
}

function caughtTray() {
  if (!caughtParts.length) return '';
  const n = caughtParts.length;
  return `<article class="dl-hit open"><div class="dl-hit-main"><div class="dl-hit-text">
    <strong>${n} part${n > 1 ? 's' : ''} of ${esc(releaseName(caughtParts[0].name))} caught</strong>
    <span class="dl-meta">${caughtParts.map(c => esc(c.name)).join(' · ')}. Click the remaining parts in the Hilt window, then download the set.</span></div>
    <div class="dl-hit-actions"><button class="pill ghost sm" data-dl="caught-clear">Clear</button>
    <button class="pill primary sm" data-dl="caught-queue" ${busy.has('caught') ? 'disabled' : ''}>${busy.has('caught') ? icon('spinner', 15, 'spin') : icon('download', 15)}Download set</button></div></div></article>`;
}

async function queueCaught(files: Caught[]) {
  const name = releaseName(files[0].name);
  await enqueue(name, { host: hostOf(files[0].url), kind: 'direct', speed: null, size: null, error: null,
    files: files.map(f => ({ name: f.name, urls: [f.url], referer: f.referer })) });
  notify(files.length > 1 ? `Downloading ${files.length} parts of ${name}.` : `Caught ${files[0].name}. Downloading in Hilt.`);
}

async function onCaught(c: Caught) {
  if (c.error) return notify(c.error, 'error');
  if (PART_NAME.test(c.name)) {
    if (!caughtParts.some(p => p.name.toLowerCase() === c.name.toLowerCase())) caughtParts.push(c);
    caughtParts.sort((a, b) => a.name.localeCompare(b.name, undefined, { numeric: true }));
    notify(`Caught ${c.name}.`);
    if (view === 'find') redrawResults();
    return;
  }
  try { await queueCaught([c]); } catch (e) { notify(error(e), 'error'); }
}

function findView() {
  if (!sourcesReady) return '<div class="dl-skeleton" aria-label="Loading sources"><div></div></div>';
  if (!sources.length) return welcome();
  const link = isLink(query);
  let body = '';
  if (link) {
    body = `<article class="dl-hit"><div class="dl-hit-main"><div class="dl-hit-text"><strong>${esc(fileName(query) || 'Link')}</strong>
      <span class="dl-meta">Direct link</span></div><div class="dl-hit-actions">
      <button class="pill ghost sm" data-dl="catch-link" title="Opens the page in Hilt. Click its download button and Hilt takes the file.">${icon('external', 15)}Open page</button>
      <button class="pill primary sm" data-dl="link-now" ${busy.has('link') ? 'disabled' : ''}>${busy.has('link') ? icon('spinner', 15, 'spin') : icon('download', 15)}Download link</button></div></div></article>`;
  } else if (searching && !hits.length) {
    body = `<div class="dl-skeleton">${'<div></div>'.repeat(6)}</div>`;
  } else if (!hits.length) {
    body = `<div class="dl-none">${query ? `No games match “${esc(query)}”.` : 'No games available.'}</div>`;
  } else {
    body = shelf();
  }
  return `<div class="dl-find">
    ${pageTray()}
    ${caughtTray()}
    <div class="dl-searchbar">${icon('search', 18)}
      <input id="dl-q" type="search" autocomplete="off" spellcheck="false" placeholder="Search ${sources.reduce((n, s) => n + s.count, 0).toLocaleString()} downloads, or paste a link" value="${esc(query)}">
      ${searching ? icon('spinner', 16, 'spin') : ''}
    </div>
    <div class="dl-find-bar">${engineSwitch()}${installSwitch()}${folderButton()}</div>
    <div id="dl-results" class="dl-results">${link ? '' : `<div class="dl-shelf-tools" role="group" aria-label="Catalog source"><div>
      <button data-dl="filter-source" aria-pressed="${shelfSource === null}">All sources</button>
      ${sources.map(s => `<button data-dl="filter-source" data-url="${esc(s.url)}" aria-pressed="${s.url === shelfSource}">${esc(s.name)}</button>`).join('')}
      </div></div>`}${body}</div>
  </div>`;
}

function sourcesView() {
  const list = sources
    .map(
      (s) => `<div class="dl-source">${icon('rss', 16)}<div class="dl-source-text"><strong>${esc(s.name)}</strong><span class="mono">${esc(s.url)}</span></div>
      <span class="dl-source-n">${s.count.toLocaleString()} downloads</span><span class="dl-source-t">${ago(s.fetched)}</span>
      <button class="icon-btn" data-dl="source-remove" data-url="${esc(s.url)}" title="Remove source" aria-label="Remove ${esc(s.name)}">${icon('trash', 16)}</button></div>`,
    )
    .join('');
  return `<div class="dl-sources-view">
    ${pasteBox(sources.length > 0)}
    ${sources.length ? `<div class="dl-sources-head"><h2>${sources.length} source${sources.length > 1 ? 's' : ''}</h2>
      <button class="pill ghost sm" data-dl="refresh-sources" ${busy.has('refresh') ? 'disabled' : ''}>${icon(busy.has('refresh') ? 'spinner' : 'refresh', 15, busy.has('refresh') ? 'spin' : '')}Update all</button></div>
      <div class="dl-source-list">${list}</div>` : ''}
    <p class="dl-hint">Hilt ships with no sources. You add them and you're responsible for what they link to.</p>
  </div>`;
}

/** "Installing" while a repack's setup runs, otherwise the stage name. */
function stateLabel(j: Job) {
  return j.stage === 'extracting' && j.progress.phase === 'install' ? 'Installing' : labels[j.stage];
}

function jobRow(j: Job) {
  const p = j.progress;
  const pct = p.total ? Math.min(100, (100 * p.done) / p.total) : 0;
  const act = (a: string, label: string, ic: Parameters<typeof icon>[0]) =>
    `<button class="icon-btn" data-dl="${a}" data-id="${esc(j.id)}" title="${label}" aria-label="${label}">${icon(ic, 16)}</button>`;
  const ctl = ['queued', 'preparing', 'downloading'].includes(j.stage)
    ? act('pause', 'Pause', 'pause')
    : ['paused', 'failed'].includes(j.stage)
      ? act('resume', j.stage === 'failed' ? 'Retry' : 'Resume', j.stage === 'failed' ? 'refresh' : 'play')
      : '';
  const moving = ['downloading', 'extracting', 'importing', 'preparing'].includes(j.stage);
  const line =
    j.stage === 'downloading'
      ? [p.total ? `${bytes(p.done)} of ${bytes(p.total)}` : p.done ? bytes(p.done) : '', j.engine === 'idm' ? 'in IDM' : p.speed ? `${bytes(p.speed)}/s` : '', eta(j), j.parts > 1 ? `part ${j.part} of ${j.parts}` : '']
          .filter(Boolean)
          .join(' · ') || waiting(j)
      : j.stage === 'failed' ? plain(j.detail)
      : j.stage === 'extracting' && p.total
        ? [`${p.phase === 'install' ? 'Installing' : 'Unpacking'} ${p.estimated ? '~' : ''}${pct.toFixed(0)}%`, p.estimated ? `${bytes(p.done)} written` : `${bytes(p.done)} of ${bytes(p.total)}`, p.speed ? `${bytes(p.speed)}/s` : '', j.detail].filter(Boolean).join(' · ')
        : j.detail;
  return `<article class="dl-job ${selectedId === j.id ? 'sel' : ''} ${j.stage}" data-dl="details" data-id="${esc(j.id)}">
    <div class="dl-job-top">
      <div class="dl-job-name"><strong>${esc(j.name)}</strong><span class="dl-state ${j.stage}">${stateLabel(j)}</span>${j.source ? `<span class="dl-from">${esc(j.source)}</span>` : ''}${j.engine === 'idm' ? '<span class="dl-from">IDM</span>' : ''}</div>
      <div class="dl-job-actions">${ctl}
        ${j.stage === 'ready' ? `<button class="pill ghost sm" data-dl="link" data-id="${esc(j.id)}">Choose game .exe</button>` : ''}
        ${j.game ? `<button class="pill ghost sm" data-action="open-game" data-id="${esc(j.game)}">Open game</button>` : ''}
        ${act('folder', 'Open folder', 'folderOpen')}
        ${['ready', 'complete'].includes(j.stage) ? act('forget', j.game ? 'Clear from list (the game stays installed)' : 'Remove and delete all files', 'x') : ['queued', 'paused', 'failed'].includes(j.stage) ? act('forget', 'Remove and delete all files', 'x') : ''}
      </div>
    </div>
    ${moving ? `<div class="dl-track ${p.total ? '' : 'indef'} ${waiting(j) ? 'stalled' : ''}"><i style="width:${pct}%"></i></div>` : ''}
    ${line ? `<p class="dl-line ${j.stage === 'failed' ? 'bad' : ''}">${esc(line)}</p>` : ''}
    ${selectedId === j.id ? `<div class="dl-job-more"><span class="mono">${esc(j.folder)}</span>
      ${j.stage === 'complete' ? `<button class="pill ghost sm" data-dl="move" data-id="${esc(j.id)}">Move installation…</button>` : ''}
      ${['complete', 'ready'].includes(j.stage) ? `<button class="pill ghost sm" data-dl="check-update" data-id="${esc(j.id)}">Check for update</button>` : ''}
      ${updates.get(j.id) ? `<button class="pill primary sm" data-dl="update" data-id="${esc(j.id)}">Download updated copy</button>` : ''}</div>` : ''}
  </article>`;
}

function queueRows() {
  const q = queueQuery.toLowerCase();
  const list = jobs.filter((j) => j.name.toLowerCase().includes(q));
  if (!list.length)
    return `<div class="dl-none">${jobs.length ? 'No downloads match.' : 'Nothing downloading. Find a game and press Download.'}</div>`;
  const now = list.filter(active), rest = list.filter((j) => !active(j));
  return (now.length ? `<h3 class="dl-group">Active</h3>${now.map(jobRow).join('')}` : '') + (rest.length ? `<h3 class="dl-group">Finished and paused</h3>${rest.map(jobRow).join('')}` : '');
}

/** Engine and network errors in words people use. */
function plain(detail: string): string {
  const d = detail.trim();
  if (/timeout: global|timed? ?out/i.test(d)) return 'The connection timed out. Press retry to continue from where it stopped.';
  if (/dns|resolve|name not known/i.test(d)) return "Couldn't reach the server. Check your internet connection and retry.";
  if (/http status: 40[34]|404|not found/i.test(d)) return 'The file is no longer at this link. Try another mirror.';
  if (/http status: 5\d\d/i.test(d)) return 'The server is having problems right now. Retry in a few minutes.';
  if (/no space|disk full/i.test(d)) return 'The drive is full. Free some space and retry.';
  return d;
}

const isTorrent = (j: Job) => /torrent/i.test(j.source ?? '');
const quiet = new Map<string, number>(); // seconds with no data, per job

/** What a download is doing when no bytes are moving yet. */
function waiting(j: Job): string {
  const p = j.progress;
  if (j.stage !== 'downloading' || p.speed > 0) return '';
  if (p.total && p.done >= p.total) return 'Finishing…';
  const idle = quiet.get(j.id) ?? 0;
  if (j.detail && !isTorrent(j)) return j.detail;
  if (isTorrent(j)) {
    if (p.metadata || !p.total) return idle > 45 ? 'No one is sharing this torrent right now. Hilt keeps looking for peers.' : 'Getting torrent details from peers…';
    if (!p.seeders && !p.connections) return idle > 45 ? 'No seeders online. Hilt keeps looking for peers.' : 'Looking for peers…';
    return `Connected to ${p.connections} peer${p.connections === 1 ? '' : 's'}, waiting for data…`;
  }
  return idle > 20 ? 'The server isn\'t sending data. Hilt will retry.' : 'Connecting…';
}

function hms(sec: number) {
  const h = Math.floor(sec / 3600), m = Math.floor((sec % 3600) / 60), x = Math.floor(sec % 60);
  return [h, m, x].map((n) => String(n).padStart(2, '0')).join(':');
}

/** Round a speed up to a clean axis value: 1, 2, 5 × 10^n bytes/s. */
function niceMax(v: number) {
  const e = Math.pow(10, Math.floor(Math.log10(Math.max(v, 1))));
  return ([1, 2, 5, 10].find((m) => m * e >= v) ?? 10) * e;
}

function graph(samples: number[]) {
  const W = 600, H = 150, n = HIST, bw = W / n, top = 6;
  const live = samples.some((v) => v > 0);
  const max = niceMax(Math.max(...samples, 1) * 1.1);
  const y = (v: number) => H - (v / max) * (H - top);
  const pad = n - samples.length;
  const grid = [0, 0.5].map((f) => `<line x1="0" x2="${W}" y1="${(top + (H - top) * f).toFixed(1)}" y2="${(top + (H - top) * f).toFixed(1)}"/>`).join('');
  const base = `<line class="base" x1="0" x2="${W}" y1="${H - 0.5}" y2="${H - 0.5}"/>`;
  if (!live) {
    return `<div class="dl-graph-wrap idle"><svg class="dl-graph" viewBox="0 0 ${W} ${H}" preserveAspectRatio="none" aria-hidden="true"><g class="grid">${grid}</g>${base}</svg>
      <span class="dl-graph-idle"><i></i>Waiting for data</span></div>`;
  }
  const bars = samples
    .map((v, i) => {
      if (v <= 0) return '';
      const h = Math.max(2, H - y(v));
      return `<rect x="${((pad + i) * bw + 0.7).toFixed(1)}" y="${(H - h).toFixed(1)}" width="${(bw - 1.4).toFixed(1)}" height="${h.toFixed(1)}" rx="1" class="${i === samples.length - 1 ? 'now' : ''}"/>`;
    })
    .join('');
  // Rolling 8-second average, drawn from the first second that has data.
  const first = samples.findIndex((v) => v > 0);
  const pts = samples
    .map((_, i) => {
      if (i < first) return null;
      const w = samples.slice(Math.max(first, i - 7), i + 1);
      const v = w.reduce((a, b) => a + b, 0) / w.length;
      return `${((pad + i) * bw + bw / 2).toFixed(1)},${y(v).toFixed(1)}`;
    })
    .filter(Boolean) as string[];
  const area = pts.length > 1 ? `<polygon class="avg-fill" points="${pts[0].split(',')[0]},${H} ${pts.join(' ')} ${pts[pts.length - 1].split(',')[0]},${H}"/>` : '';
  const line = pts.length > 1 ? `<polyline class="avg" points="${pts.join(' ')}"/>` : '';
  return `<div class="dl-graph-wrap"><svg class="dl-graph" viewBox="0 0 ${W} ${H}" preserveAspectRatio="none" role="img" aria-label="Download speed over the last ${HIST} seconds">
    <defs><linearGradient id="dl-bar-g" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="var(--accent)" stop-opacity=".85"/><stop offset="1" stop-color="var(--accent)" stop-opacity=".2"/></linearGradient>
    <linearGradient id="dl-avg-g" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="var(--teal)" stop-opacity=".18"/><stop offset="1" stop-color="var(--teal)" stop-opacity="0"/></linearGradient></defs>
    <g class="grid">${grid}</g>${base}<g class="bars">${bars}</g>${area}${line}</svg>
    <span class="dl-axis top">${bytes(max)}/s</span><span class="dl-axis mid">${bytes(max / 2)}/s</span>
    <span class="dl-axis left">${HIST} s ago</span><span class="dl-axis right">now</span></div>`;
}

function hero() {
  const j = jobs.find(x => x.stage === 'downloading') ?? jobs.find(x => ['preparing','extracting','importing','moving'].includes(x.stage)) ?? jobs.find(x => x.stage === 'queued');
  if (!j) return '';
  const p = j.progress;
  const h = history.get(j.id) ?? [];
  const peak = peaks.get(j.id) ?? 0;
  const pct = p.total ? Math.min(100, (100 * p.done) / p.total) : 0;
  const left = p.speed && p.total > p.done ? (p.total - p.done) / p.speed : 0;
  const approx = p.estimated ? '~' : '';
  const unpack = j.stage === 'extracting' || j.stage === 'importing';
  const title = stateLabel(j);
  const pause = ['queued', 'preparing', 'downloading'].includes(j.stage)
    ? `<button class="dl-hero-pause" data-dl="pause" data-id="${esc(j.id)}" title="Pause" aria-label="Pause">${icon('pause', 18)}</button>`
    : '';
  const stat = (v: string, k: string) => `<div><b>${v}</b><span>${k}</span></div>`;
  return `<section class="dl-hero" aria-live="off">
    <div class="dl-hero-graph">${graph(h)}
      <div class="dl-legend"><span class="bar">Network</span><span class="line">8 s average</span></div></div>
    <div class="dl-hero-side">
      <div class="dl-hero-title"><span>${esc(title)}</span><strong title="${esc(j.name)}">${esc(j.name)}</strong></div>
      <div class="dl-hero-stats">
        ${stat(j.engine === 'idm' ? 'IDM' : bytes(p.speed) + '/s', 'Current')}
        ${stat(peak ? bytes(peak) + '/s' : '—', 'Peak')}
        ${stat(bytes(p.done), 'Downloaded')}
        ${isTorrent(j) ? stat(p.seeders ? String(p.seeders) : '0', 'Seeders') : stat(p.connections ? String(p.connections) : '—', 'Connections')}
      </div>
      <div class="dl-hero-progress">
        <div class="dl-hero-row"><span>${unpack ? `${p.phase === 'install' ? 'Installing' : 'Unpacking with HatchZip'}${p.total ? ` · ${approx}${pct.toFixed(0)}%` : ''}` : `${esc(j.source ?? 'Starting')} · ${pct.toFixed(0)}%`}</span><span>${p.total ? (p.estimated ? `${bytes(p.done)} written` : `${bytes(p.done)} / ${bytes(p.total)}`) : ''}</span></div>
        <div class="dl-track big ${!p.total ? 'indef' : ''} ${waiting(j) ? 'stalled' : ''}"><i style="width:${pct}%"></i></div>
        <div class="dl-hero-row"><span>${left ? approx + hms(left) + ' remaining' : unpack ? (p.total ? 'Finishing up…' : 'Working…') : esc(waiting(j) || 'Starting…')}</span>${pause}</div>
      </div>
    </div>
  </section>`;
}

function updateHero() {
  const el = document.getElementById('dl-hero-slot');
  if (el) el.innerHTML = hero();
}

function queueView() {
  return `<div id="dl-hero-slot">${hero()}</div><div id="dl-rows">${queueRows()}</div>`;
}

function page() {
  return `<section class="page dl-page">
    <header class="dl-head"><h1>Downloads</h1>${tabs()}</header>
    <div class="dl-body ${view !== shownView ? 'enter' : ''}">${view === 'find' ? findView() : view === 'queue' ? queueView() : sourcesView()}</div>
  </section>`;
}

// ---------- rendering ----------
let shownView: View | null = null;
export function mountDownloads() {
  const focus = document.activeElement?.id;
  const caret = (document.activeElement as HTMLInputElement | null)?.selectionStart ?? null;
  main().innerHTML = page();
  shownView = view;
  if (view === 'find' && sources.length && !browseLoaded && !searching && !isLink(query)) void search();
  observeArtwork();
  if (focus) {
    const el = document.getElementById(focus) as HTMLInputElement | null;
    if (el) {
      el.focus();
      if (caret !== null) el.setSelectionRange?.(caret, caret);
    }
  }
}
function redrawResults() {
  const el = document.getElementById('dl-results');
  if (!el) { if (document.querySelector('.dl-page') && view === 'find') mountDownloads(); return; }
  const tmp = document.createElement('div');
  tmp.innerHTML = findView();
  const fresh = tmp.querySelector('#dl-results');
  if (fresh) { el.innerHTML = fresh.innerHTML; observeArtwork(); }
}
function updateQueue() {
  const el = document.getElementById('dl-rows');
  if (el) {
    const html = queueRows();
    if (el.innerHTML !== html) el.innerHTML = html;
  }
  const t = document.querySelector('.dl-tabs');
  if (t) {
    const tmp = document.createElement('div');
    tmp.innerHTML = tabs();
    if (t.outerHTML !== tmp.innerHTML) t.outerHTML = tmp.innerHTML;
  }
}

export function downloadQuery(value?: string) {
  if (value !== undefined) {
    if (view === 'queue') {
      queueQuery = value;
      updateQueue();
    } else {
      query = value;
      const input = document.getElementById('dl-q') as HTMLInputElement | null;
      if (input && input.value !== value) input.value = value;
      scheduleSearch();
    }
  }
  return view === 'queue' ? queueQuery : query;
}

let timer = 0;
function scheduleSearch() {
  clearTimeout(timer);
  ++searchSeq;
  searching = true;
  hits = [];
  redrawResults();
  timer = window.setTimeout(() => void search(), 180);
}
async function search(offset = 0) {
  clearTimeout(timer);
  const seq = ++searchSeq;
  if (isLink(query)) {
    searching = false;
    redrawResults();
    return;
  }
  browseLoaded = true;
  searching = true;
  hits = [];
  redrawResults();
  try {
    const next = await invoke<Shelf>('browse_download_games', { query, recent, provider: shelfSource, offset });
    if (seq !== searchSeq) return;
    hits = next.games;
    spotlight = 0;
    shelfOffset = next.offset;
    shelfTotal = next.total;
    artQueue.clear();
    open_ = null;
    probes.clear();
  } catch (e) {
    if (seq === searchSeq) notify(error(e), 'error');
  } finally {
    if (seq === searchSeq) {
      searching = false;
      if (document.querySelector('.dl-page')) {
        if (document.getElementById('dl-results')) {
          const sb = document.querySelector('.dl-searchbar');
          sb?.querySelector('.spin')?.remove();
          redrawResults();
        } else mountDownloads();
      }
    }
  }
}

let refreshing = false;
export async function refreshDownloads() {
  // Polls even off the Downloads page so the speed graph keeps its history.
  if (refreshing) return;
  refreshing = true;
  try {
    jobs = await invoke<Job[]>('list_downloads');
    for (const j of jobs) {
      const was = stages.get(j.id);
      if (was && was !== j.stage && j.stage === 'complete') play('done');
      if (was && was !== j.stage && j.stage === 'failed') play('error');
      stages.set(j.id, j.stage);
      if (!active(j)) continue;
      const h = history.get(j.id) ?? [];
      h.push(j.stage === 'downloading' ? j.progress.speed : 0);
      if (h.length > HIST) h.splice(0, h.length - HIST);
      history.set(j.id, h);
      peaks.set(j.id, Math.max(peaks.get(j.id) ?? 0, j.progress.speed));
      quiet.set(j.id, j.progress.speed > 0 ? 0 : (quiet.get(j.id) ?? 0) + 1);
    }
    updateQueue();
    updateHero();
  } catch (e) {
    const el = document.getElementById('dl-rows');
    if (el) el.textContent = error(e);
  } finally {
    refreshing = false;
  }
}

/** A link handed over from elsewhere in Hilt: show it ready to download. */
export function captureDownload(link: { url: string }) {
  view = 'find';
  query = link.url;
}

// ---------- actions ----------
async function loadSources() {
  sources = await invoke<Source[]>('download_sources');
  if (!sources.some(s => s.url === shelfSource)) shelfSource = null;
  sourcesReady = true;
  browseLoaded = false;
}

async function recoverBrowserSources(report: AddReport) {
  const remaining: [string, string][] = [];
  let cancelled = false;
  for (const [url, cause] of report.failed) {
    if (cancelled || !url.startsWith('https://') || !cause.includes('(403)')) {
      remaining.push([url, cause]);
      continue;
    }
    try {
      report.added.push(await invoke<Source>('import_source_in_browser', { url }));
    } catch (e) {
      remaining.push([url, error(e)]);
      cancelled = error(e).includes('closed') || error(e).includes('did not receive');
    }
  }
  report.failed = remaining;
}

async function addSources(text: string, paths?: string[]) {
  if ((!text.trim() && !paths?.length) || busy.has('add')) return;
  busy.add('add');
  addMsg = '';
  mountDownloads();
  try {
    const r = paths ? await invoke<AddReport>('import_source_files', { paths }) : await invoke<AddReport>('add_download_sources', { text });
    await recoverBrowserSources(r);
    failedSources = r.failed;
    if (!directory.length && r.failed.some(([url]) => url.startsWith('https://hydralinks.cloud/sources/'))) {
      void invoke<DirectorySource[]>('source_directory_entries').then(items => {
        directory = items;
        if (document.querySelector('#dl-add')) mountDownloads();
      }).catch(() => {});
    }
    await loadSources();
    const n = r.added.reduce((t, s) => t + s.count, 0);
    addMsg = [
      r.added.length ? `Added ${r.added.length} source${r.added.length > 1 ? 's' : ''} with ${n.toLocaleString()} downloads.` : '',
      r.failed.length ? `${r.failed.length} could not be imported.` : '',
    ]
      .filter(Boolean)
      .join(' ');
    if (r.failed.length === 0) pasted = '';
    else pasted = r.failed.map(([u]) => u).join('\n');
    if (r.added.length) {
      hits = [];
      void search();
    }
    if (r.failed.length) view = 'sources';
    else {
      notify(addMsg || 'Source already added.');
      addMsg = '';
      view = 'find';
    }
  } catch (e) {
    addMsg = error(e);
  } finally {
    busy.delete('add');
    mountDownloads();
  }
}

async function probe(i: number) {
  const h = hits[i];
  if (!h) return null;
  const cur = probes.get(i);
  if (cur && cur !== 'loading' && typeof cur !== 'string') return cur;
  probes.set(i, 'loading');
  try {
    const r = await invoke<Probes>('probe_mirrors', { mirrors: h.mirrors });
    if (hits[i] !== h) return null;
    probes.set(i, r);
    return r;
  } catch (e) {
    if (hits[i] === h) probes.set(i, error(e));
    return null;
  }
}

function pickFor(r: Probes): number | null {
  const ok = (p: Probe) => !p.error && p.files.length > 0 && !(engine === 'idm' && p.kind === 'torrent');
  if (r.recommended !== null && ok(r.probes[r.recommended])) return r.recommended;
  let best: number | null = null;
  r.probes.forEach((p, k) => {
    if (ok(p) && (best === null || (p.speed ?? 0) > (r.probes[best].speed ?? 0))) best = k;
  });
  return best;
}

async function enqueue(name: string, p: Probe, mirror?: Mirror) {
  await invoke('queue_download', {
    name: name.replace(/\s+/g, ' ').trim().slice(0, 150),
    packages: [{ source: mirror ? `${mirror.provider} · ${p.host}` : p.host, files: p.files }],
    destination,
    engine,
    silent: installMode === 'silent',
  });
  play('start');
  await refreshDownloads();
}

async function quick(i: number) {
  const key = 'quick-' + i;
  if (busy.has(key)) return;
  busy.add(key);
  const game = hits[i];
  const status = (message: string) => fetching(game.title, message);
  status('Checking the source for a download page…');
  try {
    if (await invoke<boolean>('open_guided_download', {title: game.title, urls: game.mirrors.flatMap(m => m.uris)})) {
      return;
    }
    status(`Checking ${game.mirrors.length} mirrors for available files and download speeds…`);
    const r = await probe(i);
    if (!r) throw new Error(String(probes.get(i)));
    const k = pickFor(r);
    const page = hits[i].mirrors.find(isReleasePage);
    if (k === null && page) {
      status('Reading the release page and checking archive parts…');
      await autoPage(page, game.title);
      status('Files added to the download queue.');
      return;
    }
    if (k === null) {
      open_ = i;
      throw new Error('No mirror could be queued. See the status for each source.');
    }
    const p = r.probes[k];
    status(`Found ${p.files.length} files on ${p.host}. Adding them to the queue…`);
    await enqueue(game.mirrors[k].release, p, game.mirrors[k]);
    status(`Queued files from ${p.host}. See Downloads for transfer progress.`);
    const usable = r.probes.filter((x) => !x.error).length;
    notify(`Downloading from ${p.host}${p.speed ? ` at ${bytes(p.speed)}/s` : ''}${usable > 1 ? `, the fastest of ${usable} mirrors` : ''}.`);
  } catch (e) {
    status(error(e));
    notify(error(e), 'error');
  } finally {
    busy.delete(key);
    redrawResults();
  }
}

async function downloadLink() {
  const url = query.trim();
  busy.add('link');
  redrawResults();
  try {
    const r = await invoke<Probes>('probe_mirrors', { mirrors: [{ uris: [url] }] });
    const p = r.probes[0];
    if (!p || p.error) throw new Error(p?.error ?? 'That link did not work.');
    const name = (p.files[0]?.name ?? fileName(url)).replace(/(?:\.part\d+)?\.(?:7z|zip|rar|torrent|exe)(?:\.\d+)?$/i, '').replace(/[._-]+/g, ' ');
    await enqueue(name || 'Download', p);
    notify('Download started.');
    query = '';
    view = 'queue';
    mountDownloads();
  } catch (e) {
    notify(error(e), 'error');
  } finally {
    busy.delete('link');
    if (view === 'find') redrawResults();
  }
}

export function initDownloads(n: (msg: string, kind?: 'ok' | 'error') => void, libraryChanged: () => Promise<void>) {
  notify = n;
  changed = libraryChanged;
  void loadSources().then(() => { if (document.querySelector('.dl-page')) mountDownloads(); }).catch(e => { sourcesReady = true; notify(error(e), 'error'); });
  void invoke<boolean>('idm_available').then((v) => {
    idm = v;
    if (!idm && engine === 'idm') engine = 'hilt';
  });
  setInterval(() => {
    if (!document.hidden) void refreshDownloads();
  }, 1000);
  void listen<[string, string]>('auto-fetch-status', ({ payload: [title, message] }) => fetching(title, message));
  void listen<Caught>('download-caught', ({ payload }) => void onCaught(payload));
  void listen<PageFiles>('download-page-files', ({ payload }) => onPageFiles(payload));
  void listen<string>('download-notice', ({ payload }) => notify(payload));

  document.addEventListener('input', (e) => {
    const el = e.target as HTMLElement;
    if (el.id === 'dl-q') {
      query = (el as HTMLInputElement).value;
      const top = document.querySelector<HTMLInputElement>('#search');
      if (top && top !== el) top.value = query;
      scheduleSearch();
    } else if (el.id === 'dl-paste') pasted = (el as HTMLTextAreaElement).value;

  });

  document.addEventListener('paste', (e) => {
    const el = e.target as HTMLElement;
    if (el.id !== 'dl-paste') return;
    // One click: pasting source links adds them straight away.
    setTimeout(() => {
      const text = (el as HTMLTextAreaElement).value;
      pasted = text;
      if (/(https?|hydralauncher):\/\//i.test(text)) void addSources(text);
    });
  });

  document.addEventListener('submit', (e) => {
    if (!(e.target instanceof HTMLFormElement) || e.target.id !== 'dl-add') return;
    e.preventDefault();
    void addSources(pasted);
  });

  document.addEventListener('keydown', (e) => {
    if ((e.target as HTMLElement).id === 'dl-q' && e.key === 'Enter' && isLink(query)) void downloadLink();
  });

  document.addEventListener('click', async (e) => {
    const btn = (e.target as HTMLElement).closest<HTMLElement>('[data-dl]');
    if (!btn || (btn as HTMLButtonElement).disabled) return;
    const a = btn.dataset.dl!;
    const i = Number(btn.dataset.index);
    try {
      switch (a) {
        case 'view':
          view = btn.dataset.view as View;
          mountDownloads();
          if (view === 'queue') await refreshDownloads();
          if (view === 'find' && sources.length && !hits.length) void search();
          return;
        case 'directory':
          if (!directoryOpen && !directory.length) directory = await invoke<DirectorySource[]>('source_directory_entries');
          directoryOpen = !directoryOpen;
          return mountDownloads();
        case 'directory-add': {
          const url = document.querySelector<HTMLSelectElement>('#dl-directory-choice')?.value;
          if (url) await addSources(url);
          return;
        }
        case 'open-link':
          return void (await invoke('open_source_link', { url: btn.dataset.url }));
        case 'alternate':
          return addSources(btn.dataset.url!);
        case 'verify-source': {
          btn.setAttribute('disabled', '');
          try {
            const url = btn.dataset.url!;
            const source = await invoke<Source>('import_source_in_browser', { url });
            failedSources = failedSources.filter(([u]) => u !== url);
            pasted = failedSources.map(([u]) => u).join('\n');
            addMsg = '';
            await loadSources();
            notify(`Imported ${source.count.toLocaleString()} downloads from ${source.name}.`);
            view = 'find';
            mountDownloads();
            await search();
          } finally { btn.removeAttribute('disabled'); }
          return;
        }
        case 'import-json': {
          const paths = await open({ multiple: true, filters: [{ name: 'Hydra source', extensions: ['json'] }] });
          if (paths?.length) await addSources('', paths);
          return;
        }
        case 'install-mode':
          installMode = btn.dataset.mode === 'silent' ? 'silent' : 'guided';
          localStorage.setItem('hilt.dl.install', installMode);
          return mountDownloads();
        case 'engine':
          engine = btn.dataset.engine as Engine;
          localStorage.setItem('hilt.dl.engine', engine);
          return view === 'find' ? redrawResults() : mountDownloads();
        case 'folder-pick': {
          const path = await open({ directory: true, title: 'Where Hilt saves downloaded games' });
          if (typeof path === 'string') {
            destination = path;
            localStorage.setItem('hilt.dl.folder', path);
            redrawResults();
            mountDownloads();
          }
          return;
        }
        case 'mirrors':
          if (open_ === i) {
            open_ = null;
            return redrawResults();
          }
          open_ = i;
          return redrawResults();
        case 'spotlight':
        case 'surprise':
          spotlight = a === 'surprise' ? (spotlight + 1 + Math.floor(Math.random() * Math.max(1, hits.length - 1))) % hits.length : i;
          open_ = null;
          redrawResults();
          document.querySelector('.dl-feature')?.scrollIntoView({ block: 'nearest' });
          return;
        case 'sort':
          recent = btn.dataset.sort === 'recent';
          return search();
        case 'filter-source':
          shelfSource = btn.dataset.url || null;
          return search();
        case 'previous':
          return search(Math.max(0, shelfOffset - 18));
        case 'next':
          return search(shelfOffset + hits.length);
        case 'quick':
          return quick(i);
        case 'manual':
        case 'verify-mirror': {
          const k = Number(btn.dataset.option);
          const mirror = hits[i]?.mirrors[k];
          if (!mirror) return;
          const key = 'manual-' + i + '-' + k;
          if (busy.has(key)) return;
          busy.add(key);
          redrawResults();
          try {
            if (a === 'verify-mirror') await invoke('verify_download_host', { uri: mirror.uris[0] });
            const r = await invoke<Probes>('probe_mirrors', { mirrors: [mirror] });
            const p = r.probes[0];
            if (!p || p.error) throw new Error(p?.error ?? 'No file available.');
            await enqueue(mirror.release, p, mirror);
            notify(`Queued ${mirror.provider} · ${mirror.host}.`);
            open_ = null;
          } catch (e) { manualErrors.set(mirror, error(e)); }
          finally { busy.delete(key); redrawResults(); }
          return;
        }
        case 'page-auto': {
          const k = Number(btn.dataset.option);
          const mirror = hits[i]?.mirrors[k];
          if (!mirror) return;
          const key = 'manual-' + i + '-' + k;
          if (busy.has(key)) return;
          busy.add(key);
          redrawResults();
          try {
            await autoPage(mirror, hits[i].title);
            open_ = null;
          } catch (e) { manualErrors.set(mirror, error(e)); }
          finally { busy.delete(key); redrawResults(); }
          return;
        }
        case 'link-now':
          return downloadLink();
        case 'catch-link':
          return void (await invoke('open_catcher', { urls: [query.trim()] }));
        case 'catch-mirror': {
          const mirror = hits[i]?.mirrors[Number(btn.dataset.option)];
          if (!mirror) return;
          await invoke('open_catcher', { urls: mirror.uris });
          if (mirror.uris.length > 1) notify(`Click download on each of the ${mirror.uris.length} pages. Hilt opens the next one after each catch.`);
          return;
        }
        case 'page-extra': {
          const name = btn.dataset.name!;
          if ((btn as HTMLInputElement).checked) pageExtras.add(name); else pageExtras.delete(name);
          return redrawResults();
        }
        case 'page-clear':
          pageFiles = null;
          return redrawResults();
        case 'page-queue': {
          if (busy.has('page')) return;
          busy.add('page');
          redrawResults();
          try {
            await queuePage(Number(btn.dataset.index));
          } finally {
            busy.delete('page');
            redrawResults();
          }
          return;
        }
        case 'caught-clear':
          caughtParts = [];
          return redrawResults();
        case 'caught-queue': {
          if (busy.has('caught')) return;
          busy.add('caught');
          redrawResults();
          try {
            await queueCaught(caughtParts);
            caughtParts = [];
          } finally {
            busy.delete('caught');
            redrawResults();
          }
          return;
        }
        case 'source-remove':
          await invoke('remove_download_source', { url: btn.dataset.url });
          await loadSources();
          hits = [];
          return mountDownloads();
        case 'refresh-sources': {
          busy.add('refresh');
          mountDownloads();
          try {
            const r = await invoke<AddReport>('refresh_download_sources');
            await recoverBrowserSources(r);
            failedSources = r.failed;
            await loadSources();
            notify(r.failed.length ? `${r.failed.length} source${r.failed.length > 1 ? 's' : ''} couldn't be updated.` : 'Sources updated.', r.failed.length ? 'error' : 'ok');
          } finally {
            busy.delete('refresh');
            mountDownloads();
          }
          return;
        }
        case 'details':
          selectedId = selectedId === btn.dataset.id ? '' : (btn.dataset.id ?? '');
          return updateQueue();
        case 'move': {
          const to = await open({ directory: true, title: 'Move the installation here' });
          if (typeof to === 'string') {
            await invoke('relocate_download', { id: btn.dataset.id, destination: to });
            await changed();
            notify('Installation moved.');
          }
          return;
        }
        case 'check-update': {
          const id = btn.dataset.id!;
          const c = await invoke<boolean>('check_download_update', { id });
          updates.set(id, c);
          notify(c ? 'The source file changed. You can download the updated copy.' : 'You have the same file the source has.');
          return updateQueue();
        }
        case 'update':
          await invoke('control_download', { id: btn.dataset.id, action: 'update' });
          updates.delete(btn.dataset.id!);
          notify('Updated copy queued.');
          return refreshDownloads();
        case 'link': {
          const path = await open({
            title: 'Choose the installed game executable',
            defaultPath: jobs.find((j) => j.id === btn.dataset.id)?.folder,
            filters: [{ name: 'Game', extensions: ['exe'] }],
          });
          if (typeof path === 'string') {
            await invoke('link_download', { id: btn.dataset.id, exe: path });
            await changed();
            await refreshDownloads();
          }
          return;
        }
        default:
          e.stopPropagation();
          await invoke('control_download', { id: btn.dataset.id, action: a });
          await refreshDownloads();
      }
    } catch (err) {
      notify(error(err), 'error');
    }
  });
}
