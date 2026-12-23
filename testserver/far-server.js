// The local test server as if it stood far away, for the benchmark: over https with HTTP/2, as behind a normal web server, and with the way there and
// back in every step, also in opening a connection (one round trip for TCP, then TLS's own). It passes everything on unchanged and writes down what came.
// Each one has its own certificate and its own made-up address, because the server's limit counts per address.
const http = require('http'), http2 = require('http2'), net = require('net'), fs = require('fs'), os = require('os'), path = require('path'), crypto = require('crypto'), { execFileSync } = require('child_process');
/** A certificate for localhost, valid for a day and trusted by nobody. The apps under test are told about it when they start. */
const certificate = () => {
  const d = fs.mkdtempSync(path.join(os.tmpdir(), 'rocketoxide-bench-cert-')), [key, cert] = ['key.pem', 'cert.pem'].map(f => path.join(d, f)), openssl = ['openssl', 'C:/Program Files/Git/mingw64/bin/openssl.exe'].find(o => { try { execFileSync(o, ['version'], { stdio: 'ignore' }); return true; } catch { return false; } });
  execFileSync(openssl, ['req', '-x509', '-newkey', 'ec', '-pkeyopt', 'ec_paramgen_curve:prime256v1', '-nodes', '-days', '1', '-keyout', key, '-out', cert, '-subj', '/CN=localhost', '-addext', 'subjectAltName=DNS:localhost', '-addext', 'basicConstraints=critical,CA:TRUE'], { stdio: 'ignore', env: { ...process.env, MSYS_NO_PATHCONV: '1', MSYS2_ARG_CONV_EXCL: '*' } });
  const out = { file: cert, folder: d, key: fs.readFileSync(key), cert: fs.readFileSync(cert) }; out.pin = crypto.createHash('sha256').update(new crypto.X509Certificate(out.cert).publicKey.export({ type: 'spki', format: 'der' })).digest('base64'); return out;
};
module.exports = async ({ port, roundTrip = 135 }) => {
  const c = certificate(), oneWay = roundTrip / 2, address = `10.${Math.random() * 250 | 0}.${Math.random() * 250 | 0}.${port % 250}`, sockets = new Set(), p = { log: [], refused: 0, site: `https://localhost:${port}`, certificate: c.file, pin: c.pin, cut: false };
  // What it says: every request with when it came, how long the server itself took, and the answer.
  const near = http2.createSecureServer({ key: c.key, cert: c.cert, allowHTTP1: true }, (q, a) => {
    const entry = { t: performance.now(), path: q.url.split('?')[0].replace('/api/v1/', ''), protocol: q.httpVersion }; p.log.push(entry);
    const headers = Object.fromEntries(Object.entries(q.headers).filter(([k]) => k[0] !== ':')); headers.host = q.headers[':authority'] ?? q.headers.host; headers['x-real-ip'] = address; headers['x-forwarded-proto'] = 'https';
    const r = http.request({ host: '127.0.0.1', port: 3000, path: q.url, method: q.method, headers }, s => {
      entry.status = s.statusCode; entry.server = performance.now() - entry.t; entry.bytes = 0; if (s.statusCode === 429) p.refused++; s.on('data', d => entry.bytes += d.length);
      a.writeHead(s.statusCode, Object.fromEntries(Object.entries(s.headers).filter(([k]) => q.httpVersion !== '2.0' || !['connection', 'keep-alive', 'transfer-encoding', 'upgrade'].includes(k)))); s.pipe(a);
    });
    r.on('error', () => a.stream?.destroy?.() ?? a.destroy()); a.on('close', () => r.destroy()); q.pipe(r);
  });
  near.on('upgrade', (q, socket, head) => {
    const entry = { t: performance.now(), path: 'websocket', bytes: 0 }; p.log.push(entry); const s = net.connect(3000, '127.0.0.1', () => { s.write(`GET ${q.url} HTTP/1.1\r\n` + q.rawHeaders.reduce((o, h, i, l) => i % 2 || h.toLowerCase() === 'sec-websocket-extensions' ? o : `${o}${h}: ${l[i + 1]}\r\n`, '') + `x-real-ip: ${address}\r\n\r\n`); if (head.length) s.write(head); });
    s.on('data', d => { entry.bytes += d.length; if (d.includes('too-many-requests')) p.refused++; }); s.pipe(socket); socket.pipe(s); for (const [x, y] of [[s, socket], [socket, s]]) { x.on('close', () => y.destroy()); x.on('error', () => y.destroy()); }
  });
  near.on('error', () => {}); near.on('sessionError', () => {}); near.on('tlsClientError', () => p.untrusted = (p.untrusted ?? 0) + 1); await new Promise(r => near.listen(0, '127.0.0.1', r));
  // The distance: what goes in comes out later, in the same order. The first piece also waits for the round trip that opens the connection.
  const far = net.createServer({ noDelay: true }, x => {
    if (p.cut) return x.destroy(); sockets.add(x); const begun = performance.now(), y = net.connect({ port: near.address().port, host: '127.0.0.1', noDelay: true }); x.on('close', () => sockets.delete(x));
    const pass = (from, to, first) => { const line = []; let busy = false; const run = () => { while (line.length && line[0].at <= performance.now()) { const { d } = line.shift(); if (d) to.writable && to.write(d); else to.end(); } if (line.length) { const left = line[0].at - performance.now(); left > 16 ? setTimeout(run, left - 16) : setImmediate(run); } else busy = false; }; const add = d => { line.push({ d, at: Math.max(performance.now() + oneWay, first) }); if (!busy) { busy = true; run(); } }; from.on('data', add); from.on('end', () => add(null)); from.on('error', () => to.destroy()); };
    pass(x, y, begun + 3 * oneWay); pass(y, x, 0);
  });
  await new Promise(r => far.listen(port, '127.0.0.1', r)); p.drop = off => { p.cut = off; if (off) sockets.forEach(s => s.destroy()); };
  p.close = () => { sockets.forEach(s => s.destroy()); far.close(); near.close(); fs.rmSync(c.folder, { recursive: true, force: true }); }; return p;
};
