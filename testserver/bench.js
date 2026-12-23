// RocketOxide next to the official client, on the LOCAL test server: same user, same chats, the same 135 ms to the server and the same steps.
// The official desktop app is a window around the server's web client, and only starts with the user's own data. So its web client runs in Edge,
// with an empty profile of its own. That leaves out what the desktop app adds around it. Nothing here touches either app's real data.
// Usage: node bench.js <exe built with --features driver> <folder made by the "fill" example> [starts] [port]
const fs = require('fs'), os = require('os'), path = require('path'), { spawn } = require('child_process'), { DatabaseSync } = require('node:sqlite');
const { open, sleep, env } = require('./window.js'), proxy = require('./fault-proxy.js'), { call, login } = require('./samples.js'), [, , exe, filled, starts = 4, port = 3300] = process.argv;
const EDGE = 'C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe', user = env.TESTER_USERNAME, median = l => { const s = [...l].sort((a, b) => a - b), h = l.length >> 1; return l.length % 2 ? s[h] : (s[h - 1] + s[h]) / 2; }, tmp = n => fs.mkdtempSync(path.join(os.tmpdir(), `rocketoxide-bench-${n}-`));
const until = async (f, ms = 20_000) => { const t = performance.now(); while (performance.now() - t < ms) { if (await f()) return performance.now() - t; await sleep(4); } throw new Error('waited too long for ' + String(f).slice(0, 120)); };
/** Processor time and memory of all processes of one program with a text in their command line, given as "program|text", so that nobody else's are counted. One PowerShell stays open and answers. */
const meter = () => {
  const ps = spawn('powershell', ['-NoProfile', '-Command', `while ($l = [Console]::In.ReadLine()) { $n, $text = $l.Split('|'); $all = @(Get-CimInstance Win32_Process -Filter "Name='$n'" | Where-Object { $_.CommandLine -and $_.CommandLine.Contains($text) }); $kind = @{}; $all | ForEach-Object { $kind[[int]$_.ProcessId] = $(if ($_.CommandLine -match '--type=(\\S+)') { $Matches[1] } else { 'main' }) }; $p = @(Get-Process -Id @($kind.Keys) -ErrorAction SilentlyContinue); [Console]::Out.WriteLine((ConvertTo-Json -Compress @($p | ForEach-Object { ,@($kind[$_.Id], [long]$_.TotalProcessorTime.TotalMilliseconds, $_.PrivateMemorySize64) }))); }`]), waiting = []; let rest = '';
  ps.stdout.on('data', d => { rest += d; const l = rest.split('\n'); rest = l.pop(); l.forEach(x => waiting.shift()?.(JSON.parse(x))); });
  const now = async mark => { const l = await new Promise(r => { waiting.push(r); ps.stdin.write(mark + '\n'); }), list = Array.isArray(l[0]) ? l : [l]; return { time: list.reduce((s, e) => s + e[1], 0), memory: list.reduce((s, e) => s + e[2], 0) / 1048576, kinds: list.map(e => [e[0], Math.round(e[2] / 1048576)]) }; };
  return { now, end: () => ps.stdin.end() };
};

/** Each app offers the same: begin, sees(chat), click(chat), shows(message), find(text), key, wheel, quit. */
const ours = site => {
  const data = tmp('ours'); fs.cpSync(filled, data, { recursive: true }); const db = new DatabaseSync(path.join(data, 'chat.sqlite')); db.exec(`UPDATE meta SET value = '${site}' WHERE key = 'server'`); db.close(); const front = path.join(data, 'front'); fs.writeFileSync(front, '');
  let w, input; const has = s => w.has(s), send = l => input.write(l + '\n'), at = async s => { const e = (await w.do('find ' + s)).elements[0]; return `${Math.round(e.bounds.x + e.bounds.width / 2)} ${Math.round(e.bounds.y + e.bounds.height / 2)}`; };
  const a = { name: 'RocketOxide', mark: `${path.basename(exe)}|${exe}`, async begin() { w = open(exe, { data, size: '1300x820', extra: { RO_FORGET_LOGIN: undefined, RO_ACTIVE: front, RO_EVENTS: +port + 100 } }); },
    async prepare() { await a.begin(); await sleep(1500); await w.login(site); await until(() => has('id:chat-general-chat-team')); await sleep(4000); await a.quit(); },
    async ready() { input = require('net').connect(+port + 100, '127.0.0.1'); await new Promise((r, no) => input.on('connect', r).on('error', no)); input.setNoDelay(true); },
    sees: n => has('id:chat-' + n), place: n => at('id:chat-' + n), click: p => send('click ' + p), shows: id => has('id:' + id), focus: async () => send('click ' + await at('label:Message')), key: k => send('key ' + (k === ' ' ? 'space' : k)), wheel: d => send(`wheel 700 400 ${d}`),
    async find(text) { send('key ctrl-k'); await until(() => has('id:search')); await sleep(300); for (const k of text) send('key ' + k); }, found: n => has(`label:"${n}" within=search-box`), closeFind: () => send('key escape'),
    async quit() { const gone = new Promise(r => w.app.on('exit', r)); w.app.stdin.write('quit\n'); await Promise.race([gone, sleep(3000)]); w.app.kill(); input?.destroy(); await sleep(300); },
    async end() { try { await a.begin(); await until(() => has('id:log-out')); await w.do('click id:log-out', 'wait 150', 'click id:log-out'); await sleep(1500); } finally { await a.quit(); fs.rmSync(data, { recursive: true, force: true }); } } };
  return a;
};
const theirs = (site, me) => {
  const prof = tmp('edge'); let b, ws, wait = {}, n = 0, refused = 0; const cdp = (method, params = {}) => new Promise((r, no) => { const id = ++n; wait[id] = m => m.error ? no(new Error(method + ': ' + m.error.message)) : r(m.result); ws.send(JSON.stringify({ id, method, params })); });
  const js = async x => { const r = await cdp('Runtime.evaluate', { expression: x, awaitPromise: true, returnByValue: true }); if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description?.slice(0, 200)); return r.result.value; }, drawn = 'await new Promise(r => requestAnimationFrame(r))';
  const item = c => `[...document.querySelectorAll('a.rcx-sidebar-v2-item')].find(a => a.getAttribute('aria-label') === '${c}')`, press = async (type, x, y) => cdp('Input.dispatchMouseEvent', { type, x: +x, y: +y, button: 'left', clickCount: 1 }), portFile = path.join(prof, 'DevToolsActivePort');
  const a = { name: 'Official web client', mark: `msedge.exe|${path.basename(prof)}`, async begin() {
      fs.rmSync(portFile, { force: true }); b = spawn(EDGE, ['--headless=new', `--user-data-dir=${prof}`, '--remote-debugging-port=0', '--no-first-run', '--no-default-browser-check', '--disable-sync', '--disable-extensions', '--disable-background-networking', '--disable-component-update', '--window-size=1300,820', site + '/home'], { stdio: 'ignore' });
      await until(() => fs.existsSync(portFile) && fs.readFileSync(portFile, 'utf8').includes('\n')); let tab; await until(async () => tab = await fetch(`http://127.0.0.1:${fs.readFileSync(portFile, 'utf8').split('\n')[0]}/json`).then(r => r.json()).then(l => l.find(t => t.type === 'page' && t.url.startsWith(site)), () => null));
      ws = new WebSocket(tab.webSocketDebuggerUrl); wait = {}; ws.onmessage = e => { const m = JSON.parse(e.data); if (m.id) wait[m.id]?.(m); else if (m.method === 'Network.webSocketFrameReceived' && m.params.response.payloadData.includes('too-many-requests')) refused++; }; await new Promise((r, no) => { ws.onopen = r; ws.onerror = () => no(new Error('no page')); }); },
    async prepare() { await a.begin(); await until(() => js(`location.origin === '${site}' && document.readyState !== 'loading'`).catch(() => false)); await js(`localStorage['Meteor.loginToken'] = '${me.t}'; localStorage['Meteor.userId'] = '${me.u}'; localStorage['Meteor.loginTokenExpires'] = new Date(Date.now() + 864e5).toString(); location.reload(); 1`); await sleep(1000); await until(() => a.sees('general-chat-team').catch(() => false), 60_000); await sleep(4000); await a.quit(); },
    ready: () => cdp('Network.enable'), rest: () => sleep(60_000), async opened() { await cdp('Network.disable'); return refused; }, sees: c => js(`(async () => { if (!${item(c)}) return false; ${drawn}; return true; })()`).catch(() => false), place: c => js(`(async () => { const l = ${item(c)}; l.scrollIntoView({ block: 'center' }); ${drawn}; const r = l.getBoundingClientRect(); return (r.x + r.width / 2) + ' ' + (r.y + r.height / 2); })()`),
    async click(p) { const [x, y] = p.split(' '); await press('mousePressed', x, y); await press('mouseReleased', x, y); }, shows: id => js(`(async () => { if (!document.getElementById('${id}-content')) return false; ${drawn}; return true; })()`),
    focus: () => js(`document.querySelector('textarea[name=msg], [name=msg]').focus()`), key: k => cdp('Input.dispatchKeyEvent', { type: 'char', text: k }), wheel: d => cdp('Input.dispatchMouseEvent', { type: 'mouseWheel', x: 700, y: 400, deltaX: 0, deltaY: d }),
    async find(text) { await cdp('Input.dispatchKeyEvent', { type: 'rawKeyDown', key: 'k', code: 'KeyK', windowsVirtualKeyCode: 75, modifiers: 2 }); await cdp('Input.dispatchKeyEvent', { type: 'keyUp', key: 'k', code: 'KeyK', windowsVirtualKeyCode: 75, modifiers: 2 }); await sleep(300); for (const k of text) await a.key(k); }, found: c => js(`(async () => { const l = [...document.querySelectorAll('[role=listbox] a, [role=option]')]; if (!l.some(x => x.innerText.includes('${c}'))) return false; ${drawn}; return true; })()`),
    closeFind: () => cdp('Input.dispatchKeyEvent', { type: 'rawKeyDown', key: 'Escape', code: 'Escape', windowsVirtualKeyCode: 27 }), look: async f => { const { data } = await cdp('Page.captureScreenshot'); fs.writeFileSync(f, Buffer.from(data, 'base64')); }, js,
    async quit() { const gone = new Promise(r => b.on('exit', r)); cdp('Browser.close').catch(() => {}); await Promise.race([gone, sleep(4000)]); b.kill(); await sleep(700); }, async end() { try { fs.rmSync(prof, { recursive: true, force: true, maxRetries: 8, retryDelay: 300 }); } catch (e) { console.log('left behind:', prof); } } };
  return a;
};

const start = async (a, r, made, casey) => {
  const fresh = `bench-${Date.now()}`; made.push((await call(casey, 'channels.create', { name: fresh, members: [user] })).channel._id); await call(casey, 'chat.postMessage', { roomId: made.at(-1), text: 'made while the app was closed' }); await sleep(300);
  const t = performance.now(); await a.begin(); await until(() => a.sees(fresh)); r.starts.push(performance.now() - t); await sleep(2500); await a.quit();
};
const using = async (a, m, chats, r) => {
  await a.begin(); await until(() => a.sees(chats[0].name)); await a.ready(); await sleep(5000);
  // Opening many chats within a minute makes the server refuse the official client, which then says "Room not found". So it gets a rest in between.
  for (const list of [r.first, r.again]) { if (list === r.again) await a.rest?.(); for (const c of chats) { const place = await a.place(c.name), t = performance.now(); await a.click(place); await until(() => a.shows(c.last)); list.push(performance.now() - t); await sleep(400); } }
  for (const c of chats.slice(0, 4)) { const t0 = c.name.slice(0, -1); await a.find(t0.slice(0, -1)); await sleep(500); const t = performance.now(); a.key(t0.at(-1)); await until(() => a.found(c.name)); r.finds.push(performance.now() - t); await a.closeFind(); await sleep(400); }
  await a.click(await a.place(chats[0].name)); await until(() => a.shows(chats[0].last)); await a.focus(); r.refused = await a.opened?.() ?? 0; await sleep(2500);
  const cost = async (n, f) => { const x = (await m.now(a.mark)).time, t = performance.now(); await f(); const y = (await m.now(a.mark)).time; return { each: (y - x) / n, load: (y - x) / (performance.now() - t) * 100 }; }, steps = (n, pause, f) => async () => { for (let i = 0; i < n; i++) { const t = performance.now(); await f(i); while (performance.now() - t < pause) await new Promise(r => setImmediate(r)); } };
  r.idle = (await cost(5, () => sleep(5000))).load; for (let k = 0; k < 3; k++) { r.letters.push((await cost(75, steps(75, 40, i => a.key('abcdefgh '[i % 9])))).each); await a.key(' '); r.scrolls.push((await cost(200, steps(200, 16, i => a.wheel(i % 100 < 50 ? -60 : 60)))).load); } const end = await m.now(a.mark); r.memory = end.memory; r.processes = end.kinds.length; r.kinds = end.kinds;
  return r;
};
(async () => {
  // Each has an address of its own, because the server's limit counts per address.
  const ways = [await proxy({ port: +port }), await proxy({ port: +port + 1 })], site = i => `http://localhost:${+port + i}`, m = meter(), casey = await login('casey.ashford'), me = await login(user, env.TESTER_PASS), made = [], out = {}, chats = [];
  const { update } = await call(me, 'rooms.get'); for (const c of update.filter(x => x.t === 'c' && !/\d{9}/.test(x.name)).slice(0, 40)) { const { messages } = await call(me, `channels.messages?roomId=${c._id}&count=8`), last = messages.find(x => !x.t && !x.tmid); if (last && messages.length >= 8) chats.push({ name: c.name, last: last._id }); if (chats.length === 6) break; }
  console.log('chats:', chats.map(c => c.name).join(' '));
  const apps = [ours(site(0)), theirs(site(1), me)].filter(a => !process.env.ONLY || a.name.startsWith(process.env.ONLY)), stopped = async (a, e) => { console.log(a.name, 'STOPPED', e.message); delete out[a.name]; if (process.env.LOOK) await a.look?.(process.env.LOOK).catch(() => {}); };
  for (const a of apps) try { await a.prepare(); out[a.name] = { starts: [], first: [], again: [], finds: [], letters: [], scrolls: [] }; } catch (e) { await stopped(a, e); await a.quit().catch(() => {}); }
  // They take turns, with a pause: the server allows each address only a few starts a minute.
  for (let i = 0; i < starts; i++) { await sleep(8000); for (const a of apps) if (out[a.name]) try { await start(a, out[a.name], made, casey); } catch (e) { await stopped(a, e); await a.quit().catch(() => {}); } }
  for (const roomId of made) await call(casey, 'channels.delete', { roomId }).catch(() => {}); // both lists only build the rows in view
  await sleep(30_000); for (const a of apps) if (out[a.name]) try { await using(a, m, chats, out[a.name]); } catch (e) { await stopped(a, e); } finally { await a.quit().catch(() => {}); }
  for (const a of apps) await a.end().catch(e => console.log(e.message));
  const ms = l => l?.length ? Math.round(median(l)) : null; console.table(Object.fromEntries(Object.entries(out).map(([n, r]) => [n, { 'start ms': ms(r.starts), 'open ms': ms(r.first), 'again ms': ms(r.again), 'find ms': ms(r.finds), 'idle %': +r.idle.toFixed(2), 'letter ms': +median(r.letters).toFixed(2), 'scroll %': +median(r.scrolls).toFixed(1), 'memory MB': Math.round(r.memory), processes: r.processes, refused: r.refused }])));
  console.log(JSON.stringify(out, (k, v) => typeof v === 'number' ? +v.toFixed(2) : v)); console.log('refused by the server:', ways.map(p => p.log.filter(e => e.status === 429).length).join(' and ')); m.end(); ways.forEach(p => p.close()); setTimeout(() => process.exit(), 300);
})().catch(e => { console.error(e.message); process.exit(1); });
