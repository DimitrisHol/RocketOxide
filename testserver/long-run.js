// Leaves the real window open for hours against the LOCAL test server, with messages arriving, chats being opened and
// the connection dropping now and then, and writes down memory use. For finding slow leaks and lost messages.
// Usage: node long-run.js <exe built with --features driver> <folder made by the "fill" example> <hours> <report file>
const fs = require('fs'), os = require('os'), path = require('path'), { execFileSync } = require('child_process'), { DatabaseSync } = require('node:sqlite');
const { open, env, sleep } = require('./window.js'), proxy = require('./fault-proxy.js'), [, , exe, filled, hours, report] = process.argv;
const say = s => fs.appendFileSync(report, `${new Date().toTimeString().slice(0, 8)}  ${s}\n`), MINUTE = 60_000;
(async () => {
  const p = await proxy({ port: 3218 }), data = fs.mkdtempSync(path.join(os.tmpdir(), 'rocketoxide-long-')); fs.cpSync(filled, data, { recursive: true });
  const db = new DatabaseSync(path.join(data, 'chat.sqlite')); db.exec("UPDATE meta SET value = 'http://127.0.0.1:3218' WHERE key = 'server'"); db.close();
  const { data: b } = await (await fetch('http://127.0.0.1:3000/api/v1/login', { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ user: 'casey.brook', password: env.BOT_PASS }) })).json();
  // A group nobody else is in, or these messages would pop up for everyone who has the app open.
  const as = { 'Content-Type': 'application/json', 'X-Auth-Token': b.authToken, 'X-User-Id': b.userId }, post = async (ep, body) => (await fetch('http://127.0.0.1:3000/api/v1/' + ep, { method: 'POST', headers: as, body: JSON.stringify(body) })).json();
  const { group } = await post('groups.create', { name: 'long-run-' + Date.now(), members: [env.TESTER_USERNAME] });
  const w = open(exe, { data }), sent = [], start = Date.now(), end = start + hours * 3600_000; let minute = 0, failed = 0;
  const stored = () => { const d = new DatabaseSync(path.join(data, 'chat.sqlite'), { readOnly: true }); try { const q = d.prepare('SELECT 1 x FROM message WHERE id = ?'); return sent.filter(s => Date.now() - s.t > 2 * MINUTE && !q.get(s.id)).length; } finally { d.close(); } };
  await sleep(1500); await w.login('http://127.0.0.1:3218'); say(`logged in: ${await w.until('id:chat-general-chat-team', 15_000) !== null}`);
  while (Date.now() < end) {
    const next = start + ++minute * MINUTE;
    try {
      for (let i = 0; i < 3; i++) { const r = await post('chat.postMessage', { roomId: group._id, text: `long run ${minute}.${i}` }); if (r.message) sent.push({ id: r.message._id, t: Date.now() }); await w.do('key alt-down'); await sleep(500); }
      if (minute % 20 === 0) { p.set('down'); await sleep(20_000); p.set('ok'); }
      if (minute % 10 === 0 || minute === 1) {
        const [mb, cpu] = execFileSync('powershell', ['-NoProfile', '-Command', `$p = Get-Process -Id ${w.app.pid}; '{0:N0} {1:N1}' -f ($p.PrivateMemorySize64/1MB), $p.CPU`]).toString().trim().split(' '), opens = w.timings().filter(t => t.what === 'open-chat').slice(-30).map(t => t.work).sort((x, y) => x - y);
        const window = p.log.filter(e => e.path !== 'websocket' && e.path !== 'refused' && e.t > Date.now() - 10 * MINUTE).length, many = p.log.filter(e => e.status === 429).length;
        say(`after ${minute} min: ${mb} MB, ${cpu} s of CPU, ${sent.length} messages sent and ${stored()} missing, opening a chat ${opens[opens.length >> 1]} ms, ${window} requests in 10 min, ${many} refused`);
      }
    } catch (e) { say('PROBLEM ' + e.message); if (++failed > 5 || w.app.exitCode !== null) break; }
    await sleep(Math.max(0, next - Date.now()));
  }
  say(`done after ${((Date.now() - start) / 3600_000).toFixed(1)} h, ${failed} problems, ${stored()} of ${sent.length} messages missing`); await w.close(); p.close(); await post('groups.delete', { roomId: group._id }); process.exit(0);
})();
