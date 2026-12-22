// Adds users to the LOCAL test server that have the same chats and messages as `tester`, so tests that run at the same
// time don't change each other's unread marks and pop-ups. They use tester's password.
// Usage: node add-tester.js engine1 window1    makes both, and writes them into this checkout's .env. Run it once per worktree.
//        node add-tester.js long1              only makes the user. Window scripts use another user with TESTER=long1.
const fs = require('fs'), path = require('path'), { execFileSync } = require('child_process');
const file = path.join(__dirname, '.env'), text = fs.readFileSync(file, 'utf8');
const env = Object.fromEntries(text.split(/\r?\n/).filter(l => /^[A-Z_]+=/.test(l)).map(l => [l.slice(0, l.indexOf('=')), l.slice(l.indexOf('=') + 1)]));
const names = process.argv.slice(2);
if (!names.length || names.length > 2 || !names.every(n => /^[a-z][a-z0-9]{1,20}$/.test(n))) { console.error('Usage: node add-tester.js <user for engine-test> <user for window-test>, or one name'); process.exit(1); }

const elsewhere = () => ({ 'x-real-ip': `10.${[0, 0, 0].map(() => Math.random() * 250 | 0).join('.')}` }); // so that this doesn't use up the limit
const api = async (a, ep, body) => {
  const r = await fetch(`http://127.0.0.1:3000/api/v1/${ep}`, { method: body ? 'POST' : 'GET', headers: { 'Content-Type': 'application/json', ...elsewhere(), ...(a && { 'X-Auth-Token': a.t, 'X-User-Id': a.u }) }, body: body && JSON.stringify(body) });
  const j = await r.json().catch(() => ({})); if (!r.ok || j.success === false) throw new Error(`${ep.split('?')[0]}: HTTP ${r.status} ${j.error || ''}`); return j;
};
const login = async (user, password) => { const { data } = await api(null, 'login', { user, password }); return { t: data.authToken, u: data.userId }; };
const mongo = js => execFileSync('docker', ['compose', 'exec', '-T', 'mongo', 'mongosh', 'rocketchat', '--quiet', '--eval', js], { cwd: __dirname, stdio: ['ignore', 'pipe', 'inherit'] }).toString().trim();

const add = async (name, admin) => {
  if (mongo(`print(db.users.countDocuments({ username: ${JSON.stringify(name)} }))`) !== '0') return console.log(`${name} is already there`);
  await api(admin, 'users.create', { username: name, name: name[0].toUpperCase() + name.slice(1), email: `${name}@example.test`, password: env.TESTER_PASS, verified: true, joinDefaultChannels: false, requirePasswordChange: false });
  const me = await login(name, env.TESTER_PASS);
  const partners = JSON.parse(mongo(`const t = db.users.findOne({ username: 'tester' }); print(JSON.stringify(db.rocketchat_room.find({ t: 'd', uids: t._id }).toArray().map(r => r.usernames.find(u => u !== 'tester')).filter(Boolean)))`));
  for (let i = 0; i < partners.length; i += 6) await Promise.all(partners.slice(i, i + 6).map(username => api(me, 'im.create', { username })));
  // Channels and groups are joined in the database, because joining normally would post "user added" into every one of them.
  console.log(mongo(`
    const from = db.users.findOne({ username: 'tester' }), to = db.users.findOne({ username: ${JSON.stringify(name)} }), now = new Date(), u = { _id: to._id, username: to.username, name: to.name };
    const mine = db.rocketchat_subscription.find({ 'u._id': from._id, t: { $in: ['c', 'p'] } }).toArray().filter(s => !/-\\d{13}(-private)?$/.test(s.name)), rids = mine.map(s => s.rid);
    db.rocketchat_subscription.insertMany(mine.map(s => ({ _id: to.username + s._id, rid: s.rid, t: s.t, name: s.name, fname: s.fname, u, ts: now, ls: now, open: true, alert: false, unread: 0, userMentions: 0, groupMentions: 0, _updatedAt: now })));
    db.rocketchat_room.updateMany({ _id: { $in: rids } }, { $inc: { usersCount: 1 } }); db.users.updateOne({ _id: to._id }, { $addToSet: { __rooms: { $each: rids } } });
    let copied = 0, direct = 0;
    db.rocketchat_room.find({ t: 'd', uids: from._id }).forEach(r => {
      const other = r.uids.find(x => x !== from._id), room = db.rocketchat_room.findOne({ t: 'd', uids: { $all: [to._id, other], $size: 2 } }); if (!other || !room) return;
      const docs = db.rocketchat_message.find({ rid: r._id, _id: /^seed/ }).sort({ ts: 1 }).toArray().map(m => ({ ...m, _id: to.username + m._id, rid: room._id, u: m.u._id === from._id ? u : m.u })); if (!docs.length) return;
      db.rocketchat_message.insertMany(docs, { ordered: false }); copied += docs.length; direct++;
      db.rocketchat_room.updateOne({ _id: room._id }, { $set: { lm: docs.at(-1).ts, lastMessage: docs.at(-1), _updatedAt: now }, $inc: { msgs: docs.length } });
      db.rocketchat_subscription.updateMany({ rid: room._id }, { $set: { ls: now, open: true, _updatedAt: now } });
    });
    print(to.username + ': ' + rids.length + ' channels and groups, ' + direct + ' direct chats, ' + copied + ' messages copied');`));
  // The same five unread messages as tester's, sent the normal way.
  for (const [i, b] of ['alex', 'bree', 'casey', 'dana', 'eli'].entries()) await api(await login(b + '.ashford', env.BOT_PASS), 'chat.postMessage', { channel: '@' + name, text: `Unread hello number ${i + 1}` });
  const subs = (await api(me, 'subscriptions.get')).update; console.log(`${name} sees ${subs.length} chats, ${subs.filter(s => s.unread > 0).length} of them unread`);
};
(async () => {
  const admin = await login(env.ADMIN_USERNAME, env.ADMIN_PASS); for (const n of names) await add(n, admin); if (names.length === 1) return;
  const kept = text.split(/\r?\n/).filter(l => !/^(ENGINE|WINDOW)_USERNAME=/.test(l)).join('\n').trimEnd(); fs.writeFileSync(file, `${kept}\nENGINE_USERNAME=${names[0]}\nWINDOW_USERNAME=${names[1]}\n`); console.log('.env updated');
})().catch(e => { console.error('FAILED', e.message); process.exit(1); });
