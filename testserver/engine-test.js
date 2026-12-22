// Runs the engine against the LOCAL test server, once normally and once per kind of trouble, all at the same time.
// Usage: node engine-test.js <path to the engine example> [normal error limit hang down writing readonly]
const fs = require('fs'), os = require('os'), path = require('path'), { spawn } = require('child_process'), proxy = require('./fault-proxy.js');
const env = Object.fromEntries(fs.readFileSync(path.join(__dirname, '.env'), 'utf8').split(/\r?\n/).filter(l => /^[A-Z_]+=/.test(l)).map(l => [l.slice(0, l.indexOf('=')), l.slice(l.indexOf('=') + 1)]));
env.TESTER_USERNAME = env.ENGINE_USERNAME ?? env.TESTER_USERNAME; // see add-tester.js
const exe = process.argv[2], sleep = ms => new Promise(r => setTimeout(r, ms)), results = [];
// The checks look at the server often, so each look comes from a made-up address. Only the app itself must stay within the limit.
const elsewhere = () => ({ 'x-real-ip': `10.${[0, 0, 0].map(() => Math.random() * 250 | 0).join('.')}` });
const api = async (a, ep, body) => { const r = await fetch(`http://127.0.0.1:3000/api/v1/${ep}`, { method: 'POST', headers: { 'Content-Type': 'application/json', ...elsewhere(), ...(a && { 'X-Auth-Token': a.t, 'X-User-Id': a.u }) }, body: JSON.stringify(body) }); const j = await r.json().catch(() => ({})); if (!r.ok) throw new Error(`${ep}: HTTP ${r.status} ${j.error || ''}`); return j; };
const login = async (u, p) => { const { data } = await api(null, 'login', { user: u, password: p }); return { t: data.authToken, u: data.userId }; };
const check = (who, what, ok, detail = '') => results.push({ who, what, ok: !!ok, detail });
const start = async (who, port, extra = {}) => {
  const p = await proxy({ port }), data = fs.mkdtempSync(path.join(os.tmpdir(), 'rocketoxide-test-')), events = [], waiting = new Set();
  const c = spawn(exe, [], { env: { ...process.env, RO_DATA: data, RO_SERVER: `http://127.0.0.1:${port}`, RO_USER: env.TESTER_USERNAME, RO_PASS: env.TESTER_PASS, ...extra }, stdio: ['pipe', 'pipe', 'inherit'] });
  let rest = ''; c.stdout.on('data', d => { rest += d; const l = rest.split('\n'); rest = l.pop(); for (const x of l) { const e = JSON.parse(x); e.t = Date.now(); events.push(e); waiting.forEach(w => w(e)); } });
  const s = { p, events, send: x => c.stdin.write(x + '\n'), check: (...a) => check(who, ...a),
    wait: (f, ms = 10_000, since = 0) => new Promise(r => { const test = typeof f === 'string' ? e => e.e === f : f, old = events.find(e => e.t >= since && test(e)); if (old) return r(old); const w = e => test(e) && done(e), done = e => { clearTimeout(k); waiting.delete(w); r(e); }, k = setTimeout(() => done(null), ms); waiting.add(w); }),
    ask: async (x, e) => { const t = Date.now(); c.stdin.write(x + '\n'); return (await s.wait(e, 5000, t)) || {}; },
    end: async () => { c.stdin.end(); await sleep(300); c.kill(); p.close(); const log = fs.readFileSync(path.join(data, 'requests.log'), 'utf8'); const many = s.p.log.filter(e => e.status === 429 && e.mode === 'ok').map(e => e.path); s.check('server never said "too many"', !many.length, many.join(', ')); s.check('request log holds no password or token', !log.includes(env.TESTER_PASS) && !/token/i.test(log)); fs.rmSync(data, { recursive: true, force: true }); } };
  return s;
};
// Other tests may be adding and removing channels meanwhile, so the server is asked.
let tester; const chats = async () => (await get(tester ??= await login(env.TESTER_USERNAME, env.TESTER_PASS), 'subscriptions.get')).update.length;
const until = async (f, ms = 6000) => { const t = Date.now(); while (Date.now() - t < ms) { const v = await f(); if (v) return v; await sleep(150); } return null; };

const normal = async (bot, admin) => {
  const s = await start('normal', 3211), stamp = Date.now(), t0 = Date.now();
  s.send('login not-the-password'); const bad = await s.wait('logged-out', 8000, t0 + 1) && await s.wait(e => e.e === 'logged-out' && e.reason);
  await sleep(2500); s.check('wrong password is refused and not retried', /Wrong username or password/.test(bad?.reason) && s.p.count(0, e => e.path === 'login') === 1, bad?.reason);
  const t = Date.now(); s.send('login'); const on = await s.wait('online'); const st = await s.ask('state', 'state');
  s.check('login and chat list', on && st.rooms >= 110 && await until(async () => (await s.ask('state', 'state')).rooms === await chats()), `${st.rooms} chats, ${on && on.t - t} ms after pressing login`);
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
  const marks = async () => (await s.ask('marks bree.brook', 'marks')).unread, bree = await login('bree.brook', env.BOT_PASS); had = await marks(); await api(bree, 'chat.postMessage', { channel: '@' + env.TESTER_USERNAME, text: 'not read yet' }); await until(async () => await marks() > had); const before = await marks(); await open('bree.brook'); await sleep(1500); const after = await marks(); s.check('fetching a chat does not mark it as read', before === after && after > 0, `${before} unread before, ${after} after`);
  // Jumping through chats fast must not queue a request for each.
  const h = Date.now(); for (const n of ['web-team', 'web-help', 'data-team', 'payments-team', 'printers-help', 'mobile-team', 'mobile-help', 'support-help']) { s.send('open ' + n); await sleep(40); }
  await sleep(Math.max(0, 62_000 - (Date.now() - t))); const per = {}; for (const e of s.p.log.filter(e => e.path !== 'websocket')) { const n = s.p.log.filter(x => x.path === e.path && x.t >= e.t && x.t < e.t + 59_500).length; per[e.path] = Math.max(per[e.path] || 0, n); }
  s.check('never more than 5 a minute per call', Object.values(per).every(n => n <= 5), JSON.stringify(per)); s.check('one live connection', s.p.count(0, e => e.path === 'websocket') === 1);
  const end = await s.ask('state', 'state'); s.check('history fills in by itself', end.covered >= 6, `${end.covered} chats after a minute`); await s.end();
};
const trouble = async (mode, port) => {
  const s = await start(mode, port); s.send('login'); await s.wait('logged-in'); s.p.set(mode); const t = Date.now(); const stop = await s.wait('stopped', 60_000);
  const n = s.p.count(t, e => e.path !== 'websocket'); s.check('stops by itself', stop, `after ${n} requests and ${stop && ((stop.t - t) / 1000).toFixed(1)} s`); s.check('few requests before stopping', n <= 5, n);
  const q = Date.now(); await sleep(8000); s.check('then stays silent', s.p.count(q, e => e.path !== 'websocket') === 0); s.p.set('ok'); const r = Date.now(); s.send('resume'); s.check('recovers when the user says so', await s.wait('online', 15_000, r) && await until(async () => (await s.ask('state', 'state')).rooms === await chats(), 15_000)); await s.end();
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
// What the user changes: messages sent, and chats marked as read or unread.
const get = async (a, ep) => { const r = await fetch(`http://127.0.0.1:3000/api/v1/${ep}`, { headers: { ...elsewhere(), 'X-Auth-Token': a.t, 'X-User-Id': a.u } }); if (!r.ok) throw new Error(`${ep.split('?')[0]}: HTTP ${r.status}`); return r.json(); };
const writing = async (bot, me) => {
  const s = await start('writing', 3219), stamp = Date.now(), name = 'writing-' + stamp, rid = (await api(bot, 'channels.create', { name, members: [env.TESTER_USERNAME] })).channel._id, dm = (await api(bot, 'im.create', { username: env.TESTER_USERNAME })).room;
  const onServer = async () => (await get(bot, `channels.history?roomId=${rid}&count=100`)).messages.filter(m => !m.t).map(m => m.msg).reverse(), marks = async r => { const { subscription: x } = await get(me, 'subscriptions.getOne?roomId=' + r); return { unread: x.unread, alert: x.alert }; }, outbox = async () => (await s.ask('outbox ' + name, 'outbox')).list || [];
  s.send('login'); await s.wait('online'); await until(async () => (await s.ask('marks ' + name, 'marks')).unread !== undefined); s.send('open ' + name); await sleep(700);
  let t = Date.now(); s.send(`say ${name} first Καλημέρα\\nsecond line`); const shown = await until(async () => (await outbox()).length === 1, 1000), inMs = Date.now() - t; const sure = await until(async () => !(await outbox()).length && (await s.ask('last ' + name, 'last')).bodies?.[0]?.startsWith('first')); s.check('my message shows at once and is confirmed', shown && sure, `shown after ${inMs} ms, confirmed after ${Date.now() - t} ms`);
  s.check('the server has it once, line break and all', JSON.stringify(await onServer()) === JSON.stringify(['first Καλημέρα\nsecond line']));
  t = Date.now(); for (let i = 1; i <= 8; i++) s.send(`say ${name} quick ${i}`); s.check('eight quick messages all arrive, in order', await until(async () => (await onServer()).slice(1).join() === [1, 2, 3, 4, 5, 6, 7, 8].map(i => 'quick ' + i).join(), 25_000), `${((Date.now() - t) / 1000).toFixed(1)} s, because of our own limit of 5 in 10 s`);
  await s.wait(e => e.e === 'messages', 1000); s.send(`say ${name} ${'x'.repeat(6000)}`); const refused = await until(async () => (await outbox()).find(m => m.error), 15_000); s.check('a refused message stays, with the reason', refused, refused?.error); s.send('discard ' + refused?.id); s.check('and can be discarded', await until(async () => !(await outbox()).length));
  // Marks and pop-ups.
  await api(bot, 'users.setStatus', { status: 'online', message: '' }); t = Date.now(); await api(bot, 'chat.postMessage', { roomId: dm._id, text: `@${env.TESTER_USERNAME} heads up ${stamp}` }); const pop = await s.wait(e => e.e === 'notification' && e.text.includes(String(stamp)), 5000, t); s.check('the server tells us what to pop up', pop?.rid === dm._id, pop && `${pop.title}: ${pop.text}`);
  await until(async () => (await s.ask('marks alex.ashford', 'marks')).unread > 0); s.send('read alex.ashford'); s.check('marking as read works here at once', (await s.ask('marks alex.ashford', 'marks')).unread === 0 || await until(async () => (await s.ask('marks alex.ashford', 'marks')).unread === 0, 300)); s.check('and on the server', await until(async () => { const m = await marks(dm._id); return m.unread === 0 && !m.alert; }));
  s.send('unread alex.ashford'); const onIt = await until(async () => (await marks(dm._id)).alert), seen = [], from = Date.now(); while (Date.now() - from < 1000) { const { alert } = await s.ask('marks alex.ashford', 'marks'); if (seen.at(-1)?.alert !== alert) seen.push({ alert, ms: Date.now() - from }); await sleep(20); }
  s.check('marking as unread reaches the server, and holds here', onIt && seen.at(-1).alert && seen.at(-1).ms < 400, seen.map(x => `${x.alert ? 'unread' : 'read'} from ${x.ms} ms`).join(', ')); s.send('read alex.ashford'); await until(async () => !(await marks(dm._id)).alert);
  await api(bot, 'chat.postMessage', { roomId: dm._id, text: 'two' }); await sleep(800); s.send('read alex.ashford'); await until(async () => !(await marks(dm._id)).alert); s.send('open alex.ashford'); const last = await until(async () => { const l = await s.ask('last alex.ashford', 'last'); return l.bodies?.[0] === 'two' && l; }, 20_000); s.send('unread-from alex.ashford ' + last?.ids[1]); s.check('and so does "unread from here"', await until(async () => { const m = await marks(dm._id); return m.alert && m.unread >= 1; }), JSON.stringify(await marks(dm._id))); s.send('read alex.ashford');
  // Trouble in the middle.
  s.send('open ' + name); await sleep(10_000); s.send(`say ${name} cut off`); await sleep(100); s.p.set('down'); const cut = await until(async () => (await outbox()).find(m => m.error), 5000); s.check('a message cut off by the connection is marked, not sent again', /may not have been sent/.test(cut?.error), cut?.error);
  s.send(`say ${name} while offline`); const off = await until(async () => (await outbox()).find(m => m.body === 'while offline')); s.check('a message written offline says so', /offline/.test(off?.error), off?.error); s.p.set('ok'); t = Date.now(); await s.wait('online', 30_000, t); await until(async () => !(await outbox()).some(m => m.body === 'cut off'), 20_000); const list = await outbox(), there = await onServer();
  s.check('once back, the list matches the server', there.includes('cut off') !== list.some(m => m.body === 'cut off') && !there.includes('while offline') && list.some(m => m.body === 'while offline'), `"cut off" ${there.includes('cut off') ? 'had arrived' : 'had not arrived'}`);
  for (const m of list) { s.send('retry ' + m.id); s.send('retry ' + m.id); } s.check('"Try again" sends each one exactly once', await until(async () => { const l = await onServer(); return ['cut off', 'while offline'].every(x => l.filter(y => y === x).length === 1); }, 15_000) && await until(async () => !(await outbox()).length));
  await s.end(); await api(bot, 'channels.delete', { roomId: rid });
};
const readonly = async (bot, me) => {
  const s = await start('readonly', 3220, { RO_READ_ONLY: '1' }), stamp = Date.now(), dm = (await api(bot, 'im.create', { username: env.TESTER_USERNAME })).room; s.send('login'); await s.wait('online'); await sleep(500); s.send('open general-chat-team'); s.send(`say general-chat-team never ${stamp}`); s.send('read bree.ashford'); await sleep(3000);
  const l = (await get(bot, 'channels.history?roomName=general-chat-team&count=20')).messages; s.check('read-only sends nothing and marks nothing', !l.some(m => m.msg.includes('never ' + stamp)) && (await s.ask('marks bree.ashford', 'marks')).unread > 0 && !(await s.ask('outbox general-chat-team', 'outbox')).list.length); await s.end();
};
(async () => {
  const bot = await login('alex.ashford', env.BOT_PASS), admin = await login(env.ADMIN_USERNAME, env.ADMIN_PASS), t = Date.now();
  const me = await login(env.TESTER_USERNAME, env.TESTER_PASS), only = process.argv.slice(3);
  const all = { normal: () => normal(bot, admin), error: () => trouble('error', 3212), limit: limited, hang: () => trouble('hang', 3215), down: () => outage(bot), writing: () => writing(bot, me), readonly: () => readonly(bot, me) };
  await Promise.all(Object.entries(all).filter(([n]) => !only.length || only.includes(n)).map(([n, f]) => f().catch(e => check(n, 'ran to the end', false, e.message))));
  for (const r of results.sort((a, b) => a.who.localeCompare(b.who))) console.log(`${r.ok ? 'ok  ' : 'FAIL'} ${r.who.padEnd(7)} ${r.what}${r.detail !== '' ? `  (${r.detail})` : ''}`);
  const bad = results.filter(r => !r.ok).length; console.log(`\n${results.length - bad} passed, ${bad} failed in ${Math.round((Date.now() - t) / 1000)} s`); process.exit(bad ? 1 : 0);
})();
