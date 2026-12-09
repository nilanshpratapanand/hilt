// Run once on your own PC. The private key goes into a Worker secret and nowhere else.
const k = await crypto.subtle.generateKey({ name: 'Ed25519' }, true, ['sign', 'verify']);
const priv = Buffer.from(await crypto.subtle.exportKey('pkcs8', k.privateKey)).toString('base64');
const pub = Buffer.from(await crypto.subtle.exportKey('raw', k.publicKey)).toString('hex');
console.log(`SIGNING_KEY (wrangler secret):\n${priv}\n\nHILT_LICENSE_PUBKEY (set when building the app):\n${pub}`);
