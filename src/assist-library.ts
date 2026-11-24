import { invoke } from '@tauri-apps/api/core';
import { open } from '@tauri-apps/plugin-dialog';
import './assist-library.css';

const kinds: Record<string, string> = {
  local: 'Local trainer', mod: 'Local SMAPI mod', plugin: 'Local RPG Maker plug-in', notes: 'Offline cheat guide',
  wand: 'Wand / WeMod listing', fling: 'FLiNG trainer page', archive: 'FLiNG archive link', book: 'CheatBook guide link',
};
interface Entry {
  kind: string; title: string; source: string; version?: string; file?: string; page?: string;
  labels?: string[]; labelsPage?: string; text?: string; wandCount?: number; stores?: string[]; sha256?: string;
}
interface Pack { schema: number; entries: Entry[]; issues: {month: number; file: string}[] }
let pack: Pack | undefined, searchIndex: string[] = [], matches: number[] = [];
let query = '', group = '', choice = -1, limit = 50, loading: Promise<void> | undefined, error = '';
const normalize = (s: string) => s.normalize('NFKD').replace(/\p{M}/gu,'').toLowerCase().replace(/[^\p{L}\p{N}]+/gu,' ').trim();
function node<K extends keyof HTMLElementTagNameMap>(tag: K, value = '', cls = '') {
  const el = document.createElement(tag); el.textContent = value; el.className = cls; return el;
}
function button(label: string, fn: () => void | Promise<void>) {
  const b = node('button', label, 'pill ghost sm');
  b.onclick = () => { Promise.resolve().then(fn).catch(e => { const n = document.querySelector('#assist-msg'); if (n) n.textContent = String(e); }); }; return b;
}
function report(msg: string) { const el=document.querySelector('#assist-msg'); if(el) el.textContent=msg; }
async function load(manifest?: string) {
  const raw = await invoke<string>('read_assist_library', { manifest: manifest ?? null });
  const result: Pack = JSON.parse(raw);
  if (result.schema !== 1 || !Array.isArray(result.entries) || !Array.isArray(result.issues)) throw Error('Unrecognized library pack.');
  const index = result.entries.map(e => {
    if (!e || typeof e.title !== 'string' || typeof e.source !== 'string' || !Object.hasOwn(kinds,e.kind)) throw Error('Invalid library entry.');
    return normalize([e.title, e.version, ...(e.labels || []), e.text].filter(Boolean).join(' '));
  });
  pack = result; searchIndex = index; error=''; applyFilter();
}
async function choose() {
  const res=await open({title:'Choose Hilt-Library.json from your extracted pack',multiple:false,filters:[{name:'Hilt library',extensions:['json']}]});
  if(typeof res==='string') { await load(res); if(document.querySelector('.assist-page')) mountAssist(true); }
}
function applyFilter() {
  const words=normalize(query).split(' ').filter(Boolean);
  matches=[]; const exact:number[]=[],prefix:number[]=[];
  for(const [i,e] of (pack?.entries || []).entries()) {
    if(group && group!==e.kind) continue;
    if(!words.every(w=>searchIndex[i].includes(w))) continue;
    if(words.length && normalize(e.title)===words.join(' ')) exact.push(i);
    else if(words.length && normalize(e.title).startsWith(words.join(' '))) prefix.push(i);
    else matches.push(i);
  }
  matches=[...exact,...prefix,...matches]; choice=matches[0]??-1; limit=50;
}
export function assistQuery(value?: string) {
  if(value!==undefined && value!==query) { query=value;applyFilter();refresh(); } return query;
}
export function searchGameAcrossCollections(title: string) {
  group = '';
  query = title;
  applyFilter();
}
function reveal(file: string) { return invoke<void>('reveal_assist_archive',{relative:file}); }
function source(url: string) { return invoke<void>('open_assist_source',{url}); }
function refresh() {
  const area=document.querySelector<HTMLElement>('#assist-rows'),detail=document.querySelector<HTMLElement>('#assist-detail');
  if(!area||!detail||!pack)return;
  area.replaceChildren();detail.replaceChildren();report('');
  const count=document.querySelector('#assist-count');if(count)count.textContent=matches.length.toLocaleString()+' entries';
  for(const i of matches.slice(0,limit)){
    const e=pack.entries[i];const b=node('button','','assist-row');
    b.classList.toggle('current',i===choice);b.setAttribute('aria-pressed',String(i===choice));
    b.append(node('strong',e.title),node('small',kinds[e.kind]));b.onclick=()=>{choice=i;refresh()};area.append(b);
  }
  if(limit<matches.length)area.append(button('Show more',()=>{limit+=50;refresh()}));
  if(choice<0){detail.append(node('p','No entries match this search.'));return}
  const e=pack.entries[choice];
  detail.append(node('small',kinds[e.kind]),node('h2',e.title));
  if(e.version)detail.append(node('p',e.version));
  if(e.stores?.length)detail.append(node('p',e.stores.join(' · ')));
  if(e.wandCount!==undefined)detail.append(node('p',e.wandCount+' assists advertised by Wand.'));
  if(e.kind==='local')detail.append(node('p','Check the release label against your game build. Archive integrity was checked. Gameplay compatibility is untested.'));
  if(e.kind==='mod')detail.append(node('p','Extract CJB Cheats Menu into Stardew Valley/Mods. Launch through SMAPI and press P in game.'));
  if(e.kind==='plugin')detail.append(node('p','Extract the plug-in ZIP. The included instructions cover both RPG Maker projects and unpacked desktop games.'));
  if(e.kind==='wand')detail.append(node('p','These public labels describe controls provided by Wand. Use Wand to activate them.'));
  if(e.file)detail.append(button('Show archive in Explorer',()=>reveal(e.file!)));
  detail.append(button('Open publisher source',()=>source(e.page||e.source)));
  if(e.labelsPage && e.labelsPage!==e.source)detail.append(button('Cheat names source',()=>source(e.labelsPage!)));
  if(e.labels?.length){detail.append(node('h3',e.kind==='fling'?'Published hotkeys':'Cheats and controls'));const ul=node('ul');for(const label of e.labels)ul.append(node('li',label));detail.append(ul)}
  if(e.text)detail.append(node('pre',e.text));
  if(e.sha256){const d=node('details');d.append(node('summary','Archive SHA-256'),node('code',e.sha256));detail.append(d)}
}
export function mountAssist(force=false) {
  const main=document.querySelector<HTMLElement>('#main')!;
  if(!force && main.querySelector('.assist-page'))return;
  const section=node('section','','assist-page');
  section.append(node('h1','Cheat library'));
  const msg=node('p');msg.id='assist-msg';msg.setAttribute('role','status');
  if(!pack){
    section.append(node('p',error||'Loading the library pack…'),button('Choose library pack',choose),msg);
    main.replaceChildren(section);
    if(!loading&&!error) {
      loading=load().catch(e=>{error=String(e)}).finally(()=>{loading=undefined;if(main.contains(section))mountAssist(true)});
    }
    return;
  }
  const bar=node('div','','assist-bar');const filter=node('select');filter.setAttribute('aria-label','Collection');
  for(const [key,label] of [['','All collections'],...Object.entries(kinds)])filter.add(new Option(label,key));
  filter.value=group;filter.onchange=()=>{group=filter.value;applyFilter();refresh()};
  const count=node('span');count.id='assist-count';bar.append(filter,count,button('Choose library pack',choose));
  const grid=node('div','','assist-grid'),rows=node('div'),detail=node('article');
  rows.id='assist-rows';detail.id='assist-detail';grid.append(rows,detail);section.append(bar,msg,grid);
  const books=node('details');books.append(node('summary','Offline CheatBook database and monthly issues'));
  books.append(button('2026 database',()=>reveal('CheatBook-2026.zip')));
  for(const i of pack.issues)books.append(button(new Intl.DateTimeFormat('en',{month:'long',timeZone:'UTC'}).format(Date.UTC(2026,i.month-1,1)),()=>reveal(i.file)));
  section.append(books);main.replaceChildren(section);refresh();
}
