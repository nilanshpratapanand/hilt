import test from 'node:test';
import assert from 'node:assert/strict';
import { call, goodReport, memDb, mine, newClient, register, seedTrusted, T0 } from './helpers.ts';
import { DAY_MS, recomputeAccuracy } from '../src/trust.ts';

const day = (n: number) => T0 + n * DAY_MS;

test('register needs valid proof of work and is limited per network', async () => {
  const db = memDb();
  const c = await newClient();
  const bad = await call(db, 'POST', '/v1/register', { pub: c.pub, nonce: 'nope' });
  assert.equal(bad.status, 400);
  const ok = await call(db, 'POST', '/v1/register', { pub: c.pub, nonce: await mine(c.pub, 6) });
  assert.equal(ok.status, 200);
  const again = await call(db, 'POST', '/v1/register', { pub: c.pub, nonce: await mine(c.pub, 6) });
  assert.equal(again.status, 200, 'registering twice is harmless');
  let blocked = 0;
  for (let i = 0; i < 25; i++) {
    const k = await newClient();
    const r = await call(db, 'POST', '/v1/register', { pub: k.pub, nonce: await mine(k.pub, 6) }, { ip: '9.9.9.9' });
    if (r.status === 429) blocked++;
  }
  assert.ok(blocked >= 5, `expected sign-ups from one network to be limited, blocked ${blocked}`);
});

test('reports need a good signature, a fresh timestamp and a known install', async () => {
  const db = memDb();
  const c = await register(db);
  assert.equal((await call(db, 'POST', '/v1/report', goodReport())).status, 401, 'unsigned');
  assert.equal((await call(db, 'POST', '/v1/report', goodReport(), { c, badSig: true })).status, 401, 'bad signature');
  assert.equal((await call(db, 'POST', '/v1/report', goodReport(), { c, ts: T0 - 10 * 60_000 })).status, 401, 'stale timestamp');
  const stranger = await newClient();
  assert.equal((await call(db, 'POST', '/v1/report', goodReport(), { c: stranger })).status, 401, 'unknown install');
  const ok = await call(db, 'POST', '/v1/report', goodReport(), { c });
  assert.equal(ok.status, 200);
  assert.ok(ok.body.weight < 0.4, 'a brand-new install gets low weight');
  assert.equal((await call(db, 'POST', '/v1/report', goodReport({ outcome: 'great' }), { c })).status, 400);
  assert.equal((await call(db, 'POST', '/v1/report', goodReport({ ran_secs: -1 }), { c })).status, 400);
  assert.equal((await call(db, 'POST', '/v1/report', goodReport({ fix_id: 'Bad Id!' }), { c })).status, 400);
});

test('a signature cannot be reused for a different body', async () => {
  const db = memDb();
  const c = await register(db);
  const { b64u } = await import('../src/api.ts');
  const body = JSON.stringify(goodReport());
  const sig = b64u.encode(await crypto.subtle.sign({ name: 'Ed25519' }, c.priv, new TextEncoder().encode(`${T0}\nPOST\n/v1/report\n${body}`)));
  const tampered = JSON.stringify(goodReport({ outcome: 'broke' }));
  const { handle } = await import('../src/api.ts');
  const res = await handle(new Request('https://x.test/v1/report', { method: 'POST', body: tampered, headers: { 'x-hilt-install': c.pub, 'x-hilt-ts': String(T0), 'x-hilt-sig': sig } }), db, { POW_BITS: '6' }, T0);
  assert.equal(res.status, 401);
});

test('a player is limited to 30 reports a day', async () => {
  const db = memDb();
  const c = await seedTrusted(db);
  let last = 200;
  for (let i = 0; i < 32; i++) last = (await call(db, 'POST', '/v1/report', goodReport({ fix_id: `f${i}` }), { c })).status;
  assert.equal(last, 429);
});

test('eight established players on different days and hardware verify a fix', async () => {
  const db = memDb();
  for (let i = 0; i < 8; i++) {
    const c = await seedTrusted(db);
    const r = await call(db, 'POST', '/v1/report', goodReport({ hw_group: i % 2 ? 'amd-win10' : 'nvidia-win11' }), { c, now: day(i), ip: `5.5.5.${i}` });
    assert.equal(r.status, 200);
    assert.ok(r.body.weight >= 0.5, `weight ${r.body.weight}`);
  }
  const s = await call(db, 'GET', '/v1/fix/f1?build=b1', undefined, { now: day(9) });
  assert.equal(s.body.verdict, 'verified', JSON.stringify(s.body));
  assert.equal(s.body.counts.worked, 8);
  const other = await call(db, 'GET', '/v1/fix/f1?build=b2', undefined, { now: day(9) });
  assert.notEqual(other.body.verdict, 'verified', 'a different game build is not covered');
});

test('hundreds of fresh, unproven installs cannot verify or even mark a fix likely', async () => {
  const db = memDb();
  const today = Math.floor(T0 / DAY_MS);
  for (let i = 0; i < 300; i++) {
    const c = await newClient();
    await db.run('INSERT INTO installs (id, created_day) VALUES (?, ?)', c.pub, today);
    const r = await call(db, 'POST', '/v1/report', goodReport({ applied_ok: false, ran_secs: 0, hw_group: i % 2 ? 'a' : 'b' }), { c, now: day(i % 9), ip: `6.6.${i % 200}.${i % 250}` });
    assert.equal(r.status, 200);
  }
  const s = await call(db, 'GET', '/v1/fix/f1?build=b1', undefined, { now: day(10) });
  assert.equal(s.body.trusted_successes, 0);
  assert.ok(!['verified', 'likely'].includes(s.body.verdict), JSON.stringify(s.body));
});

test('fresh fakes can neither rescue a broken fix nor sink a good one', async () => {
  const db = memDb();
  const today = Math.floor(T0 / DAY_MS);
  for (let i = 0; i < 8; i++) {
    const c = await seedTrusted(db);
    await call(db, 'POST', '/v1/report', goodReport({ fix_id: 'bad', outcome: 'no_effect', hw_group: i % 2 ? 'a' : 'b' }), { c, now: day(i), ip: `4.4.4.${i}` });
  }
  for (let i = 0; i < 100; i++) {
    const c = await newClient();
    await db.run('INSERT INTO installs (id, created_day) VALUES (?, ?)', c.pub, today);
    await call(db, 'POST', '/v1/report', goodReport({ fix_id: 'bad' }), { c, now: day(4), ip: `3.3.${i}.1` });
  }
  assert.equal((await call(db, 'GET', '/v1/fix/bad?build=b1', undefined, { now: day(9) })).body.verdict, 'broken');
});

test('comments: need a report first, no links, no copies; spam costs trust', async () => {
  const db = memDb();
  const c = await seedTrusted(db);
  const none = await call(db, 'POST', '/v1/comment', { fix_id: 'f1', build: 'b1', text: 'Worked well on my machine, no stutter.' }, { c });
  assert.equal(none.status, 403);
  await call(db, 'POST', '/v1/report', goodReport(), { c });
  const ok = await call(db, 'POST', '/v1/comment', { fix_id: 'f1', build: 'b1', text: 'Worked well on my machine, no stutter.' }, { c });
  assert.equal(ok.status, 200);
  const link = await call(db, 'POST', '/v1/comment', { fix_id: 'f1', build: 'b1', text: 'Get it free at www.example.com now please' }, { c });
  assert.equal(link.status, 400);
  const copy = await call(db, 'POST', '/v1/comment', { fix_id: 'f1', build: 'b1', text: 'worked well on my machine no stutter!!' }, { c });
  assert.equal(copy.status, 400, 'a re-typed copy counts as a copy');
  const row = await db.first<{ spam_flags: number }>('SELECT spam_flags FROM installs WHERE id = ?', c.pub);
  assert.equal(row?.spam_flags, 2);
  await call(db, 'POST', '/v1/comment', { fix_id: 'f1', build: 'b1', text: 'Visit http://spam.example now for more' }, { c });
  const after = await call(db, 'POST', '/v1/report', goodReport({ fix_id: 'f2' }), { c });
  assert.ok(after.body.weight <= 0.05, 'three spam flags drop the weight to the floor');
  assert.equal((await call(db, 'POST', '/v1/comment', { fix_id: 'f1', build: 'b1', text: 'short' }, { c })).status, 400);
});

test('only established installs can mark comments helpful, and not their own', async () => {
  const db = memDb();
  const author = await seedTrusted(db);
  await call(db, 'POST', '/v1/report', goodReport(), { c: author });
  await call(db, 'POST', '/v1/comment', { fix_id: 'f1', build: 'b1', text: 'Needed to restart the launcher once, then fine.' }, { c: author });
  const id = (await db.first<{ id: number }>('SELECT id FROM comments'))!.id;
  const newbie = await register(db);
  assert.equal((await call(db, 'POST', '/v1/comment/vote', { comment_id: id }, { c: newbie })).status, 403);
  assert.equal((await call(db, 'POST', '/v1/comment/vote', { comment_id: id }, { c: author })).status, 403, 'own comment');
  const vet = await seedTrusted(db);
  assert.equal((await call(db, 'POST', '/v1/comment/vote', { comment_id: id }, { c: vet })).status, 200);
  await call(db, 'POST', '/v1/comment/vote', { comment_id: id }, { c: vet });
  const list = await call(db, 'GET', '/v1/comments?fix_id=f1', undefined, {});
  assert.equal(list.body.comments[0].helpful, 1, 'the same voter counts once');
});

test('nightly accuracy: reports that match a settled verdict build trust, others lose it', async () => {
  const db = memDb();
  const losers: string[] = [];
  for (let i = 0; i < 12; i++) {
    const c = await seedTrusted(db);
    await call(db, 'POST', '/v1/report', goodReport({ hw_group: i % 2 ? 'amd-win10' : 'nvidia-win11' }), { c, now: day(i % 8), ip: `7.7.7.${i}` });
  }
  const liar = await seedTrusted(db);
  await call(db, 'POST', '/v1/report', goodReport({ outcome: 'no_effect' }), { c: liar, now: day(3), ip: '8.8.8.8' });
  assert.equal((await call(db, 'GET', '/v1/fix/f1?build=b1', undefined, { now: day(9) })).body.verdict, 'verified');
  await recomputeAccuracy(db, day(9));
  const a = await db.first<{ agreed: number; disagreed: number }>('SELECT agreed, disagreed FROM installs WHERE id = ?', liar.pub);
  assert.deepEqual([a?.agreed, a?.disagreed], [0, 1]);
  const total = await db.first<{ n: number }>('SELECT SUM(agreed) AS n FROM installs');
  assert.equal(total?.n, 12);
  await recomputeAccuracy(db, day(9));
  assert.equal((await db.first<{ n: number }>('SELECT SUM(agreed) AS n FROM installs'))?.n, 12, 'running it again changes nothing');
  void losers;
});
