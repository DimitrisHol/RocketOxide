// Read-mostly check against the LOCAL test server, through the 135 ms delay proxy.
const fs = require('fs'), path = require('path');
const env = Object.fromEntries(fs.readFileSync(path.join(__dirname, '.env'), 'utf8').split(/\r?\n/).filter(l => /^[A-Z_]+=/.test(l)).map(l => [l.slice(0, l.indexOf('=')), l.slice(l.indexOf('=') + 1)]));
const FAR = 'http://localhost:3100', NEAR = 'http://localhost:3000', sleep = ms => new Promise(r => setTimeout(r, ms));
const api = async (base, auth, method, ep, body) => { const t = performance.now(); const r = await fetch(`${base}/api/v1/${ep}`, { method, headers: { 'Content-Type': 'application/json', ...(auth && { 'X-Auth-Token': auth.t, 'X-User-Id': auth.u }) }, body: body && JSON.stringify(body) }); const text = await r.text(); return { status: r.status, ms: Math.round(performance.now() - t), kb: Math.round(text.length / 1024), limit: r.headers.get('x-ratelimit-limit'), left: r.headers.get('x-ratelimit-remaining'), j: (() => { try { return JSON.parse(text); } catch { return null; } })() }; };
const login = async (u, p) => { const r = await api(NEAR, null, 'POST', 'login', { user: u, password: p }); if (!r.j?.data) throw new Error('login failed: HTTP ' + r.status); return { t: r.j.data.authToken, u: r.j.data.userId }; };
const show = (n, r) => console.log(`${n.padEnd(34)} HTTP ${r.status}  ${String(r.ms).padStart(4)} ms  ${String(r.kb).padStart(4)} KB  limit ${r.limit ?? '-'} left ${r.left ?? '-'}`);
(async () => {
  const me = await login(env.TESTER_USERNAME, env.TESTER_PASS), bot = await login('alex.ashford', env.BOT_PASS);
  await api(FAR, me, 'GET', 'me'); // warm connection
  console.log('--- the three lists, with the delay');
  const [subs, rooms, pres] = await Promise.all(['subscriptions.get', 'rooms.get', 'users.presence'].map(e => api(FAR, me, 'GET', e))); show('subscriptions.get', subs); show('rooms.get', rooms); show('users.presence', pres);
  const rid = n => subs.j.update.find(s => s.name === n)?.rid, big = rid('general-chat-team'), other = rid('billing-help'), dm = subs.j.update.find(s => s.t === 'd' && s.name === 'alex.ashford')?.rid;
  console.log('--- opening a chat'); show('channels.history count=50', await api(FAR, me, 'GET', `channels.history?roomId=${big}&count=50`)); show('method.call/loadHistory 50', await api(FAR, me, 'POST', 'method.call/loadHistory', { message: JSON.stringify({ msg: 'method', id: '1', method: 'loadHistory', params: [big, null, 50, null, false] }) })); show('rooms.history (newer servers only)', await api(FAR, me, 'GET', `rooms.history?roomId=${big}&count=50`));
  console.log('--- server search, one chat of 20,000 messages'); show('chat.search "printer screen"', await api(FAR, me, 'GET', `chat.search?roomId=${big}&searchText=${encodeURIComponent('printer screen')}&count=20`));

  console.log('--- live messages over ONE subscription');
  const ws = new WebSocket('ws://localhost:3100/websocket'), got = new Map(), other_events = {}; let ready; const isReady = new Promise(r => ready = r); let n = 0;
  const send = o => ws.send(JSON.stringify(o));
  ws.onopen = () => send({ msg: 'connect', version: '1', support: ['1'] });
  ws.onmessage = e => { const m = JSON.parse(e.data);
    if (m.msg === 'ping') send({ msg: 'pong' });
    if (m.msg === 'connected') send({ msg: 'method', id: 'login', method: 'login', params: [{ resume: me.t }] });
    if (m.msg === 'result' && m.id === 'login') { if (m.error) { console.log('websocket login refused', m.error); process.exit(1); } send({ msg: 'sub', id: 'a', name: 'stream-room-messages', params: ['__my_messages__', false] }); send({ msg: 'sub', id: 'b', name: 'stream-notify-user', params: [`${me.u}/subscriptions-changed`, false] }); send({ msg: 'sub', id: 'c', name: 'stream-notify-logged', params: ['user-status', false] }); }
    if (m.msg === 'ready') { n += m.subs.length; if (n === 3) ready(); }
    if (m.msg === 'nosub') console.log('refused subscription', m.id, m.error?.error);
    if (m.msg === 'changed') { if (m.collection === 'stream-room-messages') { const d = m.fields.args[0]; got.set(d.msg, { at: performance.now(), full: !!(d._id && d.rid && d.u?.username && d.ts) }); } else other_events[m.fields.eventName.replace(me.u, '<me>')] = (other_events[m.fields.eventName.replace(me.u, '<me>')] || 0) + 1; } };
  await Promise.race([isReady, sleep(10000).then(() => { throw new Error('subscriptions not ready'); })]);
  const admin = await login(env.ADMIN_USERNAME, env.ADMIN_PASS), stamp = Date.now(), lone = 'not-joined-' + stamp;
  const created = await api(NEAR, admin, 'POST', 'channels.create', { name: lone });
  const tests = [['channel, not open', bot, null, 'billing-help'], ['direct message', bot, dm, null], ['public channel I never joined', admin, created.j?.channel?._id, null]];
  for (const [label, who, room, name] of tests) { const text = `probe ${label} ${stamp}`, t = performance.now(); const r = await api(NEAR, who, 'POST', 'chat.postMessage', { ...(room ? { roomId: room } : { channel: '#' + name }), text }); await sleep(900); const g = got.get(text); console.log(`${label.padEnd(34)} post HTTP ${r.status}${r.j?.error ? ' ' + r.j.error : ''}  -> ${g ? `arrived ${Math.round(g.at - t)} ms after sending, complete message: ${g.full}` : 'did not arrive'}`); }
  console.log('other live events', other_events); ws.close();
  await api(NEAR, admin, 'POST', 'channels.delete', { roomName: lone });
})().then(() => process.exit(0), e => { console.error('FAILED', e.message); process.exit(1); });
