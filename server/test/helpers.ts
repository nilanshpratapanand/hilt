import { DatabaseSync } from 'node:sqlite';
import { readFileSync } from 'node:fs';
import type { Db } from '../src/db.ts';
import { b64u, handle, type Env } from '../src/api.ts';
import { DAY_MS } from '../src/trust.ts';

export function memDb(): Db {
  const s = new DatabaseSync(':memory:');
  s.exec(readFileSync(new URL('../schema.sql', import.meta.url), 'utf8'));
  return {
    async run(sql, ...a) { s.prepare(sql).run(...(a as never[])); },
    async all(sql, ...a) { return s.prepare(sql).all(...(a as never[])) as never; },
    async first(sql, ...a) { return (s.prepare(sql).all(...(a as never[]))[0] ?? null) as never; },
  };
}

export const ENV: Env = { POW_BITS: '6', SALT: 'test' };
export const T0 = 200 * DAY_MS + 3_600_000; // day 200, 01:00

export interface Client { pub: string; priv: CryptoKey }

export async function newClient(): Promise<Client> {
  const kp = (await crypto.subtle.generateKey({ name: 'Ed25519' }, true, ['sign', 'verify'])) as CryptoKeyPair;
  return { pub: b64u.encode(await crypto.subtle.exportKey('raw', kp.publicKey)), priv: kp.privateKey };
}

export async function mine(pub: string, bits: number): Promise<string> {
  for (let i = 0; ; i++) {
    const h = new Uint8Array(await crypto.subtle.digest('SHA-256', new TextEncoder().encode(`${pub}:${i}`)));
    let n = 0;
    for (const x of h) { if (x === 0) { n += 8; continue; } n += Math.clz32(x) - 24; break; }
    if (n >= bits) return String(i);
  }
}

export async function call(db: Db, method: string, path: string, body: unknown, opts: { c?: Client; now?: number; ts?: number; ip?: string; badSig?: boolean } = {}) {
  const now = opts.now ?? T0;
  const text = body === undefined ? '' : JSON.stringify(body);
  const headers: Record<string, string> = { 'cf-connecting-ip': opts.ip ?? '1.1.1.1' };
  if (opts.c) {
    const ts = opts.ts ?? now;
    const msg = new TextEncoder().encode(`${ts}\n${method}\n${path}\n${text}`);
    const sig = b64u.encode(await crypto.subtle.sign({ name: 'Ed25519' }, opts.c.priv, opts.badSig ? new Uint8Array(1) : msg));
    Object.assign(headers, { 'x-hilt-install': opts.c.pub, 'x-hilt-ts': String(ts), 'x-hilt-sig': sig });
  }
  const res = await handle(new Request('https://x.test' + path, { method, headers, body: method === 'GET' ? undefined : text }), db, ENV, now);
  return { status: res.status, body: (await res.json()) as Record<string, any> };
}

export async function register(db: Db, now = T0, ip = '2.2.2.2') {
  const c = await newClient();
  const r = await call(db, 'POST', '/v1/register', { pub: c.pub, nonce: await mine(c.pub, 6) }, { now, ip });
  if (r.status !== 200) throw new Error('register failed ' + JSON.stringify(r.body));
  return c;
}

/** An install that already looks established: old, with evidence-backed reports on other fixes. */
export async function seedTrusted(db: Db, ageDays = 60, evidence = 6): Promise<Client> {
  const c = await newClient();
  const today = Math.floor(T0 / DAY_MS);
  await db.run('INSERT INTO installs (id, created_day) VALUES (?, ?)', c.pub, today - ageDays);
  for (let i = 0; i < evidence; i++) {
    await db.run('INSERT INTO reports (install, fix_id, build, game_id, outcome, applied_ok, ran_secs, hw_group, play_hours, day, ts) VALUES (?,?,?,?,?,?,?,?,?,?,?)',
      c.pub, `seed-${i}`, 'b0', 'seedgame', 'worked', 1, 900, 'seed', 5, today - 30, T0 - 30 * DAY_MS);
  }
  return c;
}

export const goodReport = (over: Record<string, unknown> = {}) => ({
  fix_id: 'f1', game_id: 'g1', build: 'b1', outcome: 'worked', applied_ok: true, ran_secs: 900, hw_group: 'nvidia-win11', play_hours: 12, ...over,
});
