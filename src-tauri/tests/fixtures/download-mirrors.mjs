// A broken mirror and a throttled, range-capable mirror of a deterministic test file.
import http from 'node:http';
const size = 12 * 1024 * 1024;
const chunk = Buffer.alloc(32768);
for (let i = 0; i < chunk.length; i++) chunk[i] = i % 256;
const counts = { failures: 0, ranges: 0 };
const dead = http.createServer((req, res) => {
  counts.failures++;
  res.writeHead(404).end();
});
const live = http.createServer((req, res) => {
  if (req.url === '/counts') return res.end(JSON.stringify(counts));
  const range = /^bytes=(\d+)-(\d*)$/.exec(req.headers.range ?? '');
  let offset = range ? Number(range[1]) : 0;
  const end = range?.[2] ? Number(range[2]) + 1 : size;
  if (offset >= size || end > size) return res.writeHead(416).end();
  const headers = { 'content-length': end - offset, 'accept-ranges': 'bytes', 'etag': '"fixture-v1"' };
  if (range) {
    headers['content-range'] = `bytes ${offset}-${end - 1}/${size}`;
    if (offset > 0) counts.ranges++;
  }
  res.writeHead(range ? 206 : 200, headers);
  const tick = setInterval(() => {
    const start = offset % chunk.length;
    const count = Math.min(chunk.length - start, end - offset);
    res.write(chunk.subarray(start, start + count));
    offset += count;
    if (offset === end) { clearInterval(tick); res.end(); }
  }, 24);
  res.on('close', () => clearInterval(tick));
});
for (const server of [dead, live]) await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
console.log(JSON.stringify([dead, live].map(s => `http://127.0.0.1:${s.address().port}`)));
process.stdin.resume();
process.stdin.on('end', () => process.exit());
