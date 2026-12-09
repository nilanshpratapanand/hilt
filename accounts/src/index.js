// Hilt accounts: Google sign-in, Razorpay one-time 45-day Pro pass, signed licences.
const PRICE_PAISE = 6000;
const PASS = 45 * 86400;
const GRACE = 7 * 86400;
const LOGIN_TTL = 600;
const MAX_DEVICES = 2;

const enc = new TextEncoder();
const hex = (b) => [...new Uint8Array(b)].map((x) => x.toString(16).padStart(2, '0')).join('');
const random = (n = 32) => hex(crypto.getRandomValues(new Uint8Array(n)));
export const sha256 = async (s) => hex(await crypto.subtle.digest('SHA-256', enc.encode(s)));
const now = () => Math.floor(Date.now() / 1000);
const json = (o, status = 200) => Response.json(o, { status, headers: { 'cache-control': 'no-store' } });
const esc = (s) => String(s).replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`);
const page = (body, status = 200) => new Response(
  `<!doctype html><meta charset="utf-8"><meta name="viewport" content="width=device-width"><title>Hilt</title><body style="font:16px system-ui;background:#0e0f11;color:#eee;max-width:26rem;margin:4rem auto;padding:0 1rem">${body}`,
  { status, headers: { 'content-type': 'text/html;charset=utf-8', 'cache-control': 'no-store', 'referrer-policy': 'no-referrer', 'x-frame-options': 'DENY' } });

export async function hmac(secret, data) {
  const key = await crypto.subtle.importKey('raw', enc.encode(secret), { name: 'HMAC', hash: 'SHA-256' }, false, ['sign']);
  return hex(await crypto.subtle.sign('HMAC', key, enc.encode(data)));
}
function same(a, b) {
  if (a.length !== b.length) return false;
  let d = 0;
  for (let i = 0; i < a.length; i++) d |= a.charCodeAt(i) ^ b.charCodeAt(i);
  return d === 0;
}

export async function proUntil(db, sub) {
  const { results } = await db.prepare('SELECT paid_at FROM orders WHERE sub=? AND paid_at IS NOT NULL AND refunded=0 ORDER BY paid_at').bind(sub).all();
  return results.reduce((until, r) => Math.max(until, r.paid_at) + PASS, 0);
}

async function licence(env, sub, device) {
  const { email } = await env.DB.prepare('SELECT email FROM users WHERE sub=?').bind(sub).first();
  const t = now();
  const body = enc.encode(JSON.stringify({ email, device, pro_until: await proUntil(env.DB, sub), issued: t, expires: t + GRACE }));
  const der = Uint8Array.from(atob(env.SIGNING_KEY), (c) => c.charCodeAt(0));
  const key = await crypto.subtle.importKey('pkcs8', der, { name: 'Ed25519' }, false, ['sign']);
  return `${hex(body)}.${hex(await crypto.subtle.sign('Ed25519', key, body))}`;
}

const session = async (env, token) => token && env.DB.prepare('SELECT sub, device FROM sessions WHERE hash=?').bind(await sha256(String(token))).first();

const routes = {
  // The app starts a sign-in. It keeps the verifier; only its hash is sent.
  async 'POST /app/start'(req, env) {
    const { challenge, device } = await req.json();
    if (!/^[0-9a-f]{64}$/.test(challenge) || !/^[0-9a-f]{32}$/.test(device)) return json({ error: 'bad request' }, 400);
    await env.DB.prepare('DELETE FROM logins WHERE created<?').bind(now() - LOGIN_TTL).run();
    const id = random(16), code = random(3).toUpperCase();
    await env.DB.prepare('INSERT INTO logins (id,challenge,device,code,created) VALUES (?,?,?,?,?)').bind(id, challenge, device, code, now()).run();
    return json({ id, code, url: `${env.BASE_URL}/signin?id=${id}` });
  },
  // Typing the code shown in the app stops someone else's sign-in link from capturing an account.
  async 'GET /signin'(req, env, url) {
    return page(`<h2>Sign in to Hilt</h2><p>Enter the code shown in the Hilt app. If you did not start this in Hilt, close this page.</p><form method="post" action="/signin"><input type="hidden" name="id" value="${esc(url.searchParams.get('id') ?? '')}"><input name="code" required autocomplete="off" maxlength="6"> <button>Continue with Google</button></form>`);
  },
  async 'POST /signin'(req, env) {
    const f = await req.formData();
    const id = String(f.get('id'));
    await env.DB.prepare('UPDATE logins SET tries=tries+1 WHERE id=?').bind(id).run();
    const l = await env.DB.prepare('SELECT * FROM logins WHERE id=?').bind(id).first();
    if (!l || l.created < now() - LOGIN_TTL || l.tries > 5) return page('<p>This sign-in expired. Start again from Hilt.</p>', 400);
    if (String(f.get('code')).trim().toUpperCase() !== l.code) return page('<p>Wrong code. Go back and try again.</p>', 400);
    const state = random();
    await env.DB.prepare('UPDATE logins SET state=? WHERE id=?').bind(state, id).run();
    const g = new URL('https://accounts.google.com/o/oauth2/v2/auth');
    g.search = new URLSearchParams({ client_id: env.GOOGLE_CLIENT_ID, redirect_uri: `${env.BASE_URL}/auth/callback`, response_type: 'code', scope: 'openid email', state, prompt: 'select_account' });
    return new Response(null, { status: 303, headers: { location: g.href, 'set-cookie': `s=${state}; Path=/auth; HttpOnly; Secure; SameSite=Lax; Max-Age=${LOGIN_TTL}` } });
  },
  async 'GET /auth/callback'(req, env, url) {
    const state = url.searchParams.get('state') ?? '', code = url.searchParams.get('code');
    const cookie = /(?:^|; )s=([0-9a-f]+)/.exec(req.headers.get('cookie') ?? '')?.[1];
    const l = state && cookie === state && await env.DB.prepare('SELECT id FROM logins WHERE state=? AND created>=?').bind(state, now() - LOGIN_TTL).first();
    if (!l || !code) return page('<p>Sign-in failed. Start again from Hilt.</p>', 400);
    // The ID token comes straight from Google over TLS in exchange for our secret, so its claims are checked, not its signature.
    const r = await fetch('https://oauth2.googleapis.com/token', { method: 'POST', body: new URLSearchParams({ code, client_id: env.GOOGLE_CLIENT_ID, client_secret: env.GOOGLE_CLIENT_SECRET, redirect_uri: `${env.BASE_URL}/auth/callback`, grant_type: 'authorization_code' }) });
    if (!r.ok) return page('<p>Google did not accept the sign-in.</p>', 400);
    const part = (await r.json()).id_token.split('.')[1].replace(/-/g, '+').replace(/_/g, '/');
    const c = JSON.parse(new TextDecoder().decode(Uint8Array.from(atob(part), (x) => x.charCodeAt(0))));
    if (c.aud !== env.GOOGLE_CLIENT_ID || !['https://accounts.google.com', 'accounts.google.com'].includes(c.iss) || c.exp < now() || !c.email_verified) return page('<p>Google account could not be verified.</p>', 400);
    await env.DB.prepare('INSERT INTO users (sub,email) VALUES (?,?) ON CONFLICT(sub) DO UPDATE SET email=excluded.email').bind(c.sub, c.email).run();
    await env.DB.prepare('UPDATE logins SET sub=?, state=NULL WHERE id=?').bind(c.sub, l.id).run();
    return page('<h2>Signed in</h2><p>You can close this tab and return to Hilt.</p>');
  },
  async 'POST /app/poll'(req, env) {
    const { id, verifier } = await req.json();
    const l = await env.DB.prepare('SELECT * FROM logins WHERE id=? AND created>=?').bind(String(id), now() - LOGIN_TTL).first();
    if (!l || l.challenge !== await sha256(String(verifier))) return json({ error: 'sign-in expired' }, 400);
    if (!l.sub) return json({ pending: true });
    const used = await env.DB.prepare('SELECT COUNT(*) n FROM sessions WHERE sub=? AND device<>?').bind(l.sub, l.device).first();
    if (used.n >= MAX_DEVICES) return json({ error: 'This account is already on 2 PCs. Sign out on one first.' }, 403);
    const token = random();
    await env.DB.prepare('DELETE FROM logins WHERE id=?').bind(l.id).run();
    await env.DB.prepare('DELETE FROM sessions WHERE sub=? AND device=?').bind(l.sub, l.device).run();
    await env.DB.prepare('INSERT INTO sessions (hash,sub,device,created) VALUES (?,?,?,?)').bind(await sha256(token), l.sub, l.device, now()).run();
    return json({ session: token, licence: await licence(env, l.sub, l.device) });
  },
  async 'POST /app/refresh'(req, env) {
    const s = await session(env, (await req.json()).session);
    return s ? json({ licence: await licence(env, s.sub, s.device) }) : json({ error: 'signed out' }, 401);
  },
  async 'POST /app/signout'(req, env) {
    await env.DB.prepare('DELETE FROM sessions WHERE hash=?').bind(await sha256(String((await req.json()).session))).run();
    return json({ ok: true });
  },
  async 'POST /app/buy'(req, env) {
    const s = await session(env, (await req.json()).session);
    if (!s) return json({ error: 'signed out' }, 401);
    const t = random();
    await env.DB.prepare('INSERT INTO tickets (hash,sub,created) VALUES (?,?,?)').bind(await sha256(t), s.sub, now()).run();
    return json({ url: `${env.BASE_URL}/pay?t=${t}` });
  },
  async 'GET /pay'(req, env, url) {
    const hash = await sha256(url.searchParams.get('t') ?? '');
    const t = await env.DB.prepare('SELECT sub FROM tickets WHERE hash=? AND created>=?').bind(hash, now() - LOGIN_TTL).first();
    if (!t) return page('<p>This payment link expired. Press Buy in Hilt again.</p>', 400);
    // One link, one order.
    await env.DB.prepare('DELETE FROM tickets WHERE hash=?').bind(hash).run();
    const r = await fetch('https://api.razorpay.com/v1/orders', { method: 'POST', headers: { authorization: `Basic ${btoa(`${env.RAZORPAY_KEY_ID}:${env.RAZORPAY_KEY_SECRET}`)}`, 'content-type': 'application/json' }, body: JSON.stringify({ amount: PRICE_PAISE, currency: 'INR' }) });
    if (!r.ok) return page('<p>Payment is unavailable right now.</p>', 502);
    const order = await r.json();
    await env.DB.prepare('INSERT INTO orders (id,sub) VALUES (?,?)').bind(order.id, t.sub).run();
    const opts = JSON.stringify({ key: env.RAZORPAY_KEY_ID, order_id: order.id, name: 'Hilt Pro', description: '45 days' }).replace(/</g, '\\u003c');
    return page(`<h2>Hilt Pro: ₹60 for 45 days</h2><p>One-time payment. It does not renew.</p><button id="b">Pay</button><p id="m"></p><script src="https://checkout.razorpay.com/v1/checkout.js"></script><script>const o=${opts};o.handler=()=>{document.getElementById('m').textContent='Payment received. In Hilt, press Refresh.'};document.getElementById('b').onclick=()=>new Razorpay(o).open()</script>`);
  },
  // Only this signed server-to-server call grants or removes Pro.
  async 'POST /webhook'(req, env) {
    const raw = await req.text();
    if (!same(await hmac(env.RAZORPAY_WEBHOOK_SECRET, raw), req.headers.get('x-razorpay-signature') ?? '')) return json({ error: 'bad signature' }, 401);
    const e = JSON.parse(raw);
    if (e.event === 'order.paid') {
      const o = e.payload.order.entity, p = e.payload.payment.entity;
      if (o.amount_paid >= PRICE_PAISE && o.currency === 'INR') await env.DB.prepare('UPDATE orders SET paid_at=?, payment_id=? WHERE id=? AND paid_at IS NULL').bind(now(), p.id, o.id).run();
    } else if (e.event === 'refund.processed') {
      await env.DB.prepare('UPDATE orders SET refunded=1 WHERE payment_id=?').bind(e.payload.refund.entity.payment_id).run();
    }
    return json({ ok: true });
  },
};

export default {
  async fetch(req, env) {
    const url = new URL(req.url);
    const route = routes[`${req.method} ${url.pathname}`];
    if (!route) return json({ error: 'not found' }, 404);
    try {
      return await route(req, env, url);
    } catch (e) {
      console.error(e);
      return json({ error: 'request failed' }, 400);
    }
  },
};
