// Sits between the app and the local test server. Adds the 135 ms round trip and can misbehave on command.
// It counts every request, so tests can check from the server's side what the app really sent.
// p.shape may answer for a file in its own way (slowly, cut off, redirected) and then returns true.
// Each proxy gets a made-up address, as if its app ran on a PC of its own, because the server's limit counts per address.
const http = require('http'), net = require('net');
module.exports = ({ port, oneWay = 67 }) => {
  const sockets = new Set(), p = { mode: 'ok', log: [], started: Date.now() }, address = `10.${Math.random() * 250 | 0}.${Math.random() * 250 | 0}.${port % 250}`;
  const later = f => setTimeout(f, oneWay);
  const server = http.createServer((q, a) => {
    const body = [], entry = { t: Date.now(), path: q.url.split('?')[0].replace('/api/v1/', ''), mode: p.mode };
    p.log.push(entry); q.on('data', d => body.push(d)); a.on('close', () => entry.done = Date.now()); // open until then, for counting how many at once
    q.on('end', () => {
      const answer = (code, json, headers = {}) => later(() => { entry.status = code; a.writeHead(code, { 'content-type': 'application/json', ...headers }); a.end(JSON.stringify(json)); });
      if (entry.mode === 'error') return answer(503, { success: false, error: 'made-up trouble' });
      if (entry.mode === 'limit') return answer(429, { success: false, error: 'Error, too many requests. [error-too-many-requests]' }, { 'x-ratelimit-reset': String(Date.now() + 10_000) });
      if (entry.mode === 'hang') return;
      later(() => {
        const r = http.request({ host: '127.0.0.1', port: 3000, path: q.url, method: q.method, headers: { ...q.headers, 'x-real-ip': address }, agent: false }, s => { const out = []; s.on('data', d => out.push(d)); s.on('end', () => later(() => { if (p.shape && q.url.startsWith('/file-upload/') && p.shape({ path: q.url, status: s.statusCode, headers: s.headers, body: Buffer.concat(out), a, entry })) return; entry.status = s.statusCode; a.writeHead(s.statusCode, s.headers); a.end(Buffer.concat(out)); })); });
        r.on('error', () => a.destroy()); r.end(Buffer.concat(body));
      });
    });
  });
  server.on('upgrade', (q, c, head) => {
    p.log.push({ t: Date.now(), path: 'websocket' });
    const s = net.connect(3000, '127.0.0.1', () => { s.write(`GET ${q.url} HTTP/1.1\r\n` + q.rawHeaders.reduce((o, h, i) => o + h + (i % 2 ? '\r\n' : ': '), '') + '\r\n'); if (head.length) s.write(head); });
    const pipe = (x, y) => { x.on('data', d => later(() => y.writable && y.write(d))); x.on('close', () => y.destroy()); x.on('error', () => y.destroy()); };
    pipe(c, s); pipe(s, c);
  });
  // "down": every connection is cut at once, as when the server or the network is gone.
  server.on('connection', c => { if (p.mode === 'down') { p.log.push({ t: Date.now(), path: 'refused' }); return c.destroy(); } sockets.add(c); c.on('close', () => sockets.delete(c)); });
  p.set = m => { p.mode = m; if (m === 'down') sockets.forEach(c => c.destroy()); };
  p.count = (since = 0, f = () => true) => p.log.filter(e => e.t >= since && f(e)).length;
  p.close = () => { sockets.forEach(c => c.destroy()); server.close(); };
  return new Promise(r => server.listen(port, '127.0.0.1', () => r(p)));
};
