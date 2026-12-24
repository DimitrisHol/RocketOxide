// Runs the engine against the LOCAL test server, once normally and once per kind of trouble, all at the same time.
// Usage: node engine-test.js <path to the engine example> [normal error limit hang down writing readonly trial cold again files threads uploads avatars whole catchup giphy]
const fs = require('fs'), os = require('os'), path = require('path'), { spawn, execFileSync } = require('child_process'), proxy = require('./fault-proxy.js'), samples = require('./samples.js');
const env = Object.fromEntries(fs.readFileSync(path.join(__dirname, '.env'), 'utf8').split(/\r?\n/).filter(l => /^[A-Z_]+=/.test(l)).map(l => [l.slice(0, l.indexOf('=')), l.slice(l.indexOf('=') + 1)]));
env.TESTER_USERNAME = process.env.TESTER ?? env.ENGINE_USERNAME ?? env.TESTER_USERNAME; // see add-tester.js
const exe = process.argv[2], peek = require('./peek.js')(exe), sleep = ms => new Promise(r => setTimeout(r, ms)), results = [];
// The checks look at the server often, so each look comes from a made-up address. Only the app itself must stay within the limit.
const elsewhere = () => ({ 'x-real-ip': `10.${[0, 0, 0].map(() => Math.random() * 250 | 0).join('.')}` });
const api = async (a, ep, body) => { const r = await fetch(`http://127.0.0.1:3000/api/v1/${ep}`, { method: 'POST', headers: { 'Content-Type': 'application/json', ...elsewhere(), ...(a && { 'X-Auth-Token': a.t, 'X-User-Id': a.u }) }, body: JSON.stringify(body) }); const j = await r.json().catch(() => ({})); if (!r.ok) throw new Error(`${ep}: HTTP ${r.status} ${j.error || ''}`); return j; };
const login = async (u, p) => { const { data } = await api(null, 'login', { user: u, password: p }); return { t: data.authToken, u: data.userId }; };
const check = (who, what, ok, detail = '') => results.push({ who, what, ok: !!ok, detail });
const start = async (who, port, extra = {}) => {
  const p = await proxy({ port }), data = extra.RO_DATA ?? fs.mkdtempSync(path.join(os.tmpdir(), 'rocketoxide-test-')), events = [], waiting = new Set();
  const c = spawn(exe, [], { env: { ...process.env, RO_DATA: data, RO_SERVER: `http://127.0.0.1:${port}`, RO_USER: env.TESTER_USERNAME, RO_PASS: env.TESTER_PASS, ...extra }, stdio: ['pipe', 'pipe', 'inherit'] });
  let rest = ''; c.stdout.on('data', d => { rest += d; const l = rest.split('\n'); rest = l.pop(); for (const x of l) { const e = JSON.parse(x); e.t = Date.now(); events.push(e); waiting.forEach(w => w(e)); } });
  const s = { p, events, data, send: x => c.stdin.write(x + '\n'), check: (...a) => check(who, ...a),
    wait: (f, ms = 10_000, since = 0) => new Promise(r => { const test = typeof f === 'string' ? e => e.e === f : f, old = events.find(e => e.t >= since && test(e)); if (old) return r(old); const w = e => test(e) && done(e), done = e => { clearTimeout(k); waiting.delete(w); r(e); }, k = setTimeout(() => done(null), ms); waiting.add(w); }),
    ask: async (x, e) => { const t = Date.now(); c.stdin.write(x + '\n'); return (await s.wait(e, 5000, t)) || {}; },
    end: async () => { c.stdin.end(); await sleep(300); c.kill(); p.close(); const log = fs.readFileSync(path.join(data, 'requests.log'), 'utf8'); const many = s.p.log.filter(e => e.status === 429 && e.mode === 'ok').map(e => e.path); s.check('server never said "too many"', !many.length, many.join(', ')); s.check('request log holds no password or token', !log.includes(env.TESTER_PASS) && !/token/i.test(log)); if (!extra.RO_DATA) fs.rmSync(data, { recursive: true, force: true }); } };
  return s;
};
// Other tests may be adding and removing channels meanwhile, so the server is asked.
let tester; const chats = async () => (await get(tester ??= await login(env.TESTER_USERNAME, env.TESTER_PASS), 'subscriptions.get')).update.length;
const until = async (f, ms = 6000) => { const t = Date.now(); while (Date.now() - t < ms) { const v = await f(); if (v) return v; await sleep(150); } return null; };

// A channel with only the test user in it, so that nobody else gets pop-ups.
const quiet = async (bot, name) => { const { channel } = await api(bot, 'channels.create', { name: `${name}-${Date.now()}`, members: [env.TESTER_USERNAME] }); await api(bot, 'chat.postMessage', { roomId: channel._id, text: 'first' }); return { name: channel.name, id: channel._id, end: () => api(bot, 'channels.delete', { roomId: channel._id }) }; };

// Pages of messages, counted where the server is. The way there may take a little longer or shorter each time.
const pages = s => s.p.log.filter(e => e.path === 'method.call/loadHistory'), busiest = s => Math.max(...pages(s).map(e => pages(s).filter(x => x.t >= e.t && x.t < e.t + 9900).length));
// The very first start, with nothing stored. Clicking through chats must not mean waiting.
const cold = async () => {
  const s = await start('cold', 3242); s.send('login'); const on = await s.wait('online'), took = [];
  for (const n of ['web-team', 'web-help', 'data-team', 'payments-team', 'printers-help', 'mobile-team', 'mobile-help', 'support-help', 'drivers-team', 'support-team']) { const t = Date.now(); s.send('open ' + n); await until(async () => (await s.ask('last ' + n, 'last')).n > 1, 20_000); took.push(Date.now() - t); await sleep(700); }
  s.check('the first five chats open without waiting', took.slice(0, 5).every(ms => ms < 1500), took.slice(0, 5).join(', ') + ' ms'); s.check('and even the tenth in a row within 10 seconds', took.every(ms => ms < 11_000), took.slice(5).join(', ') + ' ms');
  await sleep(Math.max(0, 60_000 - (Date.now() - on.t))); const { covered } = await s.ask('state', 'state'); s.check('after a minute others are stored too, though filling in steps aside for clicks', covered >= 15, `${covered} chats`); s.check('never more than 8 pages in 10 seconds', busiest(s) <= 8, `${busiest(s)}`); await s.end();
};
// Old messages, written into the database, because sending this many takes too long. The first one can have a word to search for.
const fill = (rid, from, n, word = '', step = 1000) => execFileSync('docker', ['exec', '-i', 'rc-testserver-mongo-1', 'mongosh', 'rocketchat', '--quiet'], { input: `const u = db.users.findOne({ username: 'alex.ashford' }), from = ${from}; print(db.rocketchat_message.insertMany([...Array(${n}).keys()].map(i => ({ _id: '${rid}-' + from + '-' + i, rid: '${rid}', msg: i ? 'number ' + i : 'the first ${word}', ts: new Date(from + i * ${step}), u: { _id: u._id, username: u.username, name: u.name }, _updatedAt: new Date(), urls: [], mentions: [], channels: [] }))).acknowledged)\n` });
// Downloading everything a chat ever had, and stopping halfway.
const whole = async bot => {
  const stamp = Date.now(), long = await quiet(bot, 'whole'), other = await quiet(bot, 'enough');
  fill(long.id, stamp - 30 * 86_400_000, 450, 'heron' + stamp); fill(other.id, stamp - 30 * 86_400_000, 900);
  const s = await start('whole', 3279); s.send('login'); await s.wait('online');
  const count = async (n, e = 'last') => (await s.ask(`${e} ${n}`, e)).n, found = async () => (await s.ask('search heron' + stamp, 'found')).n, stored = async () => (await s.ask('state', 'state')).messages;
  s.send('open ' + long.name); await until(async () => await count(long.name) === 100); s.check('an old message is not found at first', await found() === 0);
  const t = Date.now(); s.send('whole ' + long.name); s.check('the whole chat is downloaded, also while others are being filled in', await until(async () => await count(long.name) === 451, 45_000), `451 messages in ${Math.round((Date.now() - t) / 1000)} s`); s.check('and the old message is found', await found() === 1);
  s.check('others were filled in too', (await s.ask('state', 'state')).covered >= 4); s.check('at most 3 pages in 10 seconds in the background', busiest(s) <= 4, `${busiest(s)}, one of them for the open chat`);
  s.send('open ' + other.name); await until(async () => await count(other.name) === 100, 15_000); s.send('whole ' + other.name); await until(async () => await count(other.name) > 100, 20_000); s.send('enough ' + other.name); await sleep(1500);
  const had = await count(other.name); await sleep(9000); s.check('it stops when asked to', had < 901 && await count(other.name) === had, `${had} messages`);
  await s.end(); await long.end(); await other.end();
};
// The app is closed during a download, and meanwhile more happens than fits on one page.
const catchup = async bot => {
  const long = await quiet(bot, 'catchup'), other = await quiet(bot, 'later'); fill(long.id, Date.now() - 30 * 86_400_000, 250); fill(other.id, Date.now() - 30 * 86_400_000, 250);
  let s = await start('catchup', 3281); s.send('login'); await s.wait('online'); const count = async n => (await s.ask('last ' + n, 'last')).n;
  s.send('open ' + long.name); await until(async () => await count(long.name) === 100); s.send('whole ' + long.name); s.check('the whole chat is downloaded', await until(async () => await count(long.name) === 251, 30_000), `${await count(long.name)} messages`);
  s.send('whole ' + other.name); await sleep(500); const data = s.data + '-again'; fs.cpSync(s.data, data, { recursive: true }); await s.end(); await sleep(500);
  fill(long.id, Date.now() - 20_000, 150, '', 100); await api(bot, 'chat.postMessage', { roomId: long.id, text: 'last' });
  s = await start('catchup', 3281, { RO_DATA: data }); s.send('login'); await s.wait('online'); s.send('open ' + long.name);
  s.check('after a gap the chat is whole again', await until(async () => await count(long.name) === 402, 30_000), `${await count(long.name)} messages`); await sleep(500);
  const mine = s.p.log.filter(e => e.asked?.includes(long.id)).length; s.check('and only the gap was asked for', mine >= 2 && mine <= 3, `${mine} pages`);
  s.send('open ' + other.name); s.check('a download goes on after a restart', await until(async () => await count(other.name) === 251, 40_000), `${await count(other.name)} messages`);
  await s.end(); fs.rmSync(data, { recursive: true, force: true }); await long.end(); await other.end();
};
const normal = async (bot, admin) => {
  const room = await quiet(bot, 'normal');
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
  await open(room.name); const m = await api(bot, 'chat.postMessage', { roomId: room.id, text: `live zebra${stamp}` });
  const seen = await until(async () => (await s.ask('last ' + room.name, 'last')).bodies?.[0] === `live zebra${stamp}`); s.check('live message is stored', seen); s.check('and can be searched at once', (await s.ask(`search zebra${stamp}`, 'found')).n === 1);
  await api(bot, 'chat.update', { roomId: m.message.rid, msgId: m.message._id, text: `edited yak${stamp}` });
  s.check('edit replaces the text', await until(async () => (await s.ask('last ' + room.name, 'last')).bodies?.[0] === `edited yak${stamp}`) && (await s.ask(`search zebra${stamp}`, 'found')).n === 0);
  await sleep(2500); await api(admin, 'chat.delete', { roomId: m.message.rid, msgId: m.message._id }); s.check('deleted message disappears', await until(async () => (await s.ask(`search yak${stamp}`, 'found')).n === 0));
  const lone = await api(admin, 'channels.create', { name: 'not-joined-' + stamp }); await api(admin, 'chat.postMessage', { roomId: lone.channel._id, text: `walrus${stamp}` }); await sleep(800);
  s.check('channels I never joined are ignored', (await s.ask(`search walrus${stamp}`, 'found')).n === 0); await api(admin, 'channels.delete', { roomId: lone.channel._id });
  const b = Date.now(); await api(bot, 'users.setStatus', { status: 'busy', message: '' }); s.check('status change arrives live', await s.wait(e => e.e === 'statuses' && /Busy/.test(e.first) && e.n === 1, 5000, b)); await api(bot, 'users.setStatus', { status: 'online', message: '' });
  const marks = async () => (await s.ask('marks bree.brook', 'marks')).unread, bree = await login('bree.brook', env.BOT_PASS); had = await marks(); await api(bree, 'chat.postMessage', { channel: '@' + env.TESTER_USERNAME, text: 'not read yet' }); await until(async () => await marks() > had); const before = await marks(); await open('bree.brook'); await sleep(1500); const after = await marks(); s.check('fetching a chat does not mark it as read', before === after && after > 0, `${before} unread before, ${after} after`);
  // Jumping through chats fast must not queue a request for each.
  const h = Date.now(); for (const n of ['web-team', 'web-help', 'data-team', 'payments-team', 'printers-help', 'mobile-team', 'mobile-help', 'support-help']) { s.send('open ' + n); await sleep(40); }
  await sleep(Math.max(0, 62_000 - (Date.now() - t))); const per = {}; for (const e of s.p.log.filter(e => e.path !== 'websocket')) { const n = s.p.log.filter(x => x.path === e.path && x.t >= e.t && x.t < e.t + 59_500).length; per[e.path] = Math.max(per[e.path] || 0, n); }
  s.check('never more than 5 a minute per call', Object.entries(per).every(([k, n]) => n <= 5 || k === 'method.call/loadHistory'), JSON.stringify(per)); s.check('never more than 8 pages in 10 seconds', busiest(s) <= 8, `${busiest(s)}`); s.check('one live connection', s.p.count(0, e => e.path === 'websocket') === 1);
  const end = await s.ask('state', 'state'); s.check('history fills in by itself', end.covered >= 15, `${end.covered} chats after a good minute`); await s.end(); await room.end();
};
const trouble = async (mode, port) => {
  const s = await start(mode, port); s.send('login'); await s.wait('logged-in'); s.p.set(mode); const t = Date.now(); const stop = await s.wait('stopped', 60_000);
  const n = s.p.count(t, e => e.path !== 'websocket'); s.check('stops by itself', stop, `after ${n} requests and ${stop && ((stop.t - t) / 1000).toFixed(1)} s`); s.check('few requests before stopping', n <= 5, n);
  const q = Date.now(); await sleep(8000); s.check('then stays silent', s.p.count(q, e => e.path !== 'websocket') === 0); s.p.set('ok'); const r = Date.now(); s.send('resume'); s.check('recovers when the user says so', await s.wait('online', 15_000, r) && await until(async () => (await s.ask('state', 'state')).rooms === await chats(), 15_000)); await s.end();
};
// Starting with what an earlier start stored: only what changed is asked for, and without waiting for the live connection.
const again = async bot => {
  const stay = await quiet(bot, 'stay'), leave = await quiet(bot, 'leave'), data = fs.mkdtempSync(path.join(os.tmpdir(), 'rocketoxide-again-')), stamp = Date.now(); let fresh;
  const begin = async (name = 'online') => { const s = await start('again', 3243, { RO_DATA: data }); s.send('login'); await s.wait(name, 15_000); return s; }, post = (rid, text) => api(bot, 'chat.postMessage', { roomId: rid, text: text + stamp });
  const lists = s => s.p.log.filter(e => e.path === 'subscriptions.get').map(e => ({ t: e.t, whole: !e.url.includes('updatedSince') })), said = l => l.map(x => x.whole ? 'all' : 'changes').join(', '), finds = async (s, text) => await sleep(20) || (await s.ask('search ' + text + stamp, 'found')).n > 0;
  const rights = async s => { const l = () => s.p.log.filter(e => e.path === 'permissions.listAll'); await until(() => l().length && l()[0].status, 8000); return l().map(e => e.url.includes('updatedSince') ? 'changes' : 'all').join(', '); };
  try {
    await post(stay.id, 'badger'); await post(leave.id, 'lynx'); let s = await begin(), l = lists(s); const live = s.p.log.find(e => e.path === 'websocket').t;
    s.check('the first start asks for the whole list at once, then for what changed since', said(l) === 'all, changes' && l[0].t - live < 300, `${said(l)}, ${l[0].t - live} ms after the live connection was opened`);
    s.check('and stores the messages', await until(async () => await finds(s, 'badger') && await finds(s, 'lynx'), 20_000)); let r = await rights(s); s.check('it asks once for everything about rights', r === 'all', r); await sleep(500); await s.end();
    await post(stay.id, 'marten'); fresh = await quiet(bot, 'fresh'); await post(fresh.id, 'osprey');
    s = await begin(); s.check('the second start asks only for what changed', said(lists(s)) === 'changes, changes', said(lists(s))); r = await rights(s); s.check('also about rights', r === 'changes', r); s.check('a missed message and a new chat are there', await until(async () => await finds(s, 'marten') && await finds(s, 'osprey'), 20_000)); s.check('the other chats stay', await finds(s, 'lynx')); await s.end();
    const doomed = (await post(stay.id, 'stoat')).message; s = await begin(); await until(() => finds(s, 'stoat'), 20_000); await s.end(); await api(bot, 'chat.delete', { roomId: stay.id, msgId: doomed._id }); await post(stay.id, 'heron');
    s = await begin('logged-in'); s.send('open ' + stay.name); await until(() => finds(s, 'heron')); const seen = Date.now(), on = await s.wait('online');
    s.check('a chat opened at once shows what was missed before everything else is there', seen < on.t, `${on.t - seen} ms earlier`); s.check('and what was deleted meanwhile goes', await until(async () => !(await finds(s, 'stoat')), 8000)); s.check('without asking again and again', pages(s).filter(e => e.length && e.t < on.t + 5000).length <= 8, `${pages(s).length} pages in all`);
    await post(stay.id, 'ibis'); s.check('and new messages come', await until(() => finds(s, 'ibis'), 4000)); await s.end();
    const me = (await login(env.TESTER_USERNAME, env.TESTER_PASS)).u; await api(bot, 'channels.kick', { roomId: leave.id, userId: me });
    s = await begin(); s.check('if a chat is gone, the whole list is asked for', lists(s).filter(x => x.whole).length === 1, said(lists(s))); const left = [await finds(s, 'lynx'), await finds(s, 'badger')]; s.check('and the chat goes, with its messages', !left[0] && left[1], `the gone chat: ${left[0]}, the other: ${left[1]}`); await s.end();
  } finally { for (const r of [stay, leave, fresh]) await r?.end().catch(() => {}); fs.rmSync(data, { recursive: true, force: true }); }
};
const limited = async () => {
  const s = await start('limit', 3213); s.send('login'); await s.wait('online'); await sleep(1000); s.p.set('limit'); const t = Date.now(); s.send('open incidents-team');
  await until(() => s.p.count(t, e => e.status === 429), 30_000); await sleep(500); const q = Date.now(), had = s.p.count(t); s.p.set('ok'); await sleep(50_000);
  s.check('"too many requests" silences everything', s.p.count(q) === 0, `${had} request${had === 1 ? '' : 's'} refused, then none for 50 s, though the server asked for only 10 s`); s.check('then continues alone', await until(async () => (await s.ask('last incidents-team', 'last')).n >= 100, 20_000)); await s.end();
};
const outage = async bot => {
  const room = await quiet(bot, 'outage'), s = await start('down', 3214), stamp = Date.now(); s.send('login'); await s.wait('online'); s.send('open billing-help'); await until(async () => (await s.ask('last billing-help', 'last')).n >= 100); s.send('open ' + room.name); await until(async () => (await s.ask('last ' + room.name, 'last')).n > 1); const doomed = await api(bot, 'chat.postMessage', { roomId: room.id, text: `doomed otter${stamp}` });
  s.check('message before the outage is there', await until(async () => (await s.ask(`search otter${stamp}`, 'found')).n === 1)); const t = Date.now(); s.p.set('down'); s.check('notices at once', await s.wait('offline', 3000, t)); await api(bot, 'chat.postMessage', { roomId: room.id, text: `missed heron${stamp}` }); await api(bot, 'chat.delete', { roomId: doomed.message.rid, msgId: doomed.message._id });
  s.check('stored chats still open while offline', (await s.ask('last billing-help', 'last')).n >= 100); await sleep(25_000); const tries = s.p.log.filter(e => e.t > t && e.path === 'refused').map(e => ((e.t - t) / 1000).toFixed(1)); s.check('tries less and less often', tries.length >= 2 && tries.length <= 5, `at ${tries.join(', ')} s`);
  s.p.set('ok'); s.check('reconnects alone', await s.wait('online', 40_000, Date.now())); s.check('fetches what was missed', await until(async () => (await s.ask(`search heron${stamp}`, 'found')).n === 1, 10_000)); s.check('removes what was deleted meanwhile', await until(async () => (await s.ask(`search otter${stamp}`, 'found')).n === 0, 10_000));
  s.p.set('down'); const l = Date.now(); s.send('logout'); s.check('logging out while offline says the server was not told', await s.wait(e => e.e === 'logged-out' && /could not be told/.test(e.reason), 20_000, l)); s.check('and still deletes the messages', (await s.ask(`search heron${stamp}`, 'found')).n === 0); await s.end(); await room.end();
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
// A first try on a real server: it only reads, and leaves by itself.
const trial = async (bot, me) => {
  const s = await start('trial', 3240, { RO_TRIAL_SECONDS: '12' }), stamp = Date.now(); s.send('login'); const on = await s.wait('online'); await sleep(500); s.send('open general-chat-team'); await until(async () => (await s.ask('last general-chat-team', 'last')).n > 1);
  for (const x of ['say general-chat-team trial ' + stamp, 'read bree.ashford', 'hide bree.ashford', 'find-people bre', 'avatars alex.ashford']) s.send(x); await sleep(3000);
  const l = (await get(bot, 'channels.history?roomName=general-chat-team&count=20')).messages; s.check('a trial sends nothing and marks nothing', !l.some(m => m.msg.includes('trial ' + stamp)) && (await s.ask('marks bree.ashford', 'marks')).unread > 0 && !(await s.ask('outbox general-chat-team', 'outbox')).list.length);
  const over = await s.wait('stopped', 15_000); s.check('it ends by itself', /trial is over/.test(over?.why) && Math.abs(over.t - on.t - 12_000) < 3000, over && `after ${((over.t - on.t) / 1000).toFixed(1)} s`);
  s.check('and ends the login on the server', await until(() => s.p.log.some(e => e.path === 'logout' && e.status === 200))); s.check('and the live connection', await until(() => !s.p.connected()));
  const t = Date.now(); for (const x of ['resume', 'open it-help', 'older general-chat-team', 'avatars bree.ashford', 'login']) s.send(x); await sleep(4000); s.check('after that nothing brings it back', s.p.count(t) === 0, s.p.log.filter(e => e.t >= t).map(e => e.path).join(' '));
  const paths = [...new Set(s.p.log.map(e => e.path.replace(/^(.avatar).*/, '$1')))], reads = ['login', 'websocket', 'subscriptions.get', 'rooms.get', 'users.presence', 'settings.public', 'me', 'method.call/loadHistory', '/avatar', 'logout'];
  s.check('it only asked for what it reads', paths.every(p => reads.includes(p)), `${s.p.log.length} requests: ${paths.join(' ')}`); s.check('and changed nothing over the live connection', !/sendMessage|updateMessage|readMessages|unreadMessages|hideRoom|spotlight|createDirect/.test(fs.readFileSync(path.join(s.data, 'requests.log'), 'utf8'))); await s.end();
};
const threads = async (bot, me, admin) => {
  const room = await quiet(bot, 'threads'), post = async (text, extra = {}) => (await api(bot, 'chat.postMessage', { roomId: room.id, text, ...extra })).message._id;
  const s = await start('threads', 3232);
  try {
    const old = await post('an old question'), early = await post('early answer', { tmid: old }), doomed = await post('an answer that goes away', { tmid: old });
    for (let i = 0; i < 110; i += 10) await Promise.all([...Array(10).keys()].map(j => post(`filler ${i + j}`)));
    const late = await post('late answer', { tmid: old }), first = await post('a new question'), answer = await post('an answer', { tmid: first });
    const local = async id => { let m; do m = await s.ask('message ' + id, 'message'); while (m.id !== id); return m; }, remote = async id => (await get(bot, 'chat.getMessage?msgId=' + id).catch(() => ({}))).message, mine = async body => (await s.ask('last ' + room.name, 'last')).ids[(await s.ask('last ' + room.name, 'last')).bodies.indexOf(body)];
    // Before the server can have answered, which takes 135 ms.
    const soon = async f => { const t = Date.now(); while (Date.now() - t < 100) { if (await f()) return `${Date.now() - t} ms`; await sleep(5); } }, refused = since => s.wait('refused', 8000, since), asks = p => s.p.count(0, e => e.path === p);
    s.send('login'); await s.wait('online'); s.send('open ' + room.name); await until(async () => (await local(answer)).body); await sleep(4500);
    s.check('answers in threads stay after the chat was compared with the server', (await local(answer)).thread === first && (await local(first)).extra?.replies?.[0] === 1);

    s.check('an old thread is not stored yet', !(await local(old)).body && (await local(old)).answers.join() === late); const n = (await s.ask('last ' + room.name, 'last')).n;
    await api(bot, 'chat.delete', { roomId: room.id, msgId: doomed }); s.send('thread ' + old); await until(async () => (await local(old)).body);
    s.check('opening it fetches its first message and all answers', (await local(old)).answers.join() === [early, late].join()); s.check('without making a hole in the chat', (await s.ask('last ' + room.name, 'last')).n === n);
    s.send('thread'); s.send('thread ' + old); await sleep(1000); s.check('opening it again asks for nothing', asks('chat.getThreadMessages') === 1 && asks('chat.getMessage') === 1); s.check('the settings are asked for once', asks('settings.public') === 1);

    s.send(`reply ${room.name} ${first} my answer`); const replied = await until(() => mine('my answer')); s.check('an answer lands in its thread', (await remote(replied))?.tmid === first && await until(async () => (await local(first)).extra.replies?.[0] === 2));
    s.send(`quote ${room.name} ${first} about this`); const quoting = await until(() => mine('about this')), q = await remote(quoting);
    s.check('a quote reaches the server as one', q?.attachments?.[0]?.message_link?.endsWith('?msg=' + first) && q.attachments[0].text === 'a new question'); s.check('and shows without its link here', (await local(quoting)).extra?.cards?.[0]?.quoted === first);

    let t = Date.now(); s.send(`react ${first} :tada: on`); const own = async (id, on) => JSON.stringify((await local(id)).extra?.reactions ?? []).includes(env.TESTER_USERNAME) === on; const quick = await soon(() => own(first, true));
    s.check('a reaction shows at once', quick, quick); s.check('and reaches the server', await until(async () => (await remote(first))?.reactions?.[':tada:']?.usernames?.includes(env.TESTER_USERNAME)));
    s.send(`react ${first} :tada: off`); s.check('and can be taken back', await until(async () => !(await remote(first)).reactions && await own(first, false)));
    t = Date.now(); s.send(`react ${first} :no-such-emoji: on`); const no = await refused(t); s.check('a refused reaction disappears again', no && await own(first, false), no?.why);

    s.send(`edit ${quoting} about that`); s.check('an edit shows at once', await soon(async () => (await local(quoting)).body === 'about that')); const edited = await until(async () => { const m = await remote(quoting); return m?.editedAt && m; });
    s.check('and reaches the server with its quote', edited?.msg.endsWith('about that') && edited.attachments?.[0]?.text === 'a new question' && await until(async () => { const m = await local(quoting); return m.body === 'about that' && m.extra.cards[0]?.quoted === first; }));
    t = Date.now(); s.send(`edit ${first} not mine`); const e = await refused(t); s.check('an edit of someone else\'s message is undone', e && (await local(first)).body === 'a new question' && (await remote(first)).msg === 'a new question', e?.why);
    s.send('delete ' + quoting); s.check('deleting works here at once and on the server', await soon(async () => !(await local(quoting)).body) && await until(async () => !(await remote(quoting))) && !(await local(quoting)).body);
    t = Date.now(); s.send('delete ' + first); const d = await refused(t); s.check('and is undone when it is not allowed', d && (await local(first)).body === 'a new question', d?.why);

    const stranger = 'stranger' + Date.now(), { user } = await api(admin, 'users.create', { username: stranger, name: 'Xanthippe Example', email: stranger + '@example.com', password: 'x' + Math.random(), verified: true });
    try {
      s.check('someone new is not known here', !(await s.ask('people xanth', 'known')).list.includes(stranger)); s.send('find-people xanth'); await s.wait('people');
      s.check('but found on the server', (await s.ask('people xanth', 'known')).list.includes(stranger)); s.send('direct ' + stranger); const chat = await s.wait('direct');
      s.check('and a direct chat with them can be started', chat && await until(async () => { const m = await s.ask('marks ' + stranger, 'marks').catch(() => null); return m; }));
      // In direct chats the server's answer comes without the quote, and the quote a moment later.
      s.send('say ' + stranger + ' my own words'); const said = async body => { const l = await s.ask('last ' + stranger, 'last'); return l.ids?.[l.bodies.indexOf(body)]; }, own = await until(() => said('my own words'));
      s.send(`quote ${stranger} ${own} and more of them`); const more = await until(() => said('and more of them')); s.check('a quote of my own message shows in a direct chat', more && (await local(more)).extra?.cards?.[0]?.quoted === own);
      const hidden = async () => (await s.ask('hidden', 'hidden')).list.includes(room.name), listed = async () => (await get(me, 'subscriptions.getOne?roomId=' + room.id)).subscription.open;
      s.send('hide ' + room.name); s.check('hiding a chat works here at once and on the server', await soon(hidden) && await until(async () => !(await listed()))); await post('is anybody here?'); s.check('a new message brings it back', await until(async () => !(await hidden())) && await listed());
      s.send('hide ' + room.name); await until(async () => !(await listed())); s.send('show ' + room.name); s.check('and so does opening it', await soon(async () => !(await hidden())) && await until(listed));
      t = Date.now(); s.send('direct nobody-at-all' + Date.now()); const none = await refused(t); s.check('a chat with nobody is refused', none, none?.why);
    } finally { await api(admin, 'users.delete', { userId: user._id }); }

    await post('one more answer', { tmid: first }); const sub = async () => (await get(me, 'subscriptions.getOne?roomId=' + room.id)).subscription; await until(async () => (await sub()).tunread?.length);
    s.send('read ' + room.name); s.check('reading a chat also reads its threads', await until(async () => { const x = await sub(); return !x.alert && !x.tunread?.length; }));
    const types = await require('./typing.js')({ t: bot.t, name: 'alex.ashford' }), typing = (on, thread) => s.wait(e => e.e === 'typing' && e.rid === room.id && e.on === on && e.thread === thread && e.who === 'alex.ashford', 3000, t);
    t = Date.now(); await types.says(room.id, true); const began = await typing(true, null); t = Date.now(); await types.says(room.id, false); s.check('we hear who is writing in the open chat, and when they stop', began && await typing(false, null)); t = Date.now(); await types.says(room.id, true, first); s.check('and in which thread', await typing(true, first));
    // Two chats side by side.
    const two = await quiet(bot, 'beside'), hears = async (id, on) => { t = Date.now(); await types.says(id, on); return s.wait(e => e.e === 'typing' && e.rid === id && e.on === on, 3000, t); };
    try {
      await until(async () => s.ask('marks ' + two.name, 'marks').catch(() => null)); s.send(`open ${room.name} ${two.name}`); s.check('two open chats: both have their messages', await until(async () => (await s.ask('last ' + two.name, 'last')).bodies?.includes('first')));
      await sleep(3500); /* we listen once a chat has been open for 2 s */ s.check('two open chats: we hear who is writing in both', await hears(room.id, true) && await hears(two.id, true) && await hears(room.id, false) && await hears(two.id, false));
      s.send('open ' + two.name); await sleep(3500); s.check('two open chats: and after closing one only in the other', await hears(two.id, true) && !(await hears(room.id, true)));
    } finally { await two.end(); }
    types.end();
    s.p.set('down'); await s.wait('offline', 5000, Date.now() - 1000); t = Date.now(); s.send(`react ${first} :tada: on`); s.check('nothing changes while offline', await refused(t) && await own(first, false));
  } finally { await s.end(); await room.end(); }
};
// Pictures and downloads. Two runs one after the other, because one minute allows only 20 files.
const files = async (bot, admin) => {
  const stamp = Date.now(), made = [];
  const channel = async (a, name, members) => { const id = (await api(a, 'channels.create', { name: `${name}-${stamp}`, members })).channel._id; made.push([a, id]); return id; };
  try {
    const rid = await channel(bot, 'files', [env.TESTER_USERNAME]), secret = await channel(admin, 'files-secret', []);
    const put = async (a, room, name, type, bytes) => { const x = (await samples.upload(a, room, name, type, bytes)).attachments[0]; return { thumb: x.image_url, path: x.title_link, bytes }; };
    const pics = []; for (let i = 0; i < 30; i += 5) pics.push(...await Promise.all([0, 1, 2, 3, 4].map(j => put(bot, rid, `picture ${i + j}.png`, 'image/png', samples.png(500, 380, i + j)))));
    const big = await put(bot, rid, 'big file.bin', 'application/octet-stream', require('crypto').randomBytes(3_000_000));
    const fake = await put(bot, rid, 'not really.png', 'text/plain', Buffer.from('<svg xmlns="http://www.w3.org/2000/svg"/>'));
    const hidden = await put(admin, secret, 'hidden.png', 'image/png', samples.png(600, 400, 7));
    const thumbs = pics.map(p => p.thumb ?? p.path), id = p => p.split('/')[2];
    const asked = (s, p, since = 0) => s.p.count(since, e => e.path === p), fileAsks = (s, since = 0) => s.p.log.filter(e => e.t >= since && e.path.startsWith('/file-upload/'));
    const stored = (s, p) => peek.read(s.data, 'picture', id(p)), atOnce = list => Math.max(0, ...list.map(e => list.filter(x => x.t <= e.t && !(x.done <= e.t)).length));
    const pictured = (s, p, since = 0, ms = 10_000) => s.wait(e => e.e === 'picture' && e.id === id(p), ms, since);
    const download = (s, folder, p, name, since = Date.now()) => { s.send(`download ${folder}|${p}|${name}`); return s.wait(e => (e.e === 'downloaded' || e.e === 'download-failed') && e.path === p, 20_000, since); };
    const folder = () => fs.mkdtempSync(path.join(os.tmpdir(), 'rocketoxide-downloads-'));
    const done = async s => { const log = fs.readFileSync(path.join(s.data, 'requests.log'), 'utf8'); s.check('the log names no file', /Z file 200 \d+ms [1-9]\d*B/.test(log) && !/file-upload|hidden|\.png|\.bin|big file/.test(log)); await s.end(); };

    // ---- first run: pictures, the limits, two downloads and logging out
    let s = await start('files', 3231); s.send('login'); await s.wait('online');
    let t = Date.now(); s.send('pictures ' + thumbs.slice(0, 12).join(' ')); s.send('pictures ' + thumbs.slice(12, 16).join(' '));
    for (const p of thumbs.slice(12, 16)) await pictured(s, p, t);
    await sleep(700); const dropped = thumbs.slice(0, 12).filter(p => asked(s, p)).length;
    s.check('a list replaced at once drops what was not asked for', dropped <= 2 && thumbs.slice(12, 16).every(p => asked(s, p) === 1), `${dropped} of the 12 dropped ones were already on their way`);
    const same = async p => Buffer.from(await (await fetch('http://127.0.0.1:3000' + p, { headers: { 'X-Auth-Token': me.t, 'X-User-Id': me.u } })).arrayBuffer()).equals(stored(s, p) ?? Buffer.alloc(0));
    const me = await login(env.TESTER_USERNAME, env.TESTER_PASS);
    s.check('pictures arrive as the thumbnails on the server', pics[0].thumb && (await Promise.all(thumbs.slice(12, 16).map(same))).every(Boolean));
    const before = fileAsks(s).length; t = Date.now(); s.send('pictures ' + thumbs.slice(12, 16).join(' ')); await sleep(1000); s.check('a stored picture is not asked for again', fileAsks(s).length === before && !s.events.some(e => e.e === 'picture' && e.t >= t));
    s.send('pictures ' + thumbs.join(' ')); await until(() => fileAsks(s).length >= 18, 20_000); await sleep(3000);
    s.check('pictures stop at 18 in a minute', fileAsks(s).length === 18, `${fileAsks(s).length} asked for`);
    const out = folder(); t = Date.now(); const first = await download(s, out, big.path, 'big file.bin'), pause = await sleep(20), second = await download(s, out, big.path, 'big file.bin', Date.now());
    s.check('and leave room for a download', first?.e === 'downloaded' && second?.e === 'downloaded', first && `after ${first.t - t} ms`);
    s.check('a download equals the original', first?.file && fs.readFileSync(first.file).equals(big.bytes));
    s.check('and is marked as from the internet', first?.file && fs.readFileSync(first.file + ':Zone.Identifier', 'utf8') === '[ZoneTransfer]\r\nZoneId=3\r\n');
    s.check('the second one gets (2)', path.basename(second?.file ?? '') === 'big file (2).bin' && fs.readdirSync(out).length === 2, fs.readdirSync(out).join(', '));
    await sleep(500); const all = fileAsks(s); s.check('never more than 2 files at once or 20 a minute', atOnce(all) === 2 && all.length === 20, `${atOnce(all)} at once, ${all.length} in the minute`);
    t = Date.now(); s.send('logout'); await s.wait('logged-out', 10_000, t); s.check('logging out deletes the pictures', fs.readdirSync(path.join(s.data, 'pictures')).length === 0);
    await done(s); fs.rmSync(out, { recursive: true, force: true });

    // ---- second run: refusals, a slow and a cut download, server errors
    s = await start('files', 3231); s.send('login'); await s.wait('online');
    const twice = async (p, why) => { const t = Date.now(); s.send('pictures ' + p); const e = await pictured(s, p, t); s.send('pictures'); s.send('pictures ' + p); await sleep(600); return { ok: why.test(e?.error) && asked(s, p) === 1 && stored(s, p) === null, detail: e?.error }; };
    let r = await twice(hidden.path, /does not let you/); s.check('a file of a chat I am not in is refused, and not asked for again', r.ok, r.detail);
    r = await twice(fake.path, /not a picture/); s.check('what is not a picture is not kept', r.ok, r.detail);
    s.p.shape = ({ a }) => { a.writeHead(302, { location: 'http://other.invalid/x' }); a.end(); return true; };
    r = await twice(thumbs[0], /another address/); s.check('a redirect is not followed', r.ok, r.detail);
    s.p.shape = ({ a, body }) => { a.writeHead(200, { 'content-length': 11_000_000 }); a.write(body); return true; };
    r = await twice(thumbs[1], /too large/); s.check('a too large picture is given up on', r.ok, r.detail);
    s.p.shape = null; const to = folder();
    const own = () => s.p.log.filter(e => e.path === 'me').length, mine = own(); let n = fileAsks(s).length, e = await download(s, to, '/file-upload/../api/v1/me', 'x'); s.check('an address outside the files is never asked for', e?.e === 'download-failed' && fileAsks(s).length === n && own() === mine, e?.why);
    // 400 KB a second, so a little over 7 seconds.
    s.p.shape = ({ a, body, headers }) => { a.writeHead(200, headers); let at = 0; const k = setInterval(() => { a.write(body.subarray(at, at += 40_000)); if (at >= body.length) { clearInterval(k); a.end(); } }, 100); a.on('close', () => clearInterval(k)); return true; };
    t = Date.now(); const slow = download(s, to, big.path, 'CON', t); await s.wait(x => x.e === 'download' && x.received > 0, 10_000, t);
    const o = Date.now(); s.send('open support-help'); const opened = await until(async () => (await s.ask('last support-help', 'last')).n > 1, 8000);
    s.check('opening a chat stays quick during a slow download', opened && !s.events.some(x => x.e === 'downloaded'), `${Date.now() - o} ms`);
    e = await slow; const told = s.events.filter(x => x.e === 'download' && x.t >= t && x.received > 0);
    s.check('progress is told at most 5 times a second', told.length > 5 && told.length <= (e.t - t) / 200 + 1 && told.at(-1).total === big.bytes.length, `${told.length} times in ${((e.t - t) / 1000).toFixed(1)} s`);
    s.check('a reserved name is changed', path.basename(e?.file ?? '') === '_CON' && fs.readFileSync(e.file).equals(big.bytes), path.basename(e?.file ?? e?.why));
    s.p.shape = ({ a, body, headers }) => { a.writeHead(200, headers); a.write(body.subarray(0, body.length >> 1)); setTimeout(() => a.socket.destroy(), 500); return true; };
    const cut = folder(); e = await download(s, cut, big.path, 'cut.bin'); s.check('a cut connection reports a failure and leaves nothing', e?.e === 'download-failed' && /connection was lost/.test(e.why) && fs.readdirSync(cut).length === 0, e?.why);
    s.p.shape = null; await sleep(300);
    s.p.set('error'); t = Date.now(); s.send('pictures ' + thumbs.slice(2, 8).join(' ')); const stop = await s.wait('stopped', 20_000, t); await sleep(500);
    n = s.p.count(t, x => x.status === 503); s.check('server errors stop the files', stop && n <= 4, `after ${n} requests`);
    const q = Date.now(); e = await download(s, to, big.path, 'later.bin'); await sleep(2000); s.check('and then nothing is asked, downloads included', e?.e === 'download-failed' && s.p.count(q, x => x.path !== 'websocket') === 0, e?.why);
    s.p.set('ok'); await done(s); for (const d of [to, cut]) fs.rmSync(d, { recursive: true, force: true });
  } finally {
    for (const [a, roomId] of made) await api(a, 'channels.delete', { roomId }).catch(() => {});
  }
};
// Sending files. One app after another, because one minute allows only 5 per app.
const uploads = async (bot, admin) => {
  const crypto = require('crypto'), room = await quiet(bot, 'uploads'), made = fs.mkdtempSync(path.join(os.tmpdir(), 'rocketoxide-uploads-')), me = await login(env.TESTER_USERNAME, env.TESTER_PASS);
  const write = (name, bytes) => { const file = path.join(made, name); fs.writeFileSync(file, bytes); return file; };
  const small = write('small.bin', crypto.randomBytes(200_000)), large = write('large.bin', crypto.randomBytes(16_000_000)), greek = write('greek.txt', 'Καλημέρα'), picture = write('picture.png', samples.png(900, 600, 3));
  const onServer = async () => (await get(bot, `channels.history?roomId=${room.id}&count=100&showThreadMessages=true`)).messages.filter(m => !m.t).reverse();
  const posted = async text => (await onServer()).find(m => m.msg === text);
  const bytes = async m => Buffer.from(await (await fetch('http://127.0.0.1:3000' + encodeURI(m.attachments[0].title_link), { headers: { 'X-Auth-Token': me.t, 'X-User-Id': me.u, ...elsewhere() } })).arrayBuffer());
  let key = 0, names = [];
  const send = (s, file, { text = '', thread = '', name = path.basename(file) } = {}) => { const k = ++key; names.push(name, path.basename(file)); s.send(`upload ${k}|${room.name}|${thread}|${name}|${file}|${text}`); return k; };
  const end = (s, k, ms = 20_000) => s.wait(e => (e.e === 'uploaded' || e.e === 'upload-failed') && e.key === k, ms);
  const started = (s, k) => s.wait(e => e.e === 'upload' && e.key === k && e.sent > 0, 10_000);
  const asked = (s, since = 0) => s.p.count(since, e => e.path.startsWith('rooms.media'));
  const ready = async (who, extra) => { const s = await start(who, 3233, extra); s.send('login'); await s.wait('online'); s.send('open ' + room.name); await until(async () => (await s.ask('last ' + room.name, 'last')).n > 0); await until(() => s.p.log.some(x => x.path === 'settings.public' && x.done)); await sleep(200); return s; };
  const done = async s => {
    const log = fs.readFileSync(path.join(s.data, 'requests.log'), 'utf8'); s.check('the log names no file, text or id', !names.some(n => log.includes(n)) && !/Καλημέρα|with its text|rooms\.media\S*\//.test(log) && !log.includes(room.id));
    s.check('every upload ends exactly once', [...new Set(s.events.filter(e => e.key).map(e => e.key))].every(k => s.events.filter(e => e.key === k && (e.e === 'uploaded' || e.e === 'upload-failed')).length === 1));
    await s.end();
  };
  let s;
  try {
    // ---- what arrives
    s = await ready('uploads');
    let k = send(s, small, { text: 'with its text\\nand a second line' }), e = await end(s, k), m = await posted('with its text\nand a second line');
    s.check('a file arrives byte for byte, with its text', e?.e === 'uploaded' && m && (await bytes(m)).equals(fs.readFileSync(small)), e?.why);
    s.check('and shows here without waiting', m && (await s.ask('message ' + m._id, 'message')).body === m.msg);
    s.check('with its size told in advance', s.p.log.find(x => x.path.startsWith('rooms.media/'))?.length > 200_000);
    const first = (await onServer())[0]; k = send(s, greek, { thread: first._id, name: 'Τιμοκατάλογος "νέος" 2026.txt' }); e = await end(s, k);
    m = (await onServer()).find(x => x.tmid === first._id);
    s.check('a file goes into a thread, without a text', e?.e === 'uploaded' && m?.msg === '', e?.why);
    s.check('a Greek name arrives intact, without its quotes', m?.file?.name === 'Τιμοκατάλογος _νέος_ 2026.txt' && m.file.type === 'text/plain', m?.file?.name);
    k = send(s, 'paste:' + picture, { name: 'pasted.png' }); e = await end(s, k); m = (await onServer()).at(-1);
    s.check('a pasted picture arrives and gets a thumbnail', e?.e === 'uploaded' && m?.attachments?.[0]?.image_url !== m?.attachments?.[0]?.title_link && (await bytes(m)).equals(fs.readFileSync(picture)), m?.attachments?.[0]?.image_url);
    // 2.5 MB a second, so about 6 seconds.
    s.p.throttle = 2_500_000; let t = Date.now(); k = send(s, large, { text: 'slowly' }); const next = send(s, small, { text: 'after the slow one' }); await started(s, k);
    const o = Date.now(); s.send('open support-help'); const opened = await until(async () => (await s.ask('last support-help', 'last')).n > 1, 8000);
    s.check('opening a chat stays quick during a slow upload', opened && !s.events.some(x => x.e === 'uploaded' && x.key === k), `${Date.now() - o} ms`);
    e = await end(s, k); const told = s.events.filter(x => x.e === 'upload' && x.key === k);
    s.check('progress is told at most 5 times a second, up to the total', e?.e === 'uploaded' && told.length >= 3 && told.length <= (e.t - t) / 200 + 1 && told.at(-1).sent === 16_000_000 && told.every((x, i) => !i || x.sent >= told[i - 1].sent), `${told.length} times in ${((e.t - t) / 1000).toFixed(1)} s`);
    s.p.throttle = 0; const second = await end(s, next); s.check('the next one waits its turn', second?.e === 'uploaded' && s.events.find(x => x.e === 'upload' && x.key === next)?.t >= e.t && (await onServer()).slice(-2).map(x => x.msg).join() === 'slowly,after the slow one');
    await done(s);

    // ---- what is refused, cancelled or cut off
    s = await ready('uploads');
    t = Date.now(); const too = write('too large.bin', ''); fs.truncateSync(too, 104_857_601);
    for (const [what, file, why] of [['a too large file', too, /larger than the server allows \(100 MB\)/], ['an empty file', write('empty.txt', ''), /empty/], ['a folder', made, /ordinary files/], ['NUL', 'NUL', /ordinary files/], ['a missing file', path.join(made, 'not there'), /could not be opened/]]) {
      e = await end(s, send(s, file, { name: 'refused.bin' }), 3000); s.check(`${what} is refused`, why.test(e?.why), e?.why);
    }
    s.check('all without a request', asked(s) === 0, `${asked(s)} requests`);
    let n = (await onServer()).length; s.p.throttle = 1_000_000; k = send(s, large, { text: 'cancelled one' }); const waiting = send(s, small, { text: 'never sent' }), after = send(s, small, { text: 'after the cancel' });
    await started(s, k); s.send('cancel ' + waiting); t = Date.now(); s.send('cancel ' + k); e = await end(s, k, 3000); const w = await end(s, waiting, 3000);
    s.check('cancel stops a running and a waiting upload', e?.why === 'Cancelled.' && w?.why === 'Cancelled.' && e.t - t < 1000);
    s.p.throttle = 0; e = await end(s, after); await sleep(500); s.check('and the next one still goes out', e?.e === 'uploaded' && (await onServer()).length === n + 1 && await posted('after the cancel'), e?.why);
    s.p.cut = 1_000_000; n = (await onServer()).length; e = await end(s, send(s, large, { text: 'cut off' })); await sleep(1500);
    s.check('a cut connection fails and nothing is posted', e?.e === 'upload-failed' && /was not sent/.test(e.why) && (await onServer()).length === n, e?.why);
    s.p.cut = 0;
    // Only the live connection goes. The file has its own.
    s.p.throttle = 2_000_000; k = send(s, large, { text: 'the live connection dropped' }); const queued = send(s, small, { text: 'was waiting' }); await started(s, k); t = Date.now(); s.p.dropLive();
    e = await end(s, queued, 3000); s.check('a waiting upload fails when the live connection drops', /connection was lost/.test(e?.why), e?.why);
    e = await end(s, k); s.check('the running one still arrives', e?.e === 'uploaded' && await posted('the live connection dropped') && !await posted('was waiting'), e?.why);
    await s.wait('online', 20_000, t); await done(s);

    // ---- logging out, read-only, too many requests and server errors
    s = await ready('uploads'); s.p.throttle = 1_000_000; n = (await onServer()).length; k = send(s, large, { text: 'logged out' }); const behind = send(s, small); await started(s, k); s.send('logout');
    e = await end(s, k, 5000); const b = await end(s, behind, 5000); s.check('logging out stops all uploads', /logged out.*was not sent/.test(e?.why) && /logged out/.test(b?.why), e?.why);
    s.p.throttle = 0; await sleep(1000); s.check('and nothing is posted', (await onServer()).length === n); await done(s);
    // The second step gets no answer. By then the message may be there, so it can't be called back.
    s = await ready('uploads'); s.p.hold = '/api/v1/rooms.mediaConfirm/'; k = send(s, small); await until(() => s.p.count(0, x => x.path.startsWith('rooms.mediaConfirm')));
    s.send('cancel ' + k); await sleep(500); s.check('too late to cancel once the message is asked for', !s.events.some(x => x.key === k && x.e !== 'upload' && x.e !== 'upload-waiting'));
    s.send('logout'); e = await end(s, k, 5000); s.check('logging out then says it may have been sent', /may or may not have been sent/.test(e?.why), e?.why); s.p.hold = null; await done(s);
    s = await ready('uploads', { RO_READ_ONLY: '1' }); e = await end(s, send(s, small), 3000); await sleep(500); s.check('read-only sends nothing', /read-only/.test(e?.why) && asked(s) === 0, e?.why); await done(s);
    s = await ready('uploads'); s.p.set('limit'); e = await end(s, send(s, small)); s.check('"too many requests" is said, and not tried again', /slow down.*was not sent/.test(e?.why) && asked(s) === 1, e?.why); s.p.set('ok'); await done(s);
    s = await ready('uploads');
    // An answer to an earlier request would start the count of errors again.
    await until(() => s.p.log.every(x => x.path === 'websocket' || x.done)); await sleep(1000); s.p.set('error'); t = Date.now(); const all = [1, 2, 3, 4].map(() => send(s, small)), ends = await Promise.all(all.map(x => end(s, x, 30_000)));
    s.check('server errors stop everything', ends.every(x => x?.e === 'upload-failed') && await s.wait('stopped', 2000, t) && asked(s, t) <= 3, `${asked(s, t)} requests, then: ${ends.at(-1)?.why}`);
    const q = Date.now(); e = await end(s, send(s, small), 3000); await sleep(1000); s.check('and then nothing more is sent', e?.e === 'upload-failed' && s.p.count(q, x => x.path !== 'websocket') === 0, e?.why); s.p.set('ok'); await done(s);
  } finally { await room.end(); fs.rmSync(made, { recursive: true, force: true }); }
};
// Profile photos, of users and channels made for this part.
const avatars = async (bot, admin) => {
  const { png, call } = samples, stamp = Date.now(), data = fs.mkdtempSync(path.join(os.tmpdir(), 'rocketoxide-test-')), folder = path.join(data, 'avatars'), made = [], rooms = [];
  const user = async name => { const username = `${name}-${stamp}`, { user } = await api(admin, 'users.create', { username, name: username, email: username + '@example.com', password: 'x' + Math.random(), verified: true }); made.push(user._id); return { name: username, id: user._id }; };
  const give = async (who, seed) => { const form = new FormData(); form.append('userId', who.id); form.append('image', new Blob([png(300, 200, seed)], { type: 'image/png' }), 'photo.png'); await call(admin, 'users.setAvatar', form); };
  const stored = (letter, name) => peek.read(data, letter === 'u' ? 'person' : 'room', name);
  const photo = b => b?.length > 100 && b.subarray(1, 4).toString() !== 'svg', none = b => b?.length === 0;
  const asked = (s, name, since = 0) => s.p.count(since, e => e.path === name), all = (s, since = 0) => s.p.log.filter(e => e.t >= since && e.path.startsWith('/avatar/'));
  const ready = async () => { const s = await start('avatars', 3217, { RO_DATA: data }); s.send('login'); await s.wait('online'); await s.wait('statuses'); return s; };
  try {
    const ann = await user('photo-ann'), bo = await user('photo-bo'), decked = await quiet(bot, 'decked'), plain = await quiet(bot, 'plain'); rooms.push(decked, plain);
    await give(ann, 1); await api(admin, 'rooms.saveRoomSettings', { rid: decked.id, roomAvatar: 'data:image/png;base64,' + png(200, 200, 3).toString('base64') });
    const list = `avatars ${ann.name} ${bo.name} #${decked.name} #${plain.name}`, paths = [`/avatar/${ann.name}`, `/avatar/${bo.name}`, `/avatar/room/${decked.id}`];
    let s = await ready(); s.send(list); await until(() => stored('u', bo.name) && stored('u', ann.name) && stored('r', decked.id), 20_000); await sleep(1500);
    s.check('a person\'s photo and a channel\'s are fetched once', photo(stored('u', ann.name)) && photo(stored('r', decked.id)) && asked(s, paths[0]) === 1 && asked(s, paths[2]) === 1 && s.events.some(e => e.e === 'avatar' && e.person === ann.name) && s.events.some(e => e.e === 'avatar' && e.room === decked.id));
    s.check('someone without one costs one request, and no drawing is kept', asked(s, paths[1]) === 1 && none(stored('u', bo.name)), `${asked(s, paths[1])} requests, ${stored('u', bo.name)?.length} bytes`);
    s.check('a channel known to have none costs no request', asked(s, `/avatar/room/${plain.id}`) === 0 && none(stored('r', plain.id)));
    s.check('the login is in no address', all(s).length === 3 && all(s).every(e => !/[?]|rc_/.test(e.url)), all(s).map(e => e.url.replace(/[0-9a-zA-Z_-]{30,}/, '…')).join(' '));
    s.send('avatars'); s.send(list); await sleep(1500); s.check('coming back into view asks for nothing', all(s).length === 3, `${all(s).length} requests`); await s.end();

    s = await ready(); let t = Date.now(); s.send(list); await sleep(3000); s.check('a second start asks for nothing', all(s).length === 0, `${all(s).length} requests`);
    t = Date.now(); await call(admin, 'users.resetAvatar', { userId: ann.id });
    s.check('a removed photo goes, without a request', await until(() => none(stored('u', ann.name))) && await s.wait(e => e.e === 'avatar' && e.person === ann.name, 3000, t) && asked(s, paths[0], t) === 0);
    t = Date.now(); await give(bo, 2); s.check('a new photo comes by itself', await until(() => photo(stored('u', bo.name))) && asked(s, paths[1], t) === 1);
    // More strangers at once than a minute allows.
    s.send('avatars ' + Array.from({ length: 70 }, (_, i) => `nobody-${i}-${stamp}`).join(' ')); await until(() => all(s, t).length >= 10, 30_000);
    const o = Date.now(); s.send('open general-chat-team'); const opened = await until(async () => (await s.ask('last general-chat-team', 'last')).n > 1, 8000); s.check('a chat opens quickly while photos wait', opened, `${Date.now() - o} ms`);
    await sleep(Math.max(0, 50_000 - (Date.now() - t))); const sent = all(s); s.check('never more than 60 a minute', sent.length === 60, `${sent.length} in ${((Date.now() - t) / 1000).toFixed(0)} s`);
    s.check('and one at a time', sent.every((e, i) => !i || e.t >= sent[i - 1].done));
    s.send('logout'); s.check('logging out deletes the folder', await until(() => !fs.existsSync(folder))); await sleep(1000); s.check('and it stays deleted', !fs.existsSync(folder)); await s.end();
  } finally {
    for (const r of rooms) await r.end().catch(() => {}); for (const id of made) await api(admin, 'users.delete', { userId: id }).catch(() => {});
    fs.rmSync(data, { recursive: true, force: true });
  }
};
// /giphy on a server without it, as the test server is, and in read-only mode.
const giphy = async bot => {
  const room = await quiet(bot, 'giphy'), stamp = Date.now();
  try {
    let s = await start('giphy', 3277); const commands = () => s.p.log.filter(e => e.path.startsWith('commands.')).map(e => e.path);
    s.send('login'); await s.wait('online'); await until(async () => (await s.ask('last ' + room.name, 'last')).n > 0);
    s.send('giphy'); const has = await s.wait('giphy'); s.send('giphy'); await sleep(1500);
    s.check('the server is asked for its commands once, and has no /giphy', has?.has === false && commands().join() === 'commands.list', commands().join());
    s.send(`gifs ${room.name} zebra${stamp}`); const found = await s.wait('gifs'); s.check('a search says that in plain words', found?.error === 'This server has no /giphy.' && found.n === null, found?.error);
    s.send(`send-gif ${room.name} zebra${stamp}`); const sent = await s.wait('gif-sent'); s.check('and so does sending', sent?.error === 'This server has no /giphy.', sent?.error);
    s.check('the words are not in the request log', !fs.readFileSync(path.join(s.data, 'requests.log'), 'utf8').includes('zebra')); await s.end();
    s = await start('giphy', 3277, { RO_READ_ONLY: '1' }); s.send('login'); await s.wait('online'); s.send('giphy'); s.send(`gifs ${room.name} zebra`); s.send(`send-gif ${room.name} zebra`); await sleep(2000);
    s.check('read-only asks nothing of this', commands().length === 0, commands().join()); await s.end();
  } finally { await room.end(); }
};
(async () => {
  const bot = await login('alex.ashford', env.BOT_PASS), admin = await login(env.ADMIN_USERNAME, env.ADMIN_PASS), t = Date.now();
  const me = await login(env.TESTER_USERNAME, env.TESTER_PASS), only = process.argv.slice(3);
  const all = { normal: () => normal(bot, admin), again: () => again(bot), error: () => trouble('error', 3212), limit: limited, hang: () => trouble('hang', 3215), down: () => outage(bot), writing: () => writing(bot, me), readonly: () => readonly(bot, me), trial: () => trial(bot, me), cold, files: () => files(bot, admin), threads: () => threads(bot, me, admin), uploads: () => uploads(bot, admin), avatars: () => avatars(bot, admin), whole: () => whole(bot), catchup: () => catchup(bot), giphy: () => giphy(bot) };
  await Promise.all(Object.entries(all).filter(([n]) => !only.length || only.includes(n)).map(([n, f]) => f().catch(e => check(n, 'ran to the end', false, e.message))));
  for (const r of results.sort((a, b) => a.who.localeCompare(b.who))) console.log(`${r.ok ? 'ok  ' : 'FAIL'} ${r.who.padEnd(7)} ${r.what}${r.detail !== '' ? `  (${r.detail})` : ''}`);
  const bad = results.filter(r => !r.ok).length; console.log(`\n${results.length - bad} passed, ${bad} failed in ${Math.round((Date.now() - t) / 1000)} s`); process.exit(bad ? 1 : 0);
})();
