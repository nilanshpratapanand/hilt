// All games Hilt knows about, and a page for each one, whether or not it is on this PC.
// Cheats shown here are only the ones in Hilt's own catalog.
import { invoke } from '@tauri-apps/api/core';
import { open } from '@tauri-apps/plugin-dialog';
import './all-games.css';

type Row = [name: string, engine: string, exes: string[]];
interface CatalogGame { name: string; exe: string[]; cheats: { name: string; category: string; help: string; status: string }[] }

const ENGINES: Record<string, string> = {
  unreal: 'Unreal', 'unity-mono': 'Unity (Mono)', 'unity-il2cpp': 'Unity (IL2CPP)', uwp: 'Microsoft Store', other: 'Other engine',
};
const STEP = 60;
let rows: Row[] | undefined, catalog: CatalogGame[] = [];
let query = '', limit = STEP, pick: (n: number) => void = () => {};

async function load() {
  if (rows) return;
  const [data, games] = await Promise.all([
    import('./assets/games.json'),
    invoke<CatalogGame[]>('catalog_games'),
  ]);
  catalog = games;
  rows = data.default as unknown as Row[];
}

function el<K extends keyof HTMLElementTagNameMap>(tag: K, text = '', cls = '') {
  const e = document.createElement(tag);
  e.textContent = text;
  e.className = cls;
  return e;
}
function pill(label: string, fn: () => void, cls = 'pill ghost sm') {
  const b = el('button', label, cls);
  b.onclick = fn;
  return b;
}
const base = (p: string) => p.split(/[\\/]/).pop()!.toLowerCase();
function cheatsFor(row: Row) {
  const exes = new Set(row[2].map(base));
  return catalog.find((g) => g.exe.some((e) => exes.has(base(e))));
}

export function allQuery(value?: string) {
  if (value !== undefined && value !== query) { query = value; limit = STEP; draw(); }
  return query;
}

function draw() {
  const box = document.querySelector<HTMLElement>('#all-rows');
  if (!box || !rows) return;
  const q = query.trim().toLowerCase();
  const found: number[] = [];
  rows.forEach((r, n) => { if (!q || r[0].toLowerCase().includes(q)) found.push(n); });
  const cards = found.slice(0, limit).map((n) => {
    const r = rows![n];
    const own = cheatsFor(r);
    const card = pill('', () => pick(n), 'all-card');
    card.append(el('span', r[0], 't'), el('span', own ? `${own.cheats.length} cheats` : ENGINES[r[1]] ?? r[1], own ? 's has' : 's'));
    return card;
  });
  box.replaceChildren(...cards);
  document.querySelector('#all-count')!.textContent = `${found.length.toLocaleString()} games`;
  document.querySelector<HTMLElement>('#all-more')!.hidden = found.length <= limit;
}

export function mountAllGames(onPick: (n: number) => void) {
  pick = onPick;
  const main = document.querySelector<HTMLElement>('#main')!;
  if (main.querySelector('.all-games')) return;
  const page = el('section', '', 'page all-games');
  const count = el('p', 'Loading…', 'sub');
  count.id = 'all-count';
  const box = el('div', '', 'all-grid');
  box.id = 'all-rows';
  const more = pill('Show more', () => { limit += STEP; draw(); });
  more.id = 'all-more';
  more.hidden = true;
  page.append(el('h1', 'All games'), count, box, more);
  main.replaceChildren(page);
  load().then(draw).catch((e) => { count.textContent = String(e); });
}

export async function mountGameEntry(
  n: number,
  mine: { id: string; name: string }[],
  act: { open: (id: string) => void; add: (exe: string, name: string) => void },
) {
  const main = document.querySelector<HTMLElement>('#main')!;
  const page = el('section', '', 'page all-entry');
  page.dataset.n = String(n);
  main.replaceChildren(page);
  try { await load(); } catch (e) { page.textContent = String(e); return; }
  const row = rows![n];
  if (!page.isConnected || !row) return;
  const [name, engine, exes] = row;
  const own = cheatsFor(row);
  const added = mine.find((g) => g.name.toLowerCase() === name.toLowerCase());

  const head = el('header', '', 'all-hero');
  const text = el('div');
  text.append(el('h1', name), el('p', `${ENGINES[engine] ?? engine} · ${added ? 'In your library' : 'Not added yet'}`, 'sub'));
  const add = async () => {
    const exe = await open({ multiple: false, title: `Choose the .exe for ${name}`, filters: [{ name: 'Game', extensions: ['exe'] }] });
    if (typeof exe === 'string') act.add(exe, name);
  };
  text.append(added ? pill('Open game', () => act.open(added.id), 'pill white') : pill('Add game', () => void add(), 'pill white'));
  head.append(el('div', name.slice(0, 1).toUpperCase(), 'all-cover'), text);
  page.append(head);

  if (own) {
    page.append(el('p', 'Add the game to switch these on.', 'sub'));
    for (const category of new Set(own.cheats.map((c) => c.category))) {
      const list = el('div', '', 'all-section');
      list.append(el('h3', category));
      for (const c of own.cheats.filter((x) => x.category === category)) {
        const line = el('div', '', 'all-cheat');
        const label = el('div');
        label.append(el('b', c.name), el('span', c.help, 'sub'));
        line.append(label, el('span', c.status === 'verified' ? 'Checked in game' : 'untested', `all-chip ${c.status}`));
        list.append(line);
      }
      page.append(list);
    }
  } else {
    const none = el('div', '', 'all-section');
    none.append(el('h3', 'No cheats yet'), el('p', 'Hilt has no cheat list for this game. You can still add it to manage mods.', 'sub'));
    page.append(none);
  }
  const files = el('details');
  files.append(el('summary', 'Game files Hilt looks for'), ...exes.map((e) => el('code', e)));
  page.append(files);
}
