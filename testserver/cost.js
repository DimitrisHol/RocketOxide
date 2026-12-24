// What the app's work costs in processor time, one kind of action after the other. Needs the LOCAL test server.
// Mouse and keys go in as Windows would send them (RO_EVENTS), 60 times a second. The driver only finds things and opens the first chat,
// because its commands draw the whole window every time.
// Usage: node cost.js <exe built with --features driver> <folder made by the "fill" example> [port]
const fs = require('fs'), os = require('os'), path = require('path'), { spawn } = require('child_process'), { DatabaseSync } = require('node:sqlite');
const { open, sleep } = require('./window.js'), proxy = require('./fault-proxy.js'), [, , exe, filled, port = 3270] = process.argv;
// One PowerShell stays open and answers with the processor time and the memory of one process.
const meter = pid => {
  const ps = spawn('powershell', ['-NoProfile', '-Command', `$p = Get-Process -Id ${pid}; while ($l = [Console]::In.ReadLine()) { $p.Refresh(); [Console]::Out.WriteLine(('{0} {1} {2}' -f $p.TotalProcessorTime.TotalMilliseconds, $p.WorkingSet64, $p.PrivateMemorySize64)); }`]), waiting = []; let rest = '';
  ps.stdout.on('data', d => { rest += d; const l = rest.split('\n'); rest = l.pop(); l.forEach(x => waiting.shift()?.(x.trim().replaceAll(',', '.').split(' ').map(Number))); });
  return { now: () => new Promise(r => { waiting.push(r); ps.stdin.write('x\n'); }), end: () => ps.stdin.end() };
};
(async () => {
  const data = fs.mkdtempSync(path.join(os.tmpdir(), 'rocketoxide-cost-')); fs.cpSync(filled, data, { recursive: true }); const db = new DatabaseSync(path.join(data, 'chat.sqlite')); db.exec(`UPDATE meta SET value = 'http://127.0.0.1:${port}' WHERE key = 'server'`); db.close();
  const p = await proxy({ port: +port }), front = path.join(data, 'front'); fs.writeFileSync(front, ''); const w = open(exe, { data, size: '1300x820', extra: { RO_ACTIVE: front, RO_EVENTS: +port + 100 } }), m = meter(w.app.pid), rows = [];
  const cost = async (what, times, f) => { await sleep(700); const [a] = await m.now(), t = Date.now(); await f(); await sleep(150); const [b, set] = await m.now(), ms = Date.now() - t; rows.push({ what, times, 'processor ms': Math.round(b - a), 'each ms': +((b - a) / times).toFixed(2), 'of one core': ((b - a) / ms * 100).toFixed(1) + ' %', 'memory MB': Math.round(set / 1048576) }); };
  let input; const repeat = (n, line, pause = 16) => async () => { for (let i = 0; i < n; i++) { const t = performance.now(); input.write(line(i) + '\n'); while (performance.now() - t < pause) await new Promise(r => setImmediate(r)); } };
  try {
    await sleep(1000); await w.login(`http://127.0.0.1:${port}`); await w.until('id:chat-general-chat-team', 15_000); for (let i = 0; i < 120 && p.log.filter(e => e.t > Date.now() - 4000).length; i++) await sleep(500);
    input = require('net').connect(+port + 100, '127.0.0.1'); await new Promise((r, no) => input.on('connect', r).on('error', no)); input.setNoDelay(true);
    await cost('nothing, home page (second)', 5, () => sleep(5000));
    await w.do('click id:chat-general-chat-team', 'wait 500'); await cost('nothing, cursor in the message box (second)', 5, () => sleep(5000));
    const words = 'some words to be written '.repeat(6).slice(0, 120); await cost('a letter', 120, repeat(120, i => 'key ' + (words[i] === ' ' ? 'space' : words[i]), 40)); await w.do('key ctrl-a', 'key backspace');
    await cost('moving the mouse over messages', 300, repeat(300, i => `move ${500 + i} ${150 + (i * 7) % 550}`)); await cost('moving the mouse over the chats', 300, repeat(300, i => `move ${40 + i % 100} ${100 + (i * 7) % 600}`));
    await cost('scrolling the messages', 300, repeat(300, () => 'wheel 700 400 -60')); await cost('scrolling the chats', 300, repeat(300, i => `wheel 150 400 ${i % 100 < 50 ? 30 : -30}`));
    const chats = (await w.do('find role:Button')).elements.filter(e => JSON.stringify(e.path).includes('chat-') && e.bounds.x < 20 && e.bounds.y > 100 && e.bounds.y < 600).map(e => e.bounds.y + 10); await cost('opening a chat', 60, repeat(60, i => `click 120 ${chats[i % chats.length]}`, 100));
  } finally { console.table(rows); await w.close(); m.end(); p.close(); }
})().catch(e => { console.error(e.message); process.exit(1); });
