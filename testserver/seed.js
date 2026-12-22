// Fills the LOCAL test server with made-up users, chats and messages. Refuses any other host.
const fs = require('fs'), path = require('path'), crypto = require('crypto');
const run = require('util').promisify(require('child_process').execFile); // async, so idle connections are noticed when the server closes them
const BASE = 'http://localhost:3000';
const envFile = path.join(__dirname, '.env');
let envText = fs.readFileSync(envFile, 'utf8');
if (!/^BOT_PASS=/m.test(envText)) { envText += `BOT_PASS=${crypto.randomBytes(12).toString('base64url')}\n`; fs.writeFileSync(envFile, envText); }
const env = Object.fromEntries(envText.split(/\r?\n/).filter(l => /^[A-Z_]+=/.test(l)).map(l => [l.slice(0, l.indexOf('=')), l.slice(l.indexOf('=') + 1)]));

const api = async (auth, method, ep, body) => {
  const r = await fetch(`${BASE}/api/v1/${ep}`, { method, headers: { 'Content-Type': 'application/json', ...(auth && { 'X-Auth-Token': auth.t, 'X-User-Id': auth.u }) }, body: body && JSON.stringify(body) });
  const text = await r.text(); let j; try { j = JSON.parse(text); } catch { throw new Error(`${ep}: HTTP ${r.status} ${text.slice(0, 120)}`); }
  if (j.success === false || j.status === 'error') throw new Error(`${ep}: HTTP ${r.status} ${j.error || j.message}`);
  return j;
};
const login = async (user, password) => { const { data } = await api(null, 'POST', 'login', { user, password }); return { t: data.authToken, u: data.userId }; };
const pool = async (items, n, fn) => { const out = []; let i = 0; await Promise.all(Array.from({ length: n }, async () => { while (i < items.length) { const k = i++; out[k] = await fn(items[k], k); } })); return out; };

const first = 'Alex Bree Casey Dana Eli Frankie Gray Harper Indigo Jules Kit Logan Morgan Noor Oakley Parker Quinn Riley Sage Tatum'.split(' ');
const last = 'Ashford Brook Calder'.split(' ');
const people = last.flatMap(l => first.map(f => ({ name: `${f} ${l}`, username: `${f}.${l}`.toLowerCase() })));
const topics = 'general-chat releases support billing design payments search printers network training reports onboarding security mobile web backend data incidents random holidays'.split(' ');
const channels = topics.flatMap(t => [t + '-team', t + '-help']);
const groups = topics.map(t => t + '-private').concat(['leads', 'project-north', 'project-south', 'project-east', 'project-west']);

(async () => {
  const t0 = Date.now(), lap = m => console.log(`${((Date.now() - t0) / 1000).toFixed(1)}s ${m}`);
  const names = people.map(p => p.username);
  if (!process.argv.includes('--finish')) { // --finish: only the unread messages and the summary
  const admin = await login(env.ADMIN_USERNAME, env.ADMIN_PASS);
  const mk = (p, password) => api(admin, 'POST', 'users.create', { ...p, email: `${p.username}@example.test`, password, verified: true, joinDefaultChannels: false, requirePasswordChange: false });
  await mk({ name: 'Tess Tester', username: env.TESTER_USERNAME }, env.TESTER_PASS);
  await pool(people, 6, p => mk(p, env.BOT_PASS)); lap(`${people.length + 1} users`);
  const members = k => [env.TESTER_USERNAME, ...names.filter((_, i) => (i + k) % 5 === 0)];
  await pool(channels, 6, (name, k) => api(admin, 'POST', 'channels.create', { name, members: members(k) }));
  await pool(groups, 6, (name, k) => api(admin, 'POST', 'groups.create', { name, members: members(k) })); lap(`${channels.length} channels, ${groups.length} private groups`);
  const tester = await login(env.TESTER_USERNAME, env.TESTER_PASS);
  await pool(names.slice(0, 45), 6, username => api(tester, 'POST', 'im.create', { username })); lap('45 direct chats');

  const bulk = `
    const words = 'the plan printer page network update release please check today customer screen payment failed works again test build ticket call folder branch fix deploy report meeting later thanks done waiting address answer phone list login server slow fast'.split(' ');
    let seed = 7; const rnd = n => (seed = (seed * 1103515245 + 12345) % 2147483648) % n;
    const users = db.users.find({ username: { $nin: ['rocket.cat', '${env.ADMIN_USERNAME}'] } }, { username: 1, name: 1 }).toArray(), byName = Object.fromEntries(users.map(u => [u.username, u]));
    const big = { 'general-chat-team': 20000, 'support-help': 3000, 'incidents-team': 3000 }, now = Date.now(); let total = 0;
    db.rocketchat_room.find({ t: { $in: ['c', 'p', 'd'] } }).toArray().forEach((room, k) => {
      const subs = db.rocketchat_subscription.find({ rid: room._id }, { 'u.username': 1 }).toArray().map(s => byName[s.u.username]).filter(Boolean);
      const who = room.t === 'd' ? (room.usernames || []).map(n => byName[n]).filter(Boolean) : subs; if (!who.length) return;
      const n = big[room.name] || 150, end = now - k * 11 * 60000 - 3600000, step = Math.max(60000, Math.floor(90 * 86400000 / n)); let docs = [], lastDoc;
      for (let i = 0; i < n; i++) {
        const u = who[rnd(who.length)], len = 3 + rnd(18), msg = Array.from({ length: len }, () => words[rnd(words.length)]).join(' ') + (i % 97 === 0 ? ' needle' + k + 'x' + i : ''), ts = new Date(end - (n - 1 - i) * step);
        lastDoc = { _id: 'seed' + k.toString(36).padStart(3, '0') + i.toString(36).padStart(10, '0'), rid: room._id, msg, ts, u: { _id: u._id, username: u.username, name: u.name }, urls: [], mentions: [], channels: [], md: [{ type: 'PARAGRAPH', value: [{ type: 'PLAIN_TEXT', value: msg }] }], _updatedAt: ts };
        docs.push(lastDoc); if (docs.length === 2000) { db.rocketchat_message.insertMany(docs, { ordered: false }); docs = []; }
      }
      if (docs.length) db.rocketchat_message.insertMany(docs, { ordered: false });
      total += n; db.rocketchat_room.updateOne({ _id: room._id }, { $set: { lm: lastDoc.ts, lastMessage: lastDoc, _updatedAt: new Date() }, $inc: { msgs: n } });
      db.rocketchat_subscription.updateMany({ rid: room._id }, { $set: { ls: new Date(), open: true, _updatedAt: new Date() } });
    });
    ['online', 'away', 'busy', 'offline'].forEach((status, i) => users.forEach((u, k) => { if (k % 4 === i && u.username !== '${env.TESTER_USERNAME}') db.users.updateOne({ _id: u._id }, { $set: { status, statusConnection: status, statusDefault: 'online' } }); }));
    print(total + ' messages');`;
  const f = path.join(__dirname, 'bulk.tmp.js'); fs.writeFileSync(f, bulk);
  try { await run('docker', ['compose', 'cp', 'bulk.tmp.js', 'mongo:/tmp/bulk.js'], { cwd: __dirname }); lap((await run('docker', ['compose', 'exec', '-T', 'mongo', 'mongosh', 'rocketchat', '--quiet', '--file', '/tmp/bulk.js'], { cwd: __dirname })).stdout.trim()); } finally { fs.unlinkSync(f); }
  }

  // A few real unread messages, sent the normal way.
  const bots = await pool(names.slice(0, 5), 5, n => login(n, env.BOT_PASS));
  await pool(bots, 5, (b, i) => api(b, 'POST', 'chat.postMessage', { channel: '@' + env.TESTER_USERNAME, text: `Unread hello number ${i + 1}` })); lap('5 unread direct messages');
  const tester = await login(env.TESTER_USERNAME, env.TESTER_PASS);
  const [subs, rooms, pres] = await Promise.all([api(tester, 'GET', 'subscriptions.get'), api(tester, 'GET', 'rooms.get'), api(tester, 'GET', 'users.presence')]);
  const count = t => subs.update.filter(s => s.t === t).length;
  console.log({ channels: count('c'), groups: count('p'), direct: count('d'), rooms: rooms.update.length, unread: subs.update.filter(s => s.unread > 0).length, notOffline: pres.users.length });
})().catch(e => { console.error('FAILED', e.message); process.exit(1); });
