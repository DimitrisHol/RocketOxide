// Sits between the app and the local test server. Adds the 135 ms round trip and can misbehave on command.
// It counts every request, so tests can check from the server's side what the app really sent.
// p.throttle (bytes a second) takes in a file being sent slowly, and p.cut drops the connection after that many bytes of it.
// p.dropLive() cuts only the live connection, and requests under p.hold are never answered.
// p.made may answer a request itself, without the server, with [status, JSON, milliseconds until then].
// p.shape may answer for a file in its own way (slowly, cut off, redirected) and then returns true.
// Each proxy gets a made-up address, as if its app ran on a PC of its own, because the server's limit counts per address.
const http = require('http'), net = require('net');
module.exports = ({ port, oneWay = 67 }) => {
  const sockets = new Set(), live = new Set(), p = { mode: 'ok', log: [], started: Date.now() }, address = `10.${Math.random() * 250 | 0}.${Math.random() * 250 | 0}.${port % 250}`;
  const later = f => setTimeout(f, oneWay);
  const server = http.createServer((q, a) => {
    const body = [], entry = { t: Date.now(), path: q.url.split('?')[0].replace('/api/v1/', ''), url: q.url, mode: p.mode };
    p.log.push(entry); const sending = q.url.startsWith('/api/v1/rooms.media/'); entry.length = +q.headers['content-length']; entry.got = 0;
    q.on('data', d => {
      body.push(d); entry.got += d.length;
      if (sending && p.cut && entry.got > p.cut) return q.socket.destroy();
      if (sending && p.throttle) { q.pause(); setTimeout(() => q.resume(), d.length / p.throttle * 1000); }
    }); a.on('close', () => entry.done = Date.now()); // open until then, for counting how many at once
    q.on('end', () => {
      if (entry.path.endsWith('/loadHistory')) entry.asked = String(Buffer.concat(body)); // which chat
      const answer = (code, json, headers = {}) => later(() => { entry.status = code; a.writeHead(code, { 'content-type': 'application/json', ...headers }); a.end(JSON.stringify(json)); });
      if (entry.mode === 'error') return answer(503, { success: false, error: 'made-up trouble' });
      if (entry.mode === 'limit') return answer(429, { success: false, error: 'Error, too many requests. [error-too-many-requests]' }, { 'x-ratelimit-reset': String(Date.now() + 10_000) });
      if (entry.mode === 'hang' || p.hold && q.url.startsWith(p.hold)) return;
      const made = p.made?.(q, Buffer.concat(body));
      if (made) return setTimeout(() => answer(made[0], made[1]), made[2] ?? 0);
      later(() => {
        const r = http.request({ host: '127.0.0.1', port: 3000, path: q.url, method: q.method, headers: { ...q.headers, 'x-real-ip': address }, agent: false }, s => { const out = []; s.on('data', d => out.push(d)); s.on('end', () => later(() => { if (p.shape && q.url.startsWith('/file-upload/') && p.shape({ path: q.url, status: s.statusCode, headers: s.headers, body: Buffer.concat(out), a, entry })) return; entry.status = s.statusCode; a.writeHead(s.statusCode, s.headers); a.end(Buffer.concat(out)); })); });
        r.on('error', () => a.destroy()); r.end(Buffer.concat(body));
      });
    });
  });
  server.on('upgrade', (q, c, head) => {
    p.log.push({ t: Date.now(), path: 'websocket' }); live.add(c); c.on('close', () => live.delete(c)); c.on('end', () => c.end()); // Node would keep its half open
    const s = net.connect(3000, '127.0.0.1', () => { s.write(`GET ${q.url} HTTP/1.1\r\n` + q.rawHeaders.reduce((o, h, i) => o + h + (i % 2 ? '\r\n' : ': '), '') + '\r\n'); if (head.length) s.write(head); });
    const pipe = (x, y) => { x.on('data', d => later(() => y.writable && y.write(d))); x.on('close', () => y.destroy()); x.on('error', () => y.destroy()); };
    pipe(c, s); pipe(s, c);
  });
  // "down": every connection is cut at once, as when the server or the network is gone.
  server.on('connection', c => { if (p.mode === 'down') { p.log.push({ t: Date.now(), path: 'refused' }); return c.destroy(); } sockets.add(c); c.on('close', () => sockets.delete(c)); });
  p.connected = () => live.size;
  p.dropLive = () => live.forEach(c => c.destroy());
  p.set = m => { p.mode = m; if (m === 'down') sockets.forEach(c => c.destroy()); };
  p.count = (since = 0, f = () => true) => p.log.filter(e => e.t >= since && f(e)).length;
  p.close = () => { sockets.forEach(c => c.destroy()); server.close(); };
  return new Promise(r => server.listen(port, '127.0.0.1', () => r(p)));
};
