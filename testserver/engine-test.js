// Runs the engine against the LOCAL test server, once normally and once per kind of trouble, all at the same time.
// Usage: node engine-test.js <path to the engine example>
const fs = require('fs'), os = require('os'), path = require('path'), { spawn } = require('child_process'), proxy = require('./fault-proxy.js');
const env = Object.fromEntries(fs.readFileSync(path.join(__dirname, '.env'), 'utf8').split(/\r?\n/).filter(l => /^[A-Z_]+=/.test(l)).map(l => [l.slice(0, l.indexOf('=')), l.slice(l.indexOf('=') + 1)]));
const exe = process.argv[2], sleep = ms => new Promise(r => setTimeout(r, ms)), results = [];
const api = async (a, ep, body) => { const r = await fetch(`http://127.0.0.1:3000/api/v1/${ep}`, { method: 'POST', headers: { 'Content-Type': 'application/json', ...(a && { 'X-Auth-Token': a.t, 'X-User-Id': a.u }) }, body: JSON.stringify(body) }); const j = await r.json().catch(() => ({})); if (!r.ok) throw new Error(`${ep}: HTTP ${r.status} ${j.error || ''}`); return j; };
const login = async (u, p) => { const { data } = await api(null, 'login', { user: u, password: p }); return { t: data.authToken, u: data.userId }; };
const check = (who, what, ok, detail = '') => results.push({ who, what, ok: !!ok, detail });
const start = async (who, port) => {
  const p = await proxy({ port }), data = fs.mkdtempSync(path.join(os.tmpdir(), 'rocketoxide-test-')), events = [], waiting = new Set();
  const c = spawn(exe, [], { env: { ...process.env, RO_DATA: data, RO_SERVER: `http://127.0.0.1:${port}`, RO_USER: env.TESTER_USERNAME, RO_PASS: env.TESTER_PASS }, stdio: ['pipe', 'pipe', 'inherit'] });
  let rest = ''; c.stdout.on('data', d => { rest += d; const l = rest.split('\n'); rest = l.pop(); for (const x of l) { const e = JSON.parse(x); e.t = Date.now(); events.push(e); waiting.forEach(w => w(e)); } });
  const s = { p, events, send: x => c.stdin.write(x + '\n'), check: (...a) => check(who, ...a),
    wait: (f, ms = 10_000, since = 0) => new Promise(r => { const test = typeof f === 'string' ? e => e.e === f : f, old = events.find(e => e.t >= since && test(e)); if (old) return r(old); const w = e => test(e) && done(e), done = e => { clearTimeout(k); waiting.delete(w); r(e); }, k = setTimeout(() => done(null), ms); waiting.add(w); }),
    ask: async (x, e) => { const t = Date.now(); c.stdin.write(x + '\n'); return (await s.wait(e, 5000, t)) || {}; },
    end: async () => { c.stdin.end(); await sleep(300); c.kill(); p.close(); const log = fs.readFileSync(path.join(data, 'requests.log'), 'utf8'); const many = s.p.log.filter(e => e.status === 429 && e.mode === 'ok').map(e => e.path); s.check('server never said "too many"', !many.length, many.join(', ')); s.check('request log holds no password or token', !log.includes(env.TESTER_PASS) && !/token/i.test(log)); fs.rmSync(data, { recursive: true, force: true }); } };
  return s;
};
const until = async (f, ms = 6000) => { const t = Date.now(); while (Date.now() - t < ms) { const v = await f(); if (v) return v; await sleep(150); } return null; };

const normal = async (bot, admin) => {
  const s = await start('normal', 3211), stamp = Date.now(), t0 = Date.now();
  s.send('login not-the-password'); const bad = await s.wait('logged-out', 8000, t0 + 1) && await s.wait(e => e.e === 'logged-out' && e.reason);
  await sleep(2500); s.check('wrong password is refused and not retried', /Wrong username or password/.test(bad?.reason) && s.p.count(0, e => e.path === 'login') === 1, bad?.reason);
  const t = Date.now(); s.send('login'); const on = await s.wait('online'); const st = await s.ask('state', 'state');
  s.check('login and chat list', on && st.rooms === 110, `${st.rooms} chats, ${on && on.t - t} ms after pressing login`);
  const pres = await s.wait('statuses'); s.check('statuses arrive', pres?.n > 30, `${pres?.n} people not offline`);
  const open = async n => { const a = Date.now(); s.send('open ' + n); await until(async () => (await s.ask('last ' + n, 'last')).n > 1, 65_000); return Date.now() - a; };
  const ms = await open('general-chat-team'), big = await s.ask('last general-chat-team', 'last'); s.check('open a chat that is not stored yet', big.n === 100 && big.sorted, `${big.n} messages in ${ms} ms`);
  s.send('older general-chat-team'); const big2 = await until(async () => { const l = await s.ask('last general-chat-team', 'last'); return l.n > 100 && l; }, 65_000) || big; s.check('scrolling back joins on without a gap or repeat', big2.n === 199 || big2.n === 200, `${big2.n} messages`);
  // Live, while another chat is open.
  await open('billing-help'); const m = await api(bot, 'chat.postMessage', { channel: '#billing-help', text: `live zebra${stamp}` });
  const seen = await until(async () => (await s.ask('last billing-help', 'last')).bodies?.[0] === `live zebra${stamp}`); s.check('live message is stored', seen); s.check('and can be searched at once', (await s.ask(`search zebra${stamp}`, 'found')).n === 1);
  await api(bot, 'chat.update', { roomId: m.message.rid, msgId: m.message._id, text: `edited yak${stamp}` });
  s.check('edit replaces the text', await until(async () => (await s.ask('last billing-help', 'last')).bodies?.[0] === `edited yak${stamp}`) && (await s.ask(`search zebra${stamp}`, 'found')).n === 0);
  await sleep(2500); await api(admin, 'chat.delete', { roomId: m.message.rid, msgId: m.message._id }); s.check('deleted message disappears', await until(async () => (await s.ask(`search yak${stamp}`, 'found')).n === 0));
  const lone = await api(admin, 'channels.create', { name: 'not-joined-' + stamp }); await api(admin, 'chat.postMessage', { roomId: lone.channel._id, text: `walrus${stamp}` }); await sleep(800);
  s.check('channels I never joined are ignored', (await s.ask(`search walrus${stamp}`, 'found')).n === 0); await api(admin, 'channels.delete', { roomId: lone.channel._id });
  const b = Date.now(); await api(bot, 'users.setStatus', { status: 'busy', message: '' }); s.check('status change arrives live', await s.wait(e => e.e === 'statuses' && /Busy/.test(e.first) && e.n === 1, 5000, b)); await api(bot, 'users.setStatus', { status: 'online', message: '' });
  const before = (await s.ask('state', 'state')).unread; await open('bree.brook'); await sleep(1500); const after = (await s.ask('state', 'state')).unread; s.check('opening a chat does not mark it as read', before === after && after > 0, `${after} unread before and after`);
  // Jumping through chats fast must not queue a request for each.
  const h = Date.now(); for (const n of ['web-team', 'web-help', 'data-team', 'payments-team', 'printers-help', 'mobile-team', 'mobile-help', 'support-help']) { s.send('open ' + n); await sleep(40); }
  await sleep(Math.max(0, 62_000 - (Date.now() - t))); const per = {}; for (const e of s.p.log.filter(e => e.path !== 'websocket')) { const n = s.p.log.filter(x => x.path === e.path && x.t >= e.t && x.t < e.t + 59_500).length; per[e.path] = Math.max(per[e.path] || 0, n); }
  s.check('never more than 5 a minute per call', Object.values(per).every(n => n <= 5), JSON.stringify(per)); s.check('one live connection', s.p.count(0, e => e.path === 'websocket') === 1);
  const end = await s.ask('state', 'state'); s.check('history fills in by itself', end.covered >= 6, `${end.covered} chats after a minute`); await s.end();
};
const trouble = async (mode, port) => {
  const s = await start(mode, port); s.send('login'); await s.wait('logged-in'); s.p.set(mode); const t = Date.now(); const stop = await s.wait('stopped', 60_000);
  const n = s.p.count(t, e => e.path !== 'websocket'); s.check('stops by itself', stop, `after ${n} requests and ${stop && ((stop.t - t) / 1000).toFixed(1)} s`); s.check('few requests before stopping', n <= 5, n);
  const q = Date.now(); await sleep(8000); s.check('then stays silent', s.p.count(q, e => e.path !== 'websocket') === 0); s.p.set('ok'); const r = Date.now(); s.send('resume'); s.check('recovers when the user says so', await s.wait('online', 15_000, r) && await until(async () => (await s.ask('state', 'state')).rooms === 110, 15_000)); await s.end();
};
const limited = async () => {
  const s = await start('limit', 3213); s.send('login'); await s.wait('online'); await sleep(1000); s.p.set('limit'); const t = Date.now(); s.send('open incidents-team');
  await until(() => s.p.count(t, e => e.status === 429), 30_000); await sleep(500); const q = Date.now(), had = s.p.count(t); s.p.set('ok'); await sleep(50_000);
  s.check('"too many requests" silences everything', s.p.count(q) === 0, `${had} request${had === 1 ? '' : 's'} refused, then none for 50 s, though the server asked for only 10 s`); s.check('then continues alone', await until(async () => (await s.ask('last incidents-team', 'last')).n >= 100, 20_000)); await s.end();
};
const outage = async bot => {
  const s = await start('down', 3214), stamp = Date.now(); s.send('login'); await s.wait('online'); s.send('open billing-help'); await until(async () => (await s.ask('last billing-help', 'last')).n >= 100); const doomed = await api(bot, 'chat.postMessage', { channel: '#billing-help', text: `doomed otter${stamp}` });
  s.check('message before the outage is there', await until(async () => (await s.ask(`search otter${stamp}`, 'found')).n === 1)); const t = Date.now(); s.p.set('down'); s.check('notices at once', await s.wait('offline', 3000, t)); await api(bot, 'chat.postMessage', { channel: '#billing-help', text: `missed heron${stamp}` }); await api(bot, 'chat.delete', { roomId: doomed.message.rid, msgId: doomed.message._id });
  s.check('stored chats still open while offline', (await s.ask('last billing-help', 'last')).n >= 100); await sleep(25_000); const tries = s.p.log.filter(e => e.t > t && e.path === 'refused').map(e => ((e.t - t) / 1000).toFixed(1)); s.check('tries less and less often', tries.length >= 2 && tries.length <= 5, `at ${tries.join(', ')} s`);
  s.p.set('ok'); s.check('reconnects alone', await s.wait('online', 40_000, Date.now())); s.check('fetches what was missed', await until(async () => (await s.ask(`search heron${stamp}`, 'found')).n === 1, 10_000)); s.check('removes what was deleted meanwhile', await until(async () => (await s.ask(`search otter${stamp}`, 'found')).n === 0, 10_000));
  s.p.set('down'); const l = Date.now(); s.send('logout'); s.check('logging out while offline says the server was not told', await s.wait(e => e.e === 'logged-out' && /could not be told/.test(e.reason), 20_000, l)); s.check('and still deletes the messages', (await s.ask(`search heron${stamp}`, 'found')).n === 0); await s.end();
};
(async () => {
  const bot = await login('alex.ashford', env.BOT_PASS), admin = await login(env.ADMIN_USERNAME, env.ADMIN_PASS), t = Date.now();
  const all = { normal: normal(bot, admin), error: trouble('error', 3212), limit: limited(), hang: trouble('hang', 3215), down: outage(bot) };
  await Promise.all(Object.entries(all).map(([n, p]) => p.catch(e => check(n, 'ran to the end', false, e.message))));
  for (const r of results.sort((a, b) => a.who.localeCompare(b.who))) console.log(`${r.ok ? 'ok  ' : 'FAIL'} ${r.who.padEnd(7)} ${r.what}${r.detail !== '' ? `  (${r.detail})` : ''}`);
  const bad = results.filter(r => !r.ok).length; console.log(`\n${results.length - bad} passed, ${bad} failed in ${Math.round((Date.now() - t) / 1000)} s`); process.exit(bad ? 1 : 0);
})();
