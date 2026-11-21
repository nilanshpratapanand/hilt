// Dev helper: talk to Hilt's WebView2 through the DevTools protocol.
// Start Hilt with WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9222
// Usage:
//   node tools/cdp.mjs shot out.png [width height]
//   node tools/cdp.mjs eval "<js expression>"
import { writeFileSync } from 'node:fs';

const [cmd, arg, w, h] = process.argv.slice(2);
const targets = await (await fetch('http://127.0.0.1:9222/json')).json();
const page = targets.find((t) => t.type === 'page');
if (!page) throw new Error('No page target. Is Hilt running with the debug port?');
const ws = new WebSocket(page.webSocketDebuggerUrl);
await new Promise((r, j) => { ws.onopen = r; ws.onerror = j; });
let id = 0;
const pending = new Map();
ws.onmessage = (m) => {
  const msg = JSON.parse(m.data);
  if (msg.id && pending.has(msg.id)) { pending.get(msg.id)(msg); pending.delete(msg.id); }
};
const send = (method, params = {}) =>
  new Promise((r) => { const i = ++id; pending.set(i, r); ws.send(JSON.stringify({ id: i, method, params })); });

if (cmd === 'shot') {
  if (w && h) await send('Emulation.setDeviceMetricsOverride', { width: +w, height: +h, deviceScaleFactor: 1, mobile: false });
  const res = await send('Page.captureScreenshot', { format: 'png' });
  writeFileSync(arg, Buffer.from(res.result.data, 'base64'));
  if (w && h) await send('Emulation.clearDeviceMetricsOverride');
  console.log('saved', arg);
} else if (cmd === 'eval') {
  const res = await send('Runtime.evaluate', { expression: arg, awaitPromise: true, returnByValue: true });
  console.log(JSON.stringify(res.result?.result?.value ?? res.result, null, 1));
}
ws.close();
