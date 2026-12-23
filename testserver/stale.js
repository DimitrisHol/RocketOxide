// Does anything on screen stay old? The window only draws the parts that changed, and the driver's commands draw all of it, so the
// window tests can't tell. This photographs the window after a change, has everything drawn again and compares. Needs the LOCAL test server and Python with numpy.
// "OLD" is not always a fault: a scrollbar fades and the count of stored chats goes on by itself. Look at the pictures it saves.
// Usage: node stale.js <exe built with --features driver> <folder made by the "fill" example> <folder for pictures> [port]     ONLY="a chat clicked,typing" for some of it
const fs = require('fs'), os = require('os'), path = require('path'), { spawn } = require('child_process'), { DatabaseSync } = require('node:sqlite');
const { open, sleep, env } = require('./window.js'), proxy = require('./fault-proxy.js'), { call, login, png, upload } = require('./samples.js'), [, , exe, filled, shots, port = 3290] = process.argv;
(async () => {
  const data = fs.mkdtempSync(path.join(os.tmpdir(), 'rocketoxide-stale-')); fs.cpSync(filled, data, { recursive: true }); const db = new DatabaseSync(path.join(data, 'chat.sqlite')); db.exec(`UPDATE meta SET value = 'http://127.0.0.1:${port}' WHERE key = 'server'`); db.close();
  const p = await proxy({ port: +port }), front = path.join(data, 'front'); fs.writeFileSync(front, ''); const w = open(exe, { data, size: '1300x820', extra: { RO_ACTIVE: front, RO_EVENTS: +port + 100 } });
  let py, waiting = [], rest = '', bad = 0, all = 0; const photo = l => new Promise((r, no) => { waiting.push([r, no]); py.stdin.write(l + '\n'); });
  try {
    await sleep(1000); await w.login(`http://127.0.0.1:${port}`); await w.until('id:chat-general-chat-team', 15_000);
    py = spawn('python', [path.join(__dirname, 'photo.py'), w.app.pid]); py.stderr.on('data', d => console.log(String(d))); py.on('exit', () => waiting.splice(0).forEach(x => x[1](new Error('the photographer ended'))));
    py.stdout.on('data', d => { rest += d; const l = rest.split(/\r?\n/); rest = l.pop(); l.forEach(x => waiting.shift()?.[0](x)); }); console.log('photo', await photo('take first'));
    const casey = await login('casey.ashford'), me = await login(env.TESTER_USERNAME, env.TESTER_PASS), stamp = Date.now(), room = async n => (await call(casey, 'channels.create', { name: `stale-${n}-${stamp}`, members: [env.TESTER_USERNAME] })).channel._id;
    const [a, b] = [await room('a'), await room('b')], say = (rid, text, more) => call(casey, 'chat.postMessage', { roomId: rid, text, ...more }).then(r => r.message);
    const first = await say(a, 'the first message'); for (let i = 0; i < 25; i++) await say(a, 'line ' + i); await say(b, 'hello there');
    if (!await w.until(`id:chat-stale-a-${stamp}`, 8000)) throw new Error('the chat did not come'); await w.do(`click id:chat-stale-a-${stamp}`, 'wait 800');
    const input = require('net').connect(+port + 100, '127.0.0.1'); await new Promise((r, no) => input.on('connect', r).on('error', no)); input.setNoDelay(true);
    const send = async (...lines) => { for (const l of lines) { input.write(l + '\n'); await sleep(40); } }, at = async s => { const e = (await w.do('find ' + s)).elements[0]; if (!e) throw new Error('not there: ' + s); return `${Math.round(e.bounds.x + e.bounds.width / 2)} ${Math.round(e.bounds.y + e.bounds.height / 2)}`; };
    const only = process.env.ONLY?.split(','), see = async (name, f, pause = 900) => {
      if (only && !only.includes(name)) { await f(); return sleep(120); }
      await photo('take before'); await f(); await sleep(pause); await photo('take now'); await w.do('wait 0'); await sleep(120); await photo('take redrawn');
      const did = (await photo('compare before now')).split(' ').map(Number), [n, x0, y0, x1, y1] = (await photo('compare now redrawn')).split(' ').map(Number), cursor = x1 - x0 < 5 && y1 - y0 < 45, old = n > 0 && !cursor; all++; bad += old;
      console.log(`${old ? 'OLD ' : 'ok  '} ${name}  changed ${did[0]} px` + (old ? `, then ${n} px at ${x0},${y0} - ${x1},${y1}` : '')); if (old) { const f = name.replace(/\W+/g, '-'); await photo(`save now ${shots}/stale-${f}-now.bmp`); await photo(`save redrawn ${shots}/stale-${f}-redrawn.bmp`); }
    };
    let m; const box = await at('label:Message'), types = await require('./typing.js')({ t: casey.t, name: 'casey.ashford' });
    await see('nothing', async () => {}, 300); await see('a new message here', async () => { m = await say(a, 'a new message'); }); await see('a reaction by someone', () => call(casey, 'chat.react', { messageId: m._id, emoji: ':tada:', shouldReact: true }));
    await see('an edited message', () => call(casey, 'chat.update', { roomId: a, msgId: m._id, text: 'it was changed' })); await see('someone types', () => types.says(a, true), 500); await see('and stops', () => types.says(a, false), 500);
    await see('a message elsewhere', () => say(b, 'look here')); await see('a mention elsewhere', () => say(b, `@${env.TESTER_USERNAME} and here`)); await see('a thread answer', () => say(a, 'in a thread', { tmid: m._id })); await see('a deleted message', () => call(casey, 'chat.delete', { roomId: a, msgId: m._id, asUser: true }));
    await see('a picture arrives', () => upload(casey, a, 'wide.png', 'image/png', png(700, 300, 5), 'look'), 2500); await see('someone goes away', () => call(casey, 'users.setStatus', { status: 'busy' }), 1200); await see('a favourite set elsewhere', () => call(me, 'rooms.favorite', { roomId: a, favorite: true }), 1200);
    await see('typing', () => send(`click ${box}`, 'key h', 'key i')); await see('sending', () => send('key enter'), 1500); await see('a chat clicked', async () => send(`click ${await at(`id:chat-stale-b-${stamp}`)}`), +process.env.PAUSE || 2500); await see('the mouse on a chat', async () => send(`move ${await at(`id:chat-stale-a-${stamp}`)}`), 300); await see('and away', () => send('move 800 60'), 300);
    await see('back', async () => send(`click ${await at(`id:chat-stale-a-${stamp}`)}`)); await see('scrolling up', () => send(...Array(20).fill('wheel 700 400 -60')), 400); await see('scrolling down', () => send(...Array(40).fill('wheel 700 400 60')), 400); await see('the mouse on a message', () => send('move 700 500'), 300); await see('scrolling the chats', () => send(...Array(12).fill('wheel 120 400 60')), 400); await see('and back', () => send(...Array(15).fill('wheel 120 400 -60')), 400);
    await see('chat search opens', () => send('key ctrl-k')); await see('and closes', () => send('key escape')); await see('unread first', async () => send(`click ${await at('label:"Arrange the chat list"')}`)); await see('its menu closes', () => send('key escape')); await see('a group folds', async () => send(`click ${await at('id:Channels')}`)); await see('and unfolds', async () => send(`click ${await at('id:Channels')}`));
    await see('list hidden', () => send('key ctrl-b')); await see('list back', () => send('key ctrl-b')); await see('people beside it', () => send('key ctrl-u'), 1500); await see('and gone', () => send('key ctrl-u')); await see('bigger text', () => send('key ctrl-+')); await see('normal text', () => send('key ctrl-0')); await see('search in the chat', () => send('key ctrl-f', 'key l', 'key i')); await see('a hit', () => send('key enter')); await see('search closed', () => send('key escape'));
    await see('the last message edited', async () => send(`click ${await at('label:Message')}`, 'key up')); await see('not edited after all', () => send('key escape', 'key escape'));
    types.end?.();
  } catch (e) { console.log('STOPPED', e.message.slice(0, 300), w.errors().slice(-400)); bad++; }
  finally { console.log(`${all} looked at, ${bad} old`); py?.stdin.end(); await Promise.race([w.close(), sleep(1500)]); p.close(); setTimeout(() => process.exit(), 200); }
})().catch(e => { console.error(e.message); process.exit(1); });
