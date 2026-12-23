// Pretends that someone is writing in a chat on the LOCAL test server, the way the official app says so. Used by the tests.
// typist({ t, u, name }) with a login's token and user id. Then says(rid, on, thread).
module.exports = async ({ t, name }) => {
  const ws = new WebSocket('ws://127.0.0.1:3000/websocket'), send = o => ws.send(JSON.stringify(o)); let n = 0;
  const answers = {}, call = (method, ...params) => new Promise(r => { const id = 'c' + n++; answers[id] = r; send({ msg: 'method', id, method, params }); });
  ws.onmessage = e => { const m = JSON.parse(e.data); if (m.msg === 'ping') send({ msg: 'pong' }); if (m.msg === 'result') answers[m.id]?.(m); };
  await new Promise((r, no) => { ws.onopen = r; ws.onerror = no; }); send({ msg: 'connect', version: '1', support: ['1'] }); await call('login', { resume: t });
  return { says: (rid, on, thread) => call('stream-notify-room', rid + '/user-activity', name, on ? ['user-typing'] : [], thread ? { tmid: thread } : {}), end: () => ws.close() };
};
