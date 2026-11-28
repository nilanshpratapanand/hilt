// Writes the two short controller sounds (move, key) into src/assets/ui as 32 kHz mono 16-bit wav files,
// the same format as the other UI clips. Plain sine blips with a fast decay, so no audio files are needed.
// node tools/gen-pad-sounds.mjs
import { writeFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { dirname, join } from 'node:path';

const RATE = 32000;
const out = join(dirname(fileURLToPath(import.meta.url)), '..', 'src', 'assets', 'ui');

function wav(samples) {
  const data = Buffer.alloc(samples.length * 2);
  samples.forEach((s, i) => data.writeInt16LE(Math.max(-1, Math.min(1, s)) * 32767, i * 2));
  const h = Buffer.alloc(44);
  h.write('RIFF', 0);
  h.writeUInt32LE(36 + data.length, 4);
  h.write('WAVEfmt ', 8);
  h.writeUInt32LE(16, 16);
  h.writeUInt16LE(1, 20);
  h.writeUInt16LE(1, 22);
  h.writeUInt32LE(RATE, 24);
  h.writeUInt32LE(RATE * 2, 28);
  h.writeUInt16LE(2, 32);
  h.writeUInt16LE(16, 34);
  h.write('data', 36);
  h.writeUInt32LE(data.length, 40);
  return Buffer.concat([h, data]);
}

// A blip: sine sweeping from f0 to f1, quick attack, exponential decay.
function blip(ms, f0, f1, gain, decay) {
  const n = Math.floor((RATE * ms) / 1000);
  const s = new Array(n);
  let phase = 0;
  for (let i = 0; i < n; i++) {
    const t = i / n;
    phase += (2 * Math.PI * (f0 + (f1 - f0) * t)) / RATE;
    const attack = Math.min(1, i / (RATE * 0.002));
    s[i] = Math.sin(phase) * gain * attack * Math.exp(-decay * t);
  }
  return s;
}

writeFileSync(join(out, 'move.wav'), wav(blip(55, 1500, 1150, 0.5, 6)));
writeFileSync(join(out, 'key.wav'), wav(blip(40, 980, 760, 0.55, 7)));
console.log('wrote move.wav and key.wav to', out);
