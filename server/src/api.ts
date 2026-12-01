import type { Db } from './db.ts';
import { assess, reporterWeight, TRUSTED_FROM, type Outcome } from './score.ts';
import { DAY_MS, dayOf, profileFor, reportsWithWeights } from './trust.ts';

export interface Env { POW_BITS?: string; SALT?: string }

const OUTCOMES: Outcome[] = ['worked', 'no_effect', 'broke'];
const ID = /^[a-z0-9][a-z0-9_-]{0,63}$/;
const TOKEN = /^[A-Za-z0-9._-]{1,64}$/;
const HW = /^[a-z0-9-]{1,32}$/;
const URLISH = /(https?:\/\/|www\.|\b[a-z0-9-]+\.(com|net|org|io|ru|xyz|top|gg|ly|me|cc|tk)\b)/i;
const MAX_BODY = 4096;
const SKEW_MS = 5 * 60_000;

const enc = new TextEncoder();

export const b64u = {
  encode(buf: ArrayBuffer | Uint8Array): string {
    const bytes = buf instanceof Uint8Array ? buf : new Uint8Array(buf);
    let s = '';
    for (const b of bytes) s += String.fromCharCode(b);
    return btoa(s).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
  },
  decode(s: string): Uint8Array {
    const pad = s.replace(/-/g, '+').replace(/_/g, '/') + '==='.slice((s.length + 3) % 4);
    const bin = atob(pad);
    return Uint8Array.from(bin, (c) => c.charCodeAt(0));
  },
};

async function sha256(data: Uint8Array | string): Promise<Uint8Array> {
  return new Uint8Array(await crypto.subtle.digest('SHA-256', typeof data === 'string' ? enc.encode(data) : data));
}
const hex = (b: Uint8Array) => [...b].map((x) => x.toString(16).padStart(2, '0')).join('');

function leadingZeroBits(b: Uint8Array): number {
  let n = 0;
  for (const x of b) {
    if (x === 0) { n += 8; continue; }
    return n + Math.clz32(x) - 24;
  }
  return n;
}

/** Hashcash: costs a new install some CPU time, so mass sign-ups cost real effort. */
export async function powOk(pub: string, nonce: string, bits: number): Promise<boolean> {
  if (!TOKEN.test(nonce)) return false;
  return leadingZeroBits(await sha256(`${pub}:${nonce}`)) >= bits;
}

function json(status: number, body: unknown, extra: Record<string, string> = {}): Response {
  return new Response(JSON.stringify(body), { status, headers: { 'content-type': 'application/json', ...extra } });
}
const fail = (status: number, error: string) => json(status, { ok: false, error });

async function allow(db: Db, key: string, day: number, limit: number): Promise<boolean> {
  await db.run('INSERT INTO ratelimit (key, day, count) VALUES (?, ?, 1) ON CONFLICT(key, day) DO UPDATE SET count = count + 1', key, day);
  const row = await db.first<{ count: number }>('SELECT count FROM ratelimit WHERE key = ? AND day = ?', key, day);
  return (row?.count ?? 0) <= limit;
}

async function ipKey(req: Request, env: Env, day: number): Promise<string> {
  // Never stored raw: a hash with a per-day salt, kept two days, used only for rate limits.
  const ip = req.headers.get('cf-connecting-ip') ?? 'unknown';
  return hex(await sha256(`${env.SALT ?? 'dev'}:${day}:${ip}`)).slice(0, 24);
}

async function verifySigned(req: Request, body: string, db: Db, now: number): Promise<{ install: string } | Response> {
  const install = req.headers.get('x-hilt-install') ?? '';
  const ts = Number(req.headers.get('x-hilt-ts'));
  const sig = req.headers.get('x-hilt-sig') ?? '';
  if (!install || !sig || !Number.isFinite(ts)) return fail(401, 'missing signature headers');
  if (Math.abs(now - ts) > SKEW_MS) return fail(401, 'request is too old or the clock is wrong');
  let ok = false;
  try {
    const key = await crypto.subtle.importKey('raw', b64u.decode(install), { name: 'Ed25519' }, false, ['verify']);
    const url = new URL(req.url);
    const msg = enc.encode(`${ts}\n${req.method}\n${url.pathname}${url.search}\n${body}`);
    ok = await crypto.subtle.verify({ name: 'Ed25519' }, key, b64u.decode(sig), msg);
  } catch { ok = false; }
  if (!ok) return fail(401, 'bad signature');
  const row = await db.first('SELECT id FROM installs WHERE id = ?', install);
  if (!row) return fail(401, 'unknown install; register first');
  return { install };
}

function parseBody(text: string): Record<string, unknown> | null {
  try {
    const v = JSON.parse(text);
    return v && typeof v === 'object' && !Array.isArray(v) ? (v as Record<string, unknown>) : null;
  } catch { return null; }
}

const str = (v: unknown, re: RegExp) => (typeof v === 'string' && re.test(v) ? v : null);
const int = (v: unknown, min: number, max: number) => (typeof v === 'number' && Number.isInteger(v) && v >= min && v <= max ? v : null);

export async function handle(req: Request, db: Db, env: Env, now: number): Promise<Response> {
  const url = new URL(req.url);
  const day = dayOf(now);
  const path = url.pathname;

  if (req.method === 'GET' && path.startsWith('/v1/fix/')) return getFix(decodeURIComponent(path.slice(8)), url, db, now);
  if (req.method === 'GET' && path === '/v1/comments') return getComments(url, db);
  if (req.method !== 'POST') return fail(404, 'not found');

  const text = await req.text();
  if (text.length > MAX_BODY) return fail(413, 'body too large');
  const body = parseBody(text);
  if (!body) return fail(400, 'body must be a JSON object');

  if (path === '/v1/register') return register(req, body, db, env, now, day);

  const who = await verifySigned(req, text, db, now);
  if (who instanceof Response) return who;
  if (path === '/v1/report') return postReport(req, body, who.install, db, env, now, day);
  if (path === '/v1/comment') return postComment(body, who.install, db, now, day);
  if (path === '/v1/comment/vote') return postVote(body, who.install, db, now);
  return fail(404, 'not found');
}

async function register(req: Request, body: Record<string, unknown>, db: Db, env: Env, now: number, day: number) {
  const pub = str(body.pub, /^[A-Za-z0-9_-]{43}$/);
  const nonce = str(body.nonce, TOKEN);
  if (!pub || !nonce) return fail(400, 'pub and nonce are required');
  const bits = Number(env.POW_BITS ?? 18);
  if (!(await powOk(pub, nonce, bits))) return fail(400, 'proof of work is not valid');
  if (!(await allow(db, `reg:${await ipKey(req, env, day)}`, day, 20))) return fail(429, 'too many sign-ups from this network today');
  await db.run('INSERT OR IGNORE INTO installs (id, created_day) VALUES (?, ?)', pub, dayOf(now));
  return json(200, { ok: true });
}

async function postReport(req: Request, b: Record<string, unknown>, install: string, db: Db, env: Env, now: number, day: number) {
  const fix = str(b.fix_id, ID), game = str(b.game_id, ID), build = str(b.build, TOKEN), hw = str(b.hw_group, HW);
  const outcome = OUTCOMES.find((o) => o === b.outcome);
  const ran = int(b.ran_secs, 0, 86_400);
  const hours = typeof b.play_hours === 'number' && b.play_hours >= 0 && b.play_hours <= 10_000 ? b.play_hours : null;
  if (!fix || !game || !build || !hw || !outcome || ran === null || hours === null || typeof b.applied_ok !== 'boolean') {
    return fail(400, 'invalid report fields');
  }
  if (!(await allow(db, `rep:${install}`, day, 30))) return fail(429, 'too many reports today');
  if (!(await allow(db, `repip:${await ipKey(req, env, day)}`, day, 200))) return fail(429, 'too many reports from this network today');
  await db.run(
    'INSERT OR REPLACE INTO reports (install, fix_id, build, game_id, outcome, applied_ok, ran_secs, hw_group, play_hours, day, ts) VALUES (?,?,?,?,?,?,?,?,?,?,?)',
    install, fix, build, game, outcome, b.applied_ok ? 1 : 0, ran, hw, hours, day, now);
  const p = await profileFor(db, install, now, hours);
  return json(200, { ok: true, weight: p ? reporterWeight(p) : 0 });
}

async function getFix(fixId: string, url: URL, db: Db, now: number) {
  const build = str(url.searchParams.get('build'), TOKEN);
  if (!str(fixId, ID) || !build) return fail(400, 'fix id and build are required');
  const reports = await reportsWithWeights(db, fixId, now);
  const s = assess(reports, fixId, build, dayOf(now));
  const counts = { worked: 0, no_effect: 0, broke: 0 };
  const latest = new Map<string, (typeof reports)[number]>();
  for (const r of reports.filter((x) => x.build === build)) latest.set(r.reporter, r);
  for (const r of latest.values()) counts[r.outcome]++;
  return json(200, { ok: true, fix_id: fixId, build, ...s, counts }, { 'cache-control': 'public, max-age=300' });
}

function normalise(t: string) { return t.toLowerCase().replace(/[^\p{L}\p{N}]+/gu, ' ').trim(); }

async function flag(db: Db, install: string) {
  await db.run('UPDATE installs SET spam_flags = spam_flags + 1 WHERE id = ?', install);
}

async function postComment(b: Record<string, unknown>, install: string, db: Db, now: number, day: number) {
  const fix = str(b.fix_id, ID), build = str(b.build, TOKEN);
  const text = typeof b.text === 'string' ? b.text.trim() : '';
  if (!fix || !build) return fail(400, 'fix_id and build are required');
  if (text.length < 10 || text.length > 500) return fail(400, 'comment must be 10 to 500 characters');
  // Only people who actually tried the fix can comment on it.
  const rep = await db.first('SELECT 1 AS x FROM reports WHERE install = ? AND fix_id = ?', install, fix);
  if (!rep) return fail(403, 'send a report for this fix before commenting');
  if (URLISH.test(text)) { await flag(db, install); return fail(400, 'links are not allowed in comments'); }
  const hash = hex(await sha256(normalise(text)));
  const dup = await db.first('SELECT 1 AS x FROM comments WHERE text_hash = ? AND day > ?', hash, day - 7);
  if (dup) { await flag(db, install); return fail(400, 'that comment has already been posted'); }
  if (!(await allow(db, `cmt:${install}`, day, 5))) return fail(429, 'too many comments today');
  await db.run('INSERT INTO comments (install, fix_id, build, text, text_hash, day) VALUES (?,?,?,?,?,?)', install, fix, build, text, hash, day);
  return json(200, { ok: true });
}

async function postVote(b: Record<string, unknown>, voter: string, db: Db, now: number) {
  const id = int(b.comment_id, 1, 2 ** 31);
  if (id === null) return fail(400, 'comment_id is required');
  const c = await db.first<{ install: string }>('SELECT install FROM comments WHERE id = ?', id);
  if (!c) return fail(404, 'no such comment');
  if (c.install === voter) return fail(403, 'you cannot mark your own comment helpful');
  const prof = await profileFor(db, voter, now, 0);
  if (!prof || reporterWeight(prof) < TRUSTED_FROM) return fail(403, 'only established installs can mark comments helpful');
  await db.run('INSERT OR IGNORE INTO comment_votes (comment_id, voter) VALUES (?, ?)', id, voter);
  return json(200, { ok: true });
}

async function getComments(url: URL, db: Db) {
  const fix = str(url.searchParams.get('fix_id'), ID);
  if (!fix) return fail(400, 'fix_id is required');
  const rows = await db.all(
    `SELECT c.id, c.build, c.text, c.day, (SELECT COUNT(*) FROM comment_votes v WHERE v.comment_id = c.id) AS helpful
     FROM comments c WHERE c.fix_id = ? ORDER BY helpful DESC, c.id DESC LIMIT 50`, fix);
  return json(200, { ok: true, comments: rows });
}

export async function nightly(db: Db, now: number, recompute: (db: Db, now: number) => Promise<void>) {
  await recompute(db, now);
  await db.run('DELETE FROM ratelimit WHERE day < ?', dayOf(now) - 1);
}
export { DAY_MS };
