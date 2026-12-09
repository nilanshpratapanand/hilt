import { onPad, onPadCount, onPadScroll, startPadInput, type PadAction } from './padinput';
import { play, soundFor } from './sfx';
import { isTextField, openKeyboard, padKeysHandle } from './padkeys';
import './padnav.css';

type Toast = (msg: string, kind?: 'ok' | 'warn' | 'error') => void;

type Dir = 'up' | 'down' | 'left' | 'right';

const SELECTOR = [
  'button:not([disabled])',
  'a[href]',
  'input:not([type=hidden]):not([disabled])',
  'select:not([disabled])',
  'textarea:not([disabled])',
  'summary',
  '[role=button]:not([aria-disabled=true])',
  '[tabindex]:not([tabindex="-1"])',
].join(',');

const PAGES = ['library', 'downloads', 'overlay', 'controllers', 'assist-library'];

function visible(el: HTMLElement): boolean {
  if (el.closest('[hidden],[inert],[aria-hidden=true]')) return false;
  const r = el.getBoundingClientRect();
  if (r.width < 4 || r.height < 4) return false;
  const st = getComputedStyle(el);
  return st.visibility !== 'hidden' && st.display !== 'none' && st.pointerEvents !== 'none';
}

/** Where the pad can go right now: the open popup menu, the open dialog, or the whole window. */
function scope(): HTMLElement {
  const menu = document.querySelector<HTMLElement>('#menu-root.open .menu');
  if (menu) return menu;
  const modal = document.querySelector<HTMLElement>('#modal-root.open .modal');
  return modal ?? document.body;
}

function focusables(): HTMLElement[] {
  return Array.from(scope().querySelectorAll<HTMLElement>(SELECTOR)).filter(visible);
}

function current(): HTMLElement | null {
  const el = document.activeElement as HTMLElement | null;
  if (!el || el === document.body || !scope().contains(el) || !visible(el)) return null;
  return el;
}

function focusEl(el: HTMLElement) {
  document.body.classList.add('pad-nav');
  el.focus({ preventScroll: true });
  el.scrollIntoView({ block: 'nearest', inline: 'nearest' });
}

function firstTarget(all: HTMLElement[]): HTMLElement | undefined {
  // Prefer the page content over the sidebar so the first press lands somewhere useful.
  const main = all.find((el) => el.closest('main, .main, .page, .content, .modal'));
  return main ?? all[0];
}

function move(dir: Dir) {
  const all = focusables();
  const from = current();
  if (!from) {
    const t = firstTarget(all);
    if (t) focusEl(t);
    return;
  }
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

/** Left/right (and up/down on a dropdown) change a slider, number box or dropdown instead of moving away. */
function adjust(el: HTMLElement, dir: Dir): boolean {
  if (el instanceof HTMLInputElement && (el.type === 'range' || el.type === 'number') && (dir === 'left' || dir === 'right')) {
    const step = Number(el.step) || 1;
    const next = Number(el.value || 0) + (dir === 'right' ? step : -step);
    el.value = String(Math.min(el.max ? Number(el.max) : Infinity, Math.max(el.min ? Number(el.min) : -Infinity, next)));
    el.dispatchEvent(new Event('input', { bubbles: true }));
    el.dispatchEvent(new Event('change', { bubbles: true }));
    return true;
  }
  if (el instanceof HTMLSelectElement && (dir === 'left' || dir === 'right')) {
    const i = Math.min(el.options.length - 1, Math.max(0, el.selectedIndex + (dir === 'right' ? 1 : -1)));
    if (i !== el.selectedIndex) {
      el.selectedIndex = i;
      el.dispatchEvent(new Event('input', { bubbles: true }));
      el.dispatchEvent(new Event('change', { bubbles: true }));
    }
    return true;
  }
  return false;
}

function press(el: HTMLElement) {
  // A pad press never fires pointerdown, so the click sound has to be played here.
  const s = soundFor(el);
  if (s) play(s);
  else if (el.closest('button, a, [role=button], .menu-item')) play('tap');
  if (el.classList.contains('menu-item')) {
    // Popup menus act on mouse-down, not click.
    el.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true }));
    return;
  }
  if (isTextField(el)) {
    openKeyboard(el);
    return;
  }
  if (el instanceof HTMLSelectElement) {
    try {
      el.showPicker();
    } catch {
      el.focus();
    }
    return;
  }
  el.click();
}

function back() {
  if (document.querySelector('#menu-root.open')) {
    play('close');
    document.body.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true }));
    return;
  }
  if (document.querySelector('#modal-root.open')) {
    play('close');
    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    return;
  }
  const el = document.activeElement;
  if (el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement) el.blur();
  const b = document.querySelector<HTMLButtonElement>('[data-action="back"]');
  if (b && !b.disabled) {
    play('nav');
    b.click();
  }
}

function cycle(step: number) {
  play('nav');
  const tabs = Array.from(document.querySelectorAll<HTMLElement>('.side-item[data-action="tab"]')).filter(visible);
  if (tabs.length) {
    const i = Math.max(0, tabs.findIndex((t) => t.classList.contains('active')));
    tabs[(i + step + tabs.length) % tabs.length].click();
    return;
  }
  const links = PAGES.map((p) => document.querySelector<HTMLElement>(`.side-link[data-action="${p}"]`)).filter(
    (x): x is HTMLElement => !!x,
  );
  if (!links.length) return;
  const i = Math.max(0, links.findIndex((t) => t.classList.contains('active')));
  links[(i + step + links.length) % links.length].click();
}

function scroller(from: Element | null): HTMLElement {
  for (let el = from as HTMLElement | null; el && el !== document.body; el = el.parentElement) {
    const o = getComputedStyle(el).overflowY;
    if ((o === 'auto' || o === 'scroll') && el.scrollHeight > el.clientHeight + 4) return el;
  }
  const main = document.querySelector<HTMLElement>('main, .main');
  return main && main.scrollHeight > main.clientHeight ? main : (document.scrollingElement as HTMLElement);
}

function onAction(a: PadAction, toggleFullscreen: () => void) {
  if (padKeysHandle(a)) return; // the on-screen keyboard owns the pad while open
  if (a === 'up' || a === 'down' || a === 'left' || a === 'right') {
    const el = current();
    if (el && adjust(el, a)) return;
    move(a);
  } else if (a === 'a') {
    const el = current();
    if (el) press(el);
    else {
      const t = firstTarget(focusables());
      if (t) focusEl(t);
    }
  } else if (a === 'b') {
    back();
  } else if (a === 'lb') {
    cycle(-1);
  } else if (a === 'rb') {
    cycle(1);
  } else if (a === 'y') {
    const s = document.querySelector<HTMLInputElement>('input[type=search], .search input');
    if (s && visible(s)) {
      focusEl(s);
      openKeyboard(s);
    }
  } else if (a === 'start') {
    toggleFullscreen();
  }
}

export function initPadNav(toast: Toast, toggleFullscreen: () => void) {
  window.addEventListener('keydown', e => {
    if (e.defaultPrevented || e.altKey || e.ctrlKey || e.metaKey || isTextField(document.activeElement)) return;
    if (!document.querySelector('.page.library, .page.game') || scope() !== document.body) return;
    if (e.key === 'Escape' || e.key === 'Backspace') {
      e.preventDefault();
      back();
      return;
    }
    const directions: Record<string, Dir> = { ArrowUp: 'up', ArrowDown: 'down', ArrowLeft: 'left', ArrowRight: 'right' };
    const direction = directions[e.key];
    if (direction) {
      e.preventDefault();
      move(direction);
    }
  });
  startPadInput();
  onPad(a => onAction(a, toggleFullscreen));
  onPadCount((n) => {
    if (n > 0) toast('Controller connected. Press Start for full-screen Library.');
    else toast('Controller disconnected.', 'warn');
  });
  onPadScroll((dy) => {
    scroller(document.activeElement).scrollBy({ top: dy });
  });
  // Back to normal mouse use: hide the controller focus ring.
  window.addEventListener('mousemove', (e) => {
    if (e.movementX || e.movementY) document.body.classList.remove('pad-nav');
  });
}
