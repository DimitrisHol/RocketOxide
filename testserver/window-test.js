// Clicks and types through the real window against the LOCAL test server.
// Usage: node window-test.js <exe built with --features driver> <folder made by the "fill" example> <folder for screenshots>
const fs = require('fs'), os = require('os'), path = require('path'), { execFileSync } = require('child_process'), { DatabaseSync } = require('node:sqlite');
const { open, env, sleep } = require('./window.js'), proxy = require('./fault-proxy.js'), [, , exe, filled, shots] = process.argv, results = [];
const check = (what, ok, detail = '') => { results.push(!!ok); console.log(`${ok ? 'ok  ' : 'FAIL'} ${what}${detail !== '' ? `  (${detail})` : ''}`); };
const stats = l => { const s = [...l].sort((a, b) => a - b); return l.length ? `typical ${s[s.length >> 1].toFixed(1)} ms, slowest ${s.at(-1).toFixed(1)} ms, ${l.length} times` : 'never'; };
const api = async (a, ep, body) => (await fetch(`http://127.0.0.1:3000/api/v1/${ep}`, { method: 'POST', headers: { 'Content-Type': 'application/json', ...(a && { 'X-Auth-Token': a.t, 'X-User-Id': a.u }) }, body: JSON.stringify(body) })).json();
const count = d => { const db = new DatabaseSync(path.join(d, 'chat.sqlite'), { readOnly: true }); try { return db.prepare('SELECT count(*) n FROM message').get().n; } finally { db.close(); } };
const saved = () => execFileSync('cmdkey', ['/list']).toString().split('\n').filter(l => l.includes('RocketOxide')).length;
const copy = () => { const d = fs.mkdtempSync(path.join(os.tmpdir(), 'rocketoxide-window-')); fs.cpSync(filled, d, { recursive: true }); return d; };
const CHAT = '700 400';
const using = async () => {
  const p = await proxy({ port: 3216 }), w0 = copy(), shot = n => w.do(`screenshot ${path.join(shots, n).replaceAll('\\', '/')}.png`), server = 'http://localhost:3100';
  const db = new DatabaseSync(path.join(w0, 'chat.sqlite')); db.exec("UPDATE meta SET value = 'http://127.0.0.1:3216' WHERE key = 'server'"); db.close(); // the stored history belongs to this address
  const w = open(exe, { data: w0 });
  const { data: b } = await api(null, 'login', { user: 'alex.ashford', password: env.BOT_PASS }), bot = { t: b.authToken, u: b.userId };
  try {
    await sleep(1000); await w.login('http://127.0.0.1:3216'); const t = await w.until('id:chat-general-chat-team', 15_000); check('log in and see the chats', t !== null, `${t} ms`); await sleep(1500);
    await w.do('click id:chat-general-chat-team'); await sleep(300); for (let i = 0; i < 60; i++) await w.do('key alt-down', 'wait 60'); for (let i = 0; i < 30; i++) await w.do('key alt-up', 'wait 60');
    const opens = w.timings().filter(x => x.what === 'open-chat'); check('switching between stored chats takes under 30 ms of work', opens.length > 80 && opens.every(x => x.work < 30), stats(opens.map(x => x.work)));
    await w.do('click id:search', 'type general', 'wait 300', 'key enter', 'wait 400'); await api(bot, 'chat.postMessage', { channel: '#general-chat-team', text: `Live hello, Καλημέρα!\nSecond line with a long tail: ${'wrap this text please '.repeat(12)}` }); await sleep(900); await shot('chat');
    await w.do('key ctrl-k'); const k = w.timings().length; await w.do('type delay=90 printer screen sl', 'wait 400'); const s = w.timings().slice(k).filter(x => x.what === 'search'); check('search answers every letter with under 30 ms of work', s.length > 10 && s.every(x => x.work < 30), stats(s.map(x => x.work))); await shot('search');
    await w.do('key down', 'key down', 'key enter', 'wait 400'); check('a search result opens', w.timings().at(-1).what === 'open-result', `${w.timings().at(-1).work} ms`); await shot('result');
    await w.do('key escape', 'wait 200'); check('Esc returns to the chat list', !(await w.has('id:found-0')));
    await w.do('click id:search', 'type general-chat-team', 'wait 300', 'key enter', 'wait 400'); check('a chat opened from search is in view in the list', await w.has('id:chat-general-chat-team')); for (let i = 0; i < 60; i++) await w.do(`scroll ${CHAT} 0 2500`); await sleep(400); await shot('scrolled-back');
    await w.do('appearance dark', 'wait 300'); await shot('dark'); await w.do('appearance light');
    const theme = () => { try { return fs.readFileSync(path.join(w.data, 'settings.txt'), 'utf8').trim(); } catch { return ''; } };
    await w.do('key ctrl-t', 'wait 200', 'key down', 'wait 200', 'key escape', 'wait 200'); check('Ctrl+T lists the themes, and Esc keeps nothing', theme() === '' && !(await w.has('id:theme-windows')));
    await w.do('click id:theme', 'wait 200', 'type tokyo', 'wait 300'); await shot('themes'); await w.do('key enter', 'wait 300'); check('a theme can be filtered and kept', theme() === 'theme = tokyo-night', theme()); await shot('tokyo-night');
    await w.do('key ctrl-t', 'wait 200', 'type follow', 'wait 300', 'key enter', 'wait 200'); check('and "Follow Windows" can be chosen again', theme() === 'theme = windows', theme());
    p.set('down'); await sleep(1800); await shot('offline'); const o = w.timings().length; await w.do('key alt-down', 'wait 200', 'key alt-down', 'wait 200'); check('chats open while offline', w.timings().slice(o).filter(x => x.what === 'open-chat' && x.work < 30).length === 2);
    p.set('error'); const stopped = await w.until('id:resume', 60_000); check('server trouble shows a "Try again" button', stopped !== null, `after ${(stopped / 1000).toFixed(0)} s`); await shot('stopped');
    p.set('ok'); const again = Date.now(); await w.do('click id:resume'); let up = null; while (up === null && Date.now() - again < 65_000) { await sleep(200); if (p.log.some(e => e.path === 'rooms.get' && e.t > again && e.status === 200)) up = Date.now() - again; } await sleep(500); check('and that button works', up !== null && !(await w.has('id:resume')), `after ${(up / 1000).toFixed(0)} s`); await shot('recovered');
    check('messages are stored before logging out', count(w.data) > 42_000); await w.do('click id:log-out', 'wait 200'); check('one click on "Log out" only asks', count(w.data) > 42_000); await w.do('click id:log-out'); check('logging out shows the login page', await w.until('label:Password') !== null); await sleep(1500);
    check('and deletes every stored message', count(w.data) === 0); for (let i = 0; i < 50 && !p.log.some(e => e.path === 'logout' && e.status); i++) await sleep(200); check('and ends the login on the server', p.log.some(e => e.path === 'logout' && e.status === 200));
  } catch (e) { check('ran to the end', false, e.message + ' ' + w.errors().slice(-400)); await shot('failure').catch(() => {}); }
  await w.close(); p.close();
};
const remembering = async () => {
  if (saved()) return check('no saved RocketOxide login before the test', false, 'left alone, because it may be yours'); const data = copy(); let w = open(exe, { data, extra: { RO_FORGET_LOGIN: undefined }, size: '800x500' });
  try {
    await sleep(1000); await w.login('http://localhost:3100'); check('second window: log in', await w.until('id:chat-general-chat-team', 15_000) !== null); check('login is kept by Windows', saved() > 0, `${saved()} entries`); const leaks = fs.readdirSync(data).filter(f => f !== 'running.lock' && fs.readFileSync(path.join(data, f)).includes(env.TESTER_PASS)); check('the password is in none of our files', !leaks.length, leaks.join(', '));
    w.app.stdin.write('quit\n'); await sleep(1500); const t = Date.now(); w = open(exe, { data, extra: { RO_FORGET_LOGIN: undefined }, size: '800x500' }); check('next start goes straight to the chats', await w.until('id:chat-general-chat-team', 5000) !== null, `${Date.now() - t} ms from start`);
    const twin = open(exe, { data, size: '400x300' }); await sleep(1200); check('a second copy refuses to run', !(await twin.has('label:Password')) && !(await twin.has('id:search'))); twin.app.stdin.write('quit\n'); await sleep(400);
    await sleep(500); await w.do('click id:log-out', 'wait 150', 'click id:log-out'); await sleep(1500); check('logging out removes the saved login', saved() === 0);
  } catch (e) { check('second window ran to the end', false, e.message + ' ' + w.errors().slice(-400)); }
  await w.close();
};
(async () => { const t = Date.now(); fs.mkdirSync(shots, { recursive: true }); await Promise.all([using(), remembering()]); const bad = results.filter(r => !r).length; console.log(`\n${results.length - bad} passed, ${bad} failed in ${Math.round((Date.now() - t) / 1000)} s`); process.exit(bad ? 1 : 0); })();
