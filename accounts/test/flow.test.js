import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { DatabaseSync } from 'node:sqlite';
import app, { sha256, hmac, proUntil } from '../src/index.js';

function d1() {
  const db = new DatabaseSync(':memory:');
  db.exec(readFileSync(new URL('../schema.sql', import.meta.url), 'utf8'));
  const stmt = (sql, args = []) => ({ bind: (...a) => stmt(sql, a), first: async () => db.prepare(sql).get(...args) ?? null, all: async () => ({ results: db.prepare(sql).all(...args) }), run: async () => db.prepare(sql).run(...args) });
  return { prepare: (s) => stmt(s) };
}
const keys = await crypto.subtle.generateKey({ name: 'Ed25519' }, true, ['sign', 'verify']);
const env = { DB: d1(), BASE_URL: 'https://a.test', GOOGLE_CLIENT_ID: 'cid', GOOGLE_CLIENT_SECRET: 's', RAZORPAY_KEY_ID: 'k', RAZORPAY_KEY_SECRET: 's', RAZORPAY_WEBHOOK_SECRET: 'wh', SIGNING_KEY: Buffer.from(await crypto.subtle.exportKey('pkcs8', keys.privateKey)).toString('base64') };
const call = (path, init) => app.fetch(new Request('https://a.test' + path, init), env);
const post = (path, body, headers) => call(path, { method: 'POST', body: typeof body === 'string' ? body : JSON.stringify(body), headers });

globalThis.fetch = async (u) => String(u).includes('google')
  ? Response.json({ id_token: `x.${Buffer.from(JSON.stringify({ sub: 'u1', email: 'a@b.c', email_verified: true, aud: 'cid', iss: 'https://accounts.google.com', exp: 4e9 })).toString('base64url')}.y` })
  : Response.json({ id: 'order_1' });

async function signIn(device) {
  const verifier = 'v' + device;
  const s = await (await post('/app/start', { challenge: await sha256(verifier), device })).json();
  const form = new URLSearchParams({ id: s.id, code: s.code });
  const r = await post('/signin', form.toString(), { 'content-type': 'application/x-www-form-urlencoded' });
  assert.equal(r.status, 303);
  const state = new URL(r.headers.get('location')).searchParams.get('state');
  assert.equal((await call(`/auth/callback?state=${state}&code=c`)).status, 400, 'needs the cookie');
  assert.equal((await call(`/auth/callback?state=${state}&code=c`, { headers: { cookie: `s=${state}` } })).status, 200);
  assert.equal((await post('/app/poll', { id: s.id, verifier: 'wrong' })).status, 400);
  return post('/app/poll', { id: s.id, verifier });
}
const read = (lic) => JSON.parse(Buffer.from(lic.split('.')[0], 'hex'));

test('sign in, pay, refund, device limit', async () => {
  const a = await (await signIn('a'.repeat(32))).json();
  assert.equal(read(a.licence).pro_until, 0);

  const buy = await (await post('/app/buy', { session: a.session })).json();
  const t = new URL(buy.url).search;
  assert.equal((await call('/pay' + t)).status, 200);
  assert.equal((await call('/pay' + t)).status, 400, 'link works once');

  const paid = JSON.stringify({ event: 'order.paid', payload: { order: { entity: { id: 'order_1', amount_paid: 6000, currency: 'INR' } }, payment: { entity: { id: 'pay_1' } } } });
  assert.equal((await post('/webhook', paid, { 'x-razorpay-signature': 'bad' })).status, 401);
  const sig = await hmac('wh', paid);
  await post('/webhook', paid, { 'x-razorpay-signature': sig });
  const until = await proUntil(env.DB, 'u1');
  await post('/webhook', paid, { 'x-razorpay-signature': sig });
  assert.equal(await proUntil(env.DB, 'u1'), until, 'replay adds nothing');
  assert.ok(until > Date.now() / 1000 + 44 * 86400);

  const back = JSON.stringify({ event: 'refund.processed', payload: { refund: { entity: { payment_id: 'pay_1' } } } });
  await post('/webhook', back, { 'x-razorpay-signature': await hmac('wh', back) });
  assert.equal(await proUntil(env.DB, 'u1'), 0);

  assert.equal((await signIn('b'.repeat(32))).status, 200);
  assert.equal((await signIn('c'.repeat(32))).status, 403);
});
