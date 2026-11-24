// Hilt's interface sounds, made on the fly with Web Audio: no audio files, nothing loaded until
// the first click, and nothing running between sounds (each note is a few short-lived nodes).
// The theme is the hilt of a sword: soft wooden ticks for clicks, a clean blade "shing" when
// something finishes.

export type Sfx = 'tap' | 'press' | 'nav' | 'on' | 'off' | 'open' | 'close' | 'ok' | 'error' | 'start' | 'done';

let ctx: AudioContext | null = null;
let master: GainNode | null = null;
let noise: AudioBuffer | null = null;
let muted = localStorage.getItem('hilt.sfx.muted') === '1';
let volume = Number(localStorage.getItem('hilt.sfx.volume') ?? '0.55');
let last = 0;
let lastAny = 0;

export const sfxMuted = () => muted;
export function setMuted(m: boolean) {
  muted = m;
  localStorage.setItem('hilt.sfx.muted', m ? '1' : '0');
}
export function setVolume(v: number) {
  volume = Math.max(0, Math.min(1, v));
  localStorage.setItem('hilt.sfx.volume', String(volume));
  if (master) master.gain.value = volume * 0.5;
}

function audio(): AudioContext | null {
  if (!ctx) {
    try {
      ctx = new AudioContext({ latencyHint: 'interactive' });
    } catch {
      return null;
    }
    master = ctx.createGain();
    master.gain.value = volume * 0.5;
    // Gentle limiter so overlapping sounds never clip.
    const comp = ctx.createDynamicsCompressor();
    comp.threshold.value = -14;
    comp.ratio.value = 6;
    master.connect(comp).connect(ctx.destination);
    noise = ctx.createBuffer(1, ctx.sampleRate * 0.25, ctx.sampleRate);
    const d = noise.getChannelData(0);
    for (let i = 0; i < d.length; i++) d[i] = Math.random() * 2 - 1;
  }
  if (ctx.state === 'suspended') void ctx.resume();
  return ctx;
}

/** One enveloped oscillator note. */
function tone(c: AudioContext, at: number, freq: number, dur: number, gain: number, type: OscillatorType = 'sine', glide?: number) {
  const o = c.createOscillator();
  const g = c.createGain();
  o.type = type;
  o.frequency.setValueAtTime(freq, at);
  if (glide) o.frequency.exponentialRampToValueAtTime(glide, at + dur);
  g.gain.setValueAtTime(0.0001, at);
  g.gain.exponentialRampToValueAtTime(gain, at + 0.005);
  g.gain.exponentialRampToValueAtTime(0.0001, at + dur);
  o.connect(g).connect(master!);
  o.start(at);
  o.stop(at + dur + 0.02);
}

/** A short filtered burst of noise: the "wood" of a tick or the air of a swish. */
function puff(c: AudioContext, at: number, dur: number, gain: number, freq: number, q: number, sweepTo?: number) {
  const s = c.createBufferSource();
  s.buffer = noise;
  const f = c.createBiquadFilter();
  f.type = 'bandpass';
  f.frequency.setValueAtTime(freq, at);
  if (sweepTo) f.frequency.exponentialRampToValueAtTime(sweepTo, at + dur);
  f.Q.value = q;
  const g = c.createGain();
  g.gain.setValueAtTime(0.0001, at);
  g.gain.exponentialRampToValueAtTime(gain, at + 0.004);
  g.gain.exponentialRampToValueAtTime(0.0001, at + dur);
  s.connect(f).connect(g).connect(master!);
  s.start(at);
  s.stop(at + dur + 0.02);
}

/** Metallic ring (FM): carrier with an inharmonic modulator, like a struck blade. */
function blade(c: AudioContext, at: number, freq: number, dur: number, gain: number) {
  const car = c.createOscillator();
  const mod = c.createOscillator();
  const mg = c.createGain();
  const g = c.createGain();
  car.frequency.value = freq;
  mod.frequency.value = freq * 2.76;
  mg.gain.setValueAtTime(freq * 1.6, at);
  mg.gain.exponentialRampToValueAtTime(1, at + dur * 0.7);
  mod.connect(mg).connect(car.frequency);
  g.gain.setValueAtTime(0.0001, at);
  g.gain.exponentialRampToValueAtTime(gain, at + 0.004);
  g.gain.exponentialRampToValueAtTime(0.0001, at + dur);
  car.connect(g).connect(master!);
  car.start(at);
  mod.start(at);
  car.stop(at + dur + 0.02);
  mod.stop(at + dur + 0.02);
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
  const c = audio();
  if (!c || !master) return;
  const t = c.currentTime + 0.002;
  switch (kind) {
    case 'tap': // soft wooden tick
      puff(c, t, 0.035, 0.22, 2400, 3);
      tone(c, t, 1250, 0.04, 0.05, 'sine', 900);
      break;
    case 'press': // primary button: fuller tick with body
      puff(c, t, 0.045, 0.26, 1800, 2.5);
      tone(c, t, 520, 0.08, 0.12, 'triangle', 380);
      break;
    case 'nav': // short air swish between pages
      puff(c, t, 0.12, 0.12, 700, 1.2, 2600);
      break;
    case 'on': // two notes up, a little latch
      tone(c, t, 660, 0.06, 0.1, 'triangle');
      tone(c, t + 0.05, 990, 0.09, 0.1, 'triangle');
      puff(c, t, 0.02, 0.12, 3500, 4);
      break;
    case 'off':
      tone(c, t, 740, 0.06, 0.08, 'triangle');
      tone(c, t + 0.05, 495, 0.09, 0.08, 'triangle');
      break;
    case 'open':
      tone(c, t, 420, 0.12, 0.07, 'sine', 640);
      puff(c, t, 0.08, 0.06, 1200, 1, 3000);
      break;
    case 'close':
      tone(c, t, 600, 0.1, 0.06, 'sine', 380);
      break;
    case 'ok': // quiet confirmation
      tone(c, t, 880, 0.12, 0.06, 'sine');
      tone(c, t + 0.07, 1320, 0.18, 0.05, 'sine');
      break;
    case 'error': // dull double knock
      tone(c, t, 170, 0.09, 0.2, 'triangle', 120);
      tone(c, t + 0.1, 150, 0.12, 0.18, 'triangle', 100);
      break;
    case 'start': // download queued: rising draw of a blade
      puff(c, t, 0.22, 0.1, 900, 2, 5200);
      tone(c, t + 0.05, 520, 0.18, 0.05, 'sine', 1040);
      break;
    case 'done': // finished: the "shing"
      puff(c, t, 0.05, 0.12, 5000, 2);
      blade(c, t, 1318.5, 0.9, 0.09);
      blade(c, t + 0.06, 1975.5, 0.7, 0.05);
      break;
  }
}

/** Picks the sound for a click from what was clicked. */
export function soundFor(el: HTMLElement): Sfx | null {
  if (el.closest('.seg-opt')) return null; // toggles play on/off once the change lands
  if (el.closest('[disabled], .disabled')) return null;
  if (el.closest('.pill.danger, .menu-item.danger')) return 'press';
  if (el.closest('.pill.primary, .pill.white, .dl-hero-pause')) return 'press';
  if (el.closest('[data-action="tab"], [data-dl="view"], .side-link, .lm-tab, [data-action="open-game"], [data-action="home"]')) return 'nav';
  if (el.closest('button, [role="button"], [role="tab"], a, select, input[type="radio"], input[type="checkbox"], .row[data-action]')) return 'tap';
  return null;
}

export function initSfx() {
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
