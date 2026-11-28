// On-screen keyboard for controllers. Opens over a text box, edits the real input as you type, and takes
// over the pad while open: d-pad steps key to key, A types, X backspace, Y space, LB/RB move the cursor,
// Start finishes, B cancels (restores what was there before).
import { play } from './sfx';
import type { PadAction } from './padinput';
import './padkeys.css';

type Field = HTMLInputElement | HTMLTextAreaElement;

type Key = { label: string; kind?: 'char' | 'shift' | 'page' | 'space' | 'back' | 'clear' | 'paste' | 'done' | 'cancel' | 'text'; value?: string; wide?: number };

const LETTERS = ['qwertyuiop', 'asdfghjkl', 'zxcvbnm'];
const SYMBOLS = ['1234567890', '-_=+()[]{}', '!@#$%^&*?'];

let root: HTMLElement | null = null;
let field: Field | null = null;
let original = '';
let page: 'letters' | 'symbols' = 'letters';
let shift = false;
let grid: Key[][] = [];
let row = 0;
let col = 0;

export function keyboardOpen(): boolean {
  return !!root;
}

export function isTextField(el: Element | null): el is Field {
  if (el instanceof HTMLTextAreaElement) return true;
  return el instanceof HTMLInputElement && ['text', 'search', 'url', 'email', 'password', 'number', ''].includes(el.type);
}

function build(): Key[][] {
  const chars = page === 'letters' ? LETTERS : SYMBOLS;
  const map = (s: string): Key[] =>
    s.split('').map((c) => ({ label: page === 'letters' && shift ? c.toUpperCase() : c, kind: 'char', value: page === 'letters' && shift ? c.toUpperCase() : c }));
  const rows: Key[][] = [];
  if (page === 'letters') rows.push('1234567890'.split('').map((c) => ({ label: c, kind: 'char', value: c })));
  rows.push(map(chars[0]), map(chars[1]));
  rows.push([{ label: page === 'letters' ? (shift ? 'ABC' : 'abc') : '', kind: page === 'letters' ? 'shift' : 'char', value: '' }, ...map(chars[2]), { label: '⌫', kind: 'back' }]);
  if (page === 'symbols') rows[rows.length - 1].shift();
  rows.push([
    { label: page === 'letters' ? '?123' : 'ABC', kind: 'page' },
    { label: '.', kind: 'char', value: '.' },
    { label: '/', kind: 'char', value: '/' },
    { label: ':', kind: 'char', value: ':' },
    { label: '.com', kind: 'text', value: '.com' },
    { label: 'space', kind: 'space', wide: 3 },
    { label: 'Paste', kind: 'paste' },
    { label: 'Clear', kind: 'clear' },
    { label: 'Done', kind: 'done' },
  ]);
  return rows;
}

function render() {
  if (!root) return;
  grid = build();
  row = Math.min(row, grid.length - 1);
  col = Math.min(col, grid[row].length - 1);
  const rowsEl = root.querySelector('.pk-rows') as HTMLElement;
  rowsEl.innerHTML = '';
  grid.forEach((r, ri) => {
    const line = document.createElement('div');
    line.className = 'pk-row';
    r.forEach((k, ci) => {
      const b = document.createElement('button');
      b.type = 'button';
      b.tabIndex = -1;
      b.className = `pk-key pk-${k.kind ?? 'char'}${ri === row && ci === col ? ' on' : ''}${k.kind === 'shift' && shift ? ' lit' : ''}`;
      b.style.flex = String(k.wide ?? 1);
      b.textContent = k.label;
      // Mouse and touch work too.
      b.addEventListener('mousedown', (e) => {
        e.preventDefault();
        row = ri;
        col = ci;
        activate();
      });
      line.appendChild(b);
    });
    rowsEl.appendChild(line);
  });
  const prev = root.querySelector('.pk-preview') as HTMLElement;
  if (field) {
    const v = field instanceof HTMLInputElement && field.type === 'password' ? '•'.repeat(field.value.length) : field.value;
    const p = field.selectionStart ?? v.length;
    prev.textContent = '';
    prev.append(v.slice(0, p));
    const caret = document.createElement('span');
    caret.className = 'pk-caret';
    prev.append(caret, v.slice(p));
  }
}

function fire(type: string) {
  field?.dispatchEvent(new Event(type, { bubbles: true }));
}

function insert(text: string) {
  if (!field) return;
  const s = field.selectionStart ?? field.value.length;
  const e = field.selectionEnd ?? s;
  field.setRangeText(text, s, e, 'end');
  fire('input');
  if (shift && page === 'letters') {
    shift = false; // one capital at a time
  }
  render();
}

function backspace() {
  if (!field) return;
  const s = field.selectionStart ?? field.value.length;
  const e = field.selectionEnd ?? s;
  if (s === e && s > 0) field.setRangeText('', s - 1, e, 'end');
  else if (s !== e) field.setRangeText('', s, e, 'end');
  fire('input');
  render();
}

function caret(step: number) {
  if (!field) return;
  const p = Math.min(field.value.length, Math.max(0, (field.selectionStart ?? 0) + step));
  field.setSelectionRange(p, p);
  render();
}

function activate() {
  const k = grid[row]?.[col];
  if (!k) return;
  play('key');
  switch (k.kind) {
    case 'char':
    case 'text':
      insert(k.value ?? '');
      break;
    case 'space':
      insert(' ');
      break;
    case 'back':
      backspace();
      break;
    case 'shift':
      shift = !shift;
      render();
      break;
    case 'page':
      page = page === 'letters' ? 'symbols' : 'letters';
      render();
      break;
    case 'clear':
      if (field) {
        field.value = '';
        fire('input');
      }
      render();
      break;
    case 'paste':
      void navigator.clipboard
        .readText()
        .then((t) => t && insert(t.replace(/[\r\n]+/g, ' ')))
        .catch(() => {});
      break;
    case 'done':
      close(true);
      break;
  }
}

function step(dir: 'up' | 'down' | 'left' | 'right') {
  const n = grid.length;
  if (dir === 'left' || dir === 'right') {
    const len = grid[row].length;
    col = (col + (dir === 'right' ? 1 : -1) + len) % len;
  } else {
    // Keep the same visual position when moving between rows of different length.
    const frac = (col + 0.5) / grid[row].length;
    row = (row + (dir === 'down' ? 1 : -1) + n) % n;
    col = Math.min(grid[row].length - 1, Math.floor(frac * grid[row].length));
  }
  play('move');
  render();
}

/** Opens the keyboard for a text box. */
export function openKeyboard(target: Field) {
  if (root) return;
  field = target;
  original = target.value;
  page = 'letters';
  shift = false;
  row = 1;
  col = 0;
  root = document.createElement('div');
  root.className = 'pk';
  root.innerHTML =
    '<div class="pk-card"><div class="pk-label"></div><div class="pk-preview"></div><div class="pk-rows"></div>' +
    '<div class="pk-hint"><b>A</b> type <b>X</b> delete <b>Y</b> space <b>LB RB</b> cursor <b>Start</b> done <b>B</b> cancel</div></div>';
  (root.querySelector('.pk-label') as HTMLElement).textContent =
    target.getAttribute('aria-label') || target.placeholder || 'Type here';
  document.body.appendChild(root);
  field.focus({ preventScroll: true });
  const end = field.value.length;
  field.setSelectionRange(end, end);
  play('open');
  render();
}

function close(keep: boolean) {
  if (!root || !field) return;
  if (!keep) {
    field.value = original;
    fire('input');
  } else {
    fire('change');
  }
  const f = field;
  root.remove();
  root = null;
  field = null;
  play(keep ? 'tap' : 'close');
  f.focus({ preventScroll: true });
}

/** Feeds a pad press to the keyboard. Returns true when the keyboard used it, so nothing else should. */
export function padKeysHandle(a: PadAction): boolean {
  if (!root) return false;
  switch (a) {
    case 'up':
    case 'down':
    case 'left':
    case 'right':
      step(a);
      break;
    case 'a':
      activate();
      break;
    case 'x':
      play('key');
      backspace();
      break;
    case 'y':
      play('key');
      insert(' ');
      break;
    case 'lb':
      caret(-1);
      break;
    case 'rb':
      caret(1);
      break;
    case 'start':
      close(true);
      break;
    case 'b':
      close(false);
      break;
  }
  return true;
}
