// Does reading history mark a chat as read? Checks the three calls the app uses, on the LOCAL test server.
const fs = require('fs'), path = require('path'), sleep = ms => new Promise(r => setTimeout(r, ms));
const env = Object.fromEntries(fs.readFileSync(path.join(__dirname, '.env'), 'utf8').split(/\r?\n/).filter(l => /^[A-Z_]+=/.test(l)).map(l => [l.slice(0, l.indexOf('=')), l.slice(l.indexOf('=') + 1)]));
const api = async (a, m, ep, body) => { const r = await fetch('http://127.0.0.1:3000/api/v1/' + ep, { method: m, headers: { 'Content-Type': 'application/json', ...(a && { 'X-Auth-Token': a.t, 'X-User-Id': a.u }) }, body: body && JSON.stringify(body) }), j = await r.json().catch(() => ({})); if (!r.ok) throw new Error(`${ep.split('?')[0]}: HTTP ${r.status} ${j.error || ''}`); return j; };
const login = async (u, p) => { const { data } = await api(null, 'POST', 'login', { user: u, password: p }); return { t: data.authToken, u: data.userId }; };
(async () => {
  const me = await login(env.TESTER_USERNAME, env.TESTER_PASS), bot = await login('alex.ashford', env.BOT_PASS), name = 'read-check-' + Date.now(), both = { name, members: [env.TESTER_USERNAME] };
  const channel = (await api(bot, 'POST', 'channels.create', both)).channel._id, group = (await api(bot, 'POST', 'groups.create', { ...both, name: name + '-private' })).group._id, direct = (await api(bot, 'POST', 'im.create', { username: env.TESTER_USERNAME })).room._id;
  let bad = 0; const state = async rid => { const { subscription: s } = await api(me, 'GET', 'subscriptions.getOne?roomId=' + rid); return JSON.stringify({ unread: s.unread, mentions: s.userMentions, alert: s.alert, lastRead: s.ls }); };
  for (const [call, rid] of [['channels.history', channel], ['groups.history', group], ['im.history', direct]]) {
    await api(bot, 'POST', 'chat.postMessage', { roomId: rid, text: `@${env.TESTER_USERNAME} read check` }); await sleep(800);
    const before = await state(rid), n = (await api(me, 'GET', `${call}?roomId=${rid}&count=100`)).messages.length; await sleep(1200); const after = await state(rid), ok = before === after && n > 0 && JSON.parse(before).unread > 0; bad += !ok;
    console.log(`${ok ? 'ok  ' : 'FAIL'} ${call.padEnd(17)} ${n} messages read, before ${before}${before === after ? ', unchanged' : ', after ' + after}`);
  }
  await api(bot, 'POST', 'channels.delete', { roomId: channel }).catch(e => console.log('cleanup:', e.message)); await api(bot, 'POST', 'groups.delete', { roomId: group }).catch(e => console.log('cleanup:', e.message)); process.exit(bad ? 1 : 0);
})().catch(e => { console.log('FAILED', e.message); process.exit(1); });
