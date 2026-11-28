export type Sfx = 'tap' | 'press' | 'nav' | 'on' | 'off' | 'open' | 'close' | 'ok' | 'error' | 'start' | 'done' | 'move' | 'key';

const clipUrls = import.meta.glob<string>('./assets/ui/*.wav', { eager: true, import: 'default', query: '?inline' });
const clips = new Map<Sfx, HTMLAudioElement>();

let muted = localStorage.getItem('hilt.sfx.muted') === '1';
let volume = Number(localStorage.getItem('hilt.sfx.volume') ?? '0.55');
let last = -Infinity;
let lastAny = -Infinity;

export const sfxVolume = () => volume;
export const soundNames = () => Array.from(clips.keys());
export const sfxMuted = () => muted;
export function setMuted(m: boolean) {
  muted = m;
  localStorage.setItem('hilt.sfx.muted', m ? '1' : '0');
}
export function setVolume(v: number) {
  volume = Math.max(0, Math.min(1, v));
  localStorage.setItem('hilt.sfx.volume', String(volume));
  for (const clip of clips.values()) clip.volume = volume;
}

export function play(kind: Sfx) {
  if (muted || document.hidden || volume <= 0) return;
  const nowMs = performance.now();
  // Clicks that land together (a button that also opens a menu) play once.
  if ((kind === 'tap' || kind === 'press') && nowMs - last < 40) return;
  // A plain "ok" toast right after a richer sound (download started, toggle) stays silent.
  if (kind === 'ok' && nowMs - lastAny < 300) return;
  last = nowMs;
  lastAny = nowMs;
  const clip = clips.get(kind);
  if (!clip) return;
  clip.volume = volume;
  clip.currentTime = 0;
  void clip.play().catch(() => {});

}

/** Picks the sound for a click from what was clicked. */
export function soundFor(el: HTMLElement): Sfx | null {
  if (el.closest('[data-audition]')) return null;
  if (el.closest('.seg-opt')) return null; // toggles play on/off once the change lands
  if (el.closest('[disabled], .disabled')) return null;
  if (el.closest('.pill.danger, .menu-item.danger')) return 'press';
  if (el.closest('.pill.primary, .pill.white, .dl-hero-pause')) return 'press';
  if (el.closest('[data-action="tab"], [data-dl="view"], .side-link, .lm-tab, [data-action="open-game"], [data-action="home"]')) return 'nav';
  if (el.closest('button, [role="button"], [role="tab"], a, select, input[type="radio"], input[type="checkbox"], .row[data-action]')) return 'tap';
  return null;
}

export function initSfx() {
  for (const [path, url] of Object.entries(clipUrls)) {
    const name = path.split('/').pop()!.replace('.wav', '') as Sfx;
    const clip = new Audio(url);
    clip.preload = 'auto';
    clips.set(name, clip);
  }
  document.addEventListener(
    'pointerdown',
    (e) => {
      if (e.button !== 0) return;
      const k = soundFor(e.target as HTMLElement);
      if (k) play(k);
    },
    { capture: true, passive: true },
  );
  document.addEventListener('keydown', (e) => {
    if ((e.key === 'Enter' || e.key === ' ') && (e.target as HTMLElement).matches?.('button')) {
      const k = soundFor(e.target as HTMLElement);
      if (k) play(k);
    }
  });
}
