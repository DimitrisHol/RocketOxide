// LOCAL test server only: can "tester" see a direct chat between two other people, or a private group they are not in?
const fs = require('fs'), path = require('path'), BASE = 'http://localhost:3000', sleep = ms => new Promise(r => setTimeout(r, ms));
const env = Object.fromEntries(fs.readFileSync(path.join(__dirname, '.env'), 'utf8').split(/\r?\n/).filter(l => /^[A-Z_]+=/.test(l)).map(l => [l.slice(0, l.indexOf('=')), l.slice(l.indexOf('=') + 1)]));
const api = async (a, method, ep, body) => { const r = await fetch(`${BASE}/api/v1/${ep}`, { method, headers: { 'Content-Type': 'application/json', ...(a && { 'X-Auth-Token': a.t, 'X-User-Id': a.u }) }, body: body && JSON.stringify(body) }); const text = await r.text(); let j = null; try { j = JSON.parse(text); } catch {} return { status: r.status, j, text }; };
const login = async (u, p) => { const r = await api(null, 'POST', 'login', { user: u, password: p }); if (!r.j?.data) throw new Error('login HTTP ' + r.status); return { t: r.j.data.authToken, u: r.j.data.userId }; };
(async () => {
  const [me, a, b] = await Promise.all([login(env.TESTER_USERNAME, env.TESTER_PASS), login('bree.brook', env.BOT_PASS), login('casey.brook', env.BOT_PASS)]);
  const stamp = Date.now(), secret = `secret-${stamp}`;
  const dm = (await api(a, 'POST', 'im.create', { username: 'casey.brook' })).j.room, dmId = dm._id || dm.rid;
  const grp = (await api(a, 'POST', 'groups.create', { name: `hidden-${stamp}`, members: ['casey.brook'] })).j.group._id;
  const listen = async (who) => { const got = []; const ws = new WebSocket('ws://localhost:3000/websocket'), send = o => ws.send(JSON.stringify(o)); const answers = {}; let done; const ready = new Promise(r => done = r);
    ws.onopen = () => send({ msg: 'connect', version: '1', support: ['1'] });
    ws.onmessage = e => { const m = JSON.parse(e.data); if (m.msg === 'ping') send({ msg: 'pong' }); if (m.msg === 'connected') send({ msg: 'method', id: 'l', method: 'login', params: [{ resume: who.t }] });
      if (m.msg === 'result') [['all', '__my_messages__'], ['dm', dmId], ['grp', grp]].forEach(([id, p]) => send({ msg: 'sub', id, name: 'stream-room-messages', params: [p, false] }));
      if (m.msg === 'ready') m.subs.forEach(s => answers[s] = 'accepted'); if (m.msg === 'nosub') answers[m.id] = 'refused: ' + (m.error?.error || 'no reason'); if (Object.keys(answers).length === 3) done();
      if (m.msg === 'changed' && m.collection === 'stream-room-messages') got.push(m.fields.args[0].msg); }; await Promise.race([ready, sleep(8000)]); return { got, answers, ws }; };
  const [mine, theirs] = await Promise.all([listen(me), listen(b)]);
  const sent = await Promise.all([api(a, 'POST', 'chat.postMessage', { roomId: dmId, text: secret + '-dm' }), api(a, 'POST', 'chat.postMessage', { roomId: grp, text: secret + '-group' })]); await sleep(1500);
  console.log('messages sent:', sent.map(r => r.status).join(', '));
  console.log('the real recipient received live:', theirs.got.filter(x => x.includes(secret)).length, 'of 2   <- shows the test works');
  console.log('tester received live:            ', mine.got.filter(x => x.includes(secret)).length, 'of 2'); console.log('tester subscribing directly:', mine.answers);
  const load = rid => api(me, 'POST', 'method.call/loadHistory', { message: JSON.stringify({ msg: 'method', id: '1', method: 'loadHistory', params: [rid, null, 50, null, false] }) });
  for (const [n, r] of [['im.history on their DM', await api(me, 'GET', `im.history?roomId=${dmId}`)], ['loadHistory on their DM', await load(dmId)], ['groups.history on hidden group', await api(me, 'GET', `groups.history?roomId=${grp}`)], ['loadHistory on hidden group', await load(grp)]]) console.log(n.padEnd(32), 'HTTP', r.status, '| contains the message:', r.text.includes(secret));
  const lists = await Promise.all([api(me, 'GET', 'rooms.get'), api(me, 'GET', 'subscriptions.get')]); console.log('their chats appear in tester\'s lists:', lists.some(r => r.text.includes(dmId) || r.text.includes(grp)));
  mine.ws.close(); theirs.ws.close(); await api(a, 'POST', 'groups.delete', { roomId: grp });
})().then(() => process.exit(0), e => { console.error('FAILED', e.message); process.exit(1); });
