// What using RocketOxide and the official desktop app feels like, side by side, on the LOCAL test server. Both do the same day's work in the same chats,
// and every time runs from a click or a key press until the result is on the screen, read from the pictures Windows puts together for each window
// (see stopwatch/). The apps' own test tools only say where things are, before the clock starts.
// The official app is the installed one, as a second copy with a data folder of its own. Nobody's real data or running app is touched.
//
// Usage: node bench.js <exe built with --features driver> <folder for its data>
// The first time, both apps get everything ready in that folder, as after some days of use. That takes about 8 minutes, only once. A run takes about 25.
// A try counts only if the right thing is there in the end. Failed ones are counted and shown.
// Before: node add-tester.js bench1, node day-data.js, in stopwatch/: cargo build --release, and in ../app: cargo build --release -p rocketoxide-core --example fill
// (looked for beside the exe in examples/, or named in FILL)
// The run uses the real mouse and keyboard, so leave the PC alone meanwhile. If another window comes to the front, it stops instead of typing into it.
// QUIET=1 hands the input to the apps directly and leaves the PC usable, for trying things out. QUICK=1 does everything only a few times. SHOTS=<folder> keeps pictures.
// DRY=1 goes through all of it without the stopwatch, for when the screen is off: Windows puts no pictures together then. It only checks that every step works.
const fs = require('fs'), path = require('path'), net = require('net'), { spawn, execFileSync } = require('child_process'), { open, sleep, env } = require('./window.js'), farServer = require('./far-server.js'), { call, login } = require('./samples.js');
const [, , exe, folder] = process.argv, { DRY, QUICK, SHOTS } = process.env, QUIET = process.env.QUIET || DRY, only = process.env.ONLY?.split(' '), OFFICIAL = 'C:/Program Files/Rocket.Chat/Rocket.Chat.exe', user = 'bench1', SIZE = { width: 1300, height: 820 }, ports = { ours: 3500, theirs: 3501 };
const clock = () => Number(process.hrtime.bigint() / 100n), chats = 'atlas birch cedar delta ember fjord grove haven iris juno koala lotus'.split(' ').map(n => 'day-' + n);
const until = async (f, ms = 20_000, what = f) => { const t = performance.now(); while (performance.now() - t < ms) { if (await f()) return; await sleep(25); } throw new Error('waited too long for ' + String(what).slice(0, 140)); };

/** Lines in, one answer in JSON for each. */
const talk = (program, args) => {
  const p = spawn(program, args, { stdio: ['pipe', 'pipe', 'inherit'] }), waiting = []; let rest = '', over; p.stdout.on('data', d => { rest += d; const l = rest.split('\n'); rest = l.pop(); l.forEach(x => waiting.shift()?.(JSON.parse(x))); });
  p.on('exit', (code, signal) => { over = `${path.basename(program)} ended by itself (${code ?? signal})`; for (const w of waiting.splice(0)) w({ error: over }); }); p.stdin.on('error', () => {});
  return { ask: line => new Promise((r, no) => { const answer = a => a?.error ? no(new Error(`${line.slice(0, 40)}: ${a.error}`)) : r(a); if (over) return answer({ error: over }); waiting.push(answer); p.stdin.write(line + '\n'); }), end: () => p.stdin.end() };
};
/** Processor time and memory of every process that has `text` in its command line. */
const meter = talk('powershell', ['-NoProfile', '-Command', `while ($l = [Console]::In.ReadLine()) { $n, $t = $l.Split('|'); $i = @(Get-CimInstance Win32_Process -Filter "Name='$n'" | Where-Object { $_.CommandLine -and $_.CommandLine.Contains($t) } | ForEach-Object { [int]$_.ProcessId }); $p = @(Get-Process -Id $i -ErrorAction SilentlyContinue); [Console]::Out.WriteLine((ConvertTo-Json -Compress @{ time = ($p | ForEach-Object { $_.TotalProcessorTime.TotalMilliseconds } | Measure-Object -Sum).Sum; memory = ($p | Measure-Object PrivateMemorySize64 -Sum).Sum / 1MB; processes = $p.Count })) }`]);
const watch = DRY ? { ask: async l => /^progress/.test(l) ? { changed: 1000, of: 1000, progress: [[1, 1, 0]] } : /^frames/.test(l) ? { frames: [1, 2, 3] } : /^settle/.test(l) ? sleep(+l.split(' ')[5]).then(() => ({ settled: true })) : { front: true }, end() {} } : talk(path.join(__dirname, 'stopwatch/target/release/stopwatch.exe'), []);
const gone = f => fs.rmSync(f, { recursive: true, force: true, maxRetries: 8, retryDelay: 200 }), copy = (a, b) => { gone(b + '-part'); fs.cpSync(a, b + '-part', { recursive: true }); gone(b); fs.renameSync(b + '-part', b); };

/** The address the server gives itself. The official app builds the addresses of pictures from it, so it has to be the one it is reached at,
 *  as with any real server. Otherwise it asks past the distance, and without its login. */
const site = async value => { await call(await login(env.ADMIN_USERNAME, env.ADMIN_PASS), 'settings/Site_Url', { value }); await sleep(1500); };
/** Another chat, which was in the list before anything was typed. As long as it is there, the search is not done. */
const other = c => c === 'day-atlas' ? 'day-grove' : 'day-atlas';
/** Puts back what an app had stored before the runs with nothing stored, also after a run that was cut off. */
const restore = a => { if (fs.existsSync(a.data + '-full')) { copy(a.data + '-full', a.data); fs.rmSync(a.data + '-full', { recursive: true, force: true }); } };
/** What both have: begin, ready (for questions), has(chat), at(chat), parts of the window, input, quit. */
const ours = () => {
  const data = path.join(folder, 'ours'), front = path.join(folder, 'front'); fs.writeFileSync(front, ''); let w, input;
  const middle = async s => { const e = (await w.do('find ' + s)).elements[0]; if (!e) throw new Error('not there: ' + s); const { x, y, width, height } = e.bounds; return { x: x + width / 2, y: y + height / 2, width, height, left: x, top: y }; };
  const a = { name: 'RocketOxide', id: 'ours', data, mark: `${path.basename(exe)}|${exe}`, get pid() { return w.app.pid; },
    begin() { w = open(exe, { data, size: `${SIZE.width}x${SIZE.height}`, extra: { RO_FORGET_LOGIN: undefined, RO_ACTIVE: front, RO_EVENTS: ports.ours + 100, RO_TEST_ROOT: a.far.certificate, GPUI_KIT_DRIVER_FOREGROUND: QUIET ? undefined : 1 } }); },
    async ready() { await until(() => w.has('id:chat-' + chats[0]), 20_000, 'the chat list'); if (QUIET) { input = net.connect(ports.ours + 100, '127.0.0.1'); await new Promise((r, no) => input.on('connect', r).on('error', no)); input.setNoDelay(true); } },
    async signIn() { a.begin(); await sleep(1500); if (!await w.has('id:chat-' + chats[0])) await w.login(a.far.site); await until(() => w.has('id:chat-' + chats[0]), 30_000, 'the first chat list'); },
    async settle() { for (let last = -1, since = Date.now(); Date.now() - since < 20_000; await sleep(1000)) { const n = a.far.log.filter(e => /loadHistory/.test(e.path)).length; if (n !== last) { last = n; since = Date.now(); } } console.log('  chats downloaded with', a.far.log.filter(e => /loadHistory/.test(e.path)).length, 'requests'); },
    // Logged in, but with an empty store: made by the "fill" example and opened once without a connection, so that the app has encrypted it.
    async forget(me) { copy(data, data + '-full'); for (const f of fs.readdirSync(data)) fs.rmSync(path.join(data, f), { recursive: true, force: true }); execFileSync(process.env.FILL ?? path.join(path.dirname(exe), 'examples/fill.exe'), [data], { input: Object.entries({ server: a.far.site, uid: me.u, username: user }).map(([meta, value]) => JSON.stringify({ meta, value })).join('\n') }); a.far.drop(true); a.begin(); await sleep(2500); await a.quit(); a.far.drop(false); copy(data, data + '-bare'); },
    has: c => w.has('id:chat-' + c), at: c => middle('id:chat-' + c), box: () => middle('label:Message'), finds: async c => await w.has(`label:"${c}" within=search-box`) && !await w.has(`label:"${other(c)}" within=search-box`), shows: id => w.has('id:' + id), parts: async () => { const list = await middle('id:chat-' + chats[0]), box = await a.box(), x = list.left + list.width + 30; return { list: [0, 80, list.width, SIZE.height - 160], chat: [x, 120, SIZE.width - x - 30, box.top - 130], box: [box.left, box.top, box.width, box.height], found: [355, 204, 585, 440] }; },
    pick: () => act(a, 'key', 'enter'),
    quiet: { click: p => input.write(`click ${p.x} ${p.y}\n`), text: t => input.write(`key ${t}\n`), key: k => input.write(`key ${k}\n`), wheel: (p, d) => input.write(`wheel ${p.x} ${p.y} ${d}\n`) },
    look: f => w.do('screenshot ' + f.replaceAll('\\', '/')),
    async quit() { const gone = new Promise(r => w.app.on('exit', r)); w.app.stdin.write('quit\n'); await Promise.race([gone, sleep(4000)]); w.app.kill(); input?.destroy(); await sleep(300); },
    async end() { try { await a.signIn(); await w.do('click id:log-out', 'wait 150', 'click id:log-out'); await sleep(1500); } finally { await a.quit(); } } };
  return a;
};
const theirs = () => {
  const data = path.join(folder, 'theirs'), portFile = path.join(data, 'DevToolsActivePort'); let b, page, shell, all, offset, exited;
  const connect = async u => { const ws = new WebSocket(u), wait = {}; let n = 0; await new Promise((r, no) => { ws.onopen = r; ws.onerror = () => no(new Error('no connection')); }); ws.onmessage = e => { const m = JSON.parse(e.data); wait[m.id]?.(m); delete wait[m.id]; }; return (method, params = {}) => new Promise((r, no) => { const id = ++n; wait[id] = m => m.error ? no(new Error(method + ': ' + m.error.message)) : r(m.result); ws.send(JSON.stringify({ id, method, params })); }); };
  const run = async (cdp, x) => { const r = await cdp('Runtime.evaluate', { expression: x, awaitPromise: true, returnByValue: true }); if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description?.slice(0, 200)); return r.result.value; }, js = x => run(page, x);
  const row = c => `[...document.querySelectorAll('a.rcx-sidebar-v2-item')].find(a => a.getAttribute('aria-label') === '${c}')`, rect = async x => { const r = JSON.parse(await js(`(() => { const r = (${x}).getBoundingClientRect(); return JSON.stringify({ left: r.x, top: r.y, width: r.width, height: r.height }); })()`)); r.left += offset.x; r.top += offset.y; return { ...r, x: r.left + r.width / 2, y: r.top + r.height / 2 }; };
  const keys = { enter: ['Enter', 13, '\r'], escape: ['Escape', 27], backspace: ['Backspace', 8], 'ctrl-k': ['k', 75] };
  const a = { name: 'Official app', id: 'theirs', data, mark: `Rocket.Chat.exe|${data}`, get pid() { return b.pid; },
    begin() {
      fs.rmSync(portFile, { force: true }); b = spawn(OFFICIAL, [`--user-data-dir=${data}`, '--remote-debugging-port=0', `--ignore-certificate-errors-spki-list=${a.far.pin}`, ...(QUIET ? ['--disable-backgrounding-occluded-windows', '--disable-renderer-backgrounding'] : [])], { stdio: 'ignore' }); exited = new Promise(r => b.on('exit', r)); page = null; },
    async reach() {
      await until(() => fs.existsSync(portFile) && fs.readFileSync(portFile, 'utf8').includes('\n'), 20_000, 'the official app'); const h = 'http://127.0.0.1:' + fs.readFileSync(portFile, 'utf8').split('\n')[0]; all = await connect((await (await fetch(h + '/json/version')).json()).webSocketDebuggerUrl);
      let tabs; await until(async () => { tabs = await (await fetch(h + '/json')).json(); return tabs.some(t => t.type === 'webview' && t.url.startsWith(a.far.site)); }, 30_000, 'its page of the test server');
      page = await connect(tabs.find(t => t.type === 'webview').webSocketDebuggerUrl); shell = await connect(tabs.find(t => t.url.includes('index.html')).webSocketDebuggerUrl); offset = JSON.parse(await run(shell, `(() => { const r = document.querySelector('webview').getBoundingClientRect(); return JSON.stringify({ x: r.x, y: r.y }); })()`)); },
    async ready() { if (!page) await a.reach(); await until(() => js(`document.querySelectorAll('a.rcx-sidebar-v2-item').length > 5`).catch(() => false), 40_000, 'its chat list'); },
    async signIn() {
      if (!fs.existsSync(data)) { fs.mkdirSync(data, { recursive: true }); const url = a.far.site + '/'; fs.writeFileSync(path.join(data, 'config.json'), JSON.stringify({ doCheckForUpdatesOnStartup: false, isUpdatingEnabled: false, isTrayIconEnabled: false, isReportEnabled: false, isMinimizeOnCloseEnabled: false, isFlashFrameEnabled: false, servers: [{ url, title: 'Test' }], currentView: { url }, rootWindowState: { focused: false, visible: true, maximized: false, minimized: false, fullscreen: false, normal: true, bounds: { x: 60, y: 60, ...SIZE } } })); }
      a.begin(); await a.reach(); await until(() => js(`location.origin === '${a.far.site}' && document.readyState === 'complete'`).catch(() => false), 40_000, 'its page'); if (!await js(`localStorage['Meteor.loginToken'] ?? ''`)) { const me = await login(user, env.TESTER_PASS); await until(() => js(`location.pathname === '/home' && document.readyState === 'complete'`).catch(() => false), 40_000, 'its login page'); await js(`localStorage['Meteor.loginToken'] = '${me.t}'; localStorage['Meteor.userId'] = '${me.u}'; localStorage['Meteor.loginTokenExpires'] = new Date(Date.now() + 30 * 864e5).toString(); setTimeout(() => location.reload(), 50); 1`); await sleep(2000); } await a.ready(); },
    async settle() { for (const c of chats) { await js(`(() => { const l = ${row(c)}; l.scrollIntoView({ block: 'center' }); l.click(); })()`); await sleep(7000); } },
    // It keeps its chat list in the browser's database. The browser's own store of program files and pictures stays, which helps it.
    async forget() { copy(data, data + '-full'); for (const f of fs.readdirSync(data, { recursive: true })) if (/(^|[\\/])IndexedDB$/.test(f)) fs.rmSync(path.join(data, f), { recursive: true, force: true }); copy(data, data + '-bare'); },
    has: c => js(`!!${row(c)}`), async at(c) { await js(`(async () => { ${row(c)}.scrollIntoView({ block: 'nearest' }); await new Promise(r => setTimeout(r, 60)); })()`); return rect(row(c)); }, box: () => rect(`document.querySelector('[name=msg]')`), finds: c => js(`(l => l.some(t => t.includes('${c}')) && !l.some(t => t.includes('${other(c)}')))([...document.querySelectorAll('[role=listbox] a, [role=option]')].map(e => e.textContent))`), shows: id => js(`!!document.getElementById('${id}-content') || !!document.getElementById('${id}')`),
    pick: async () => { await act(a, 'click', await rect(`document.querySelector('[role=option], [role=listbox] a')`)); await until(() => js(`location.pathname.endsWith('/billing-help')`), 5000, 'the chat to leave it on'); },
    broken: () => js(`[...document.querySelectorAll('main *')].some(e => !e.children.length && e.textContent.trim() === 'Retry')`),
    parts: async () => { const nav = await rect(`${row(chats[0])}.closest('nav, [role=navigation], .rcx-sidebar-v2, aside') ?? document.querySelector('nav')`), item = await rect(row(chats[0])), box = await a.box(), x = item.left + item.width + 30; return { list: [item.left, Math.max(nav.top, 80), item.width, SIZE.height - 200], chat: [x, 120, SIZE.width - x - 40, box.top - 135], box: [box.left, box.top, box.width, box.height], found: [offset.x + 372, offset.y + 42, 618, 440] }; },
    quiet: {
      click: p => { const e = { x: p.x - offset.x, y: p.y - offset.y, button: 'left', clickCount: 1 }; page('Input.dispatchMouseEvent', { type: 'mousePressed', ...e }); page('Input.dispatchMouseEvent', { type: 'mouseReleased', ...e }); }, text: t => page('Input.dispatchKeyEvent', { type: 'keyDown', text: t, key: t }).then(() => page('Input.dispatchKeyEvent', { type: 'keyUp', key: t })),
      key: k => { const [key, code, text] = keys[k], e = { key, windowsVirtualKeyCode: code, modifiers: k.startsWith('ctrl') ? 2 : 0 }; page('Input.dispatchKeyEvent', { type: text ? 'keyDown' : 'rawKeyDown', text, ...e }); page('Input.dispatchKeyEvent', { type: 'keyUp', ...e }); }, wheel: (p, d) => page('Input.dispatchMouseEvent', { type: 'mouseWheel', x: p.x - offset.x, y: p.y - offset.y, deltaX: 0, deltaY: d }) },
    look: async f => { const { data } = await Promise.race([page('Page.captureScreenshot'), sleep(4000).then(() => { throw new Error('took too long'); })]); fs.writeFileSync(f, Buffer.from(data, 'base64')); },
    async quit() { await Promise.race([all?.('Browser.close').catch(() => {}), sleep(1000)]); await Promise.race([exited, sleep(5000)]); b.kill(); page = null; await sleep(700); }, async end() {} };
  return a;
};

/** Input, real or handed over. Says when it left, on the stopwatch's clock. */
const act = async (a, what, ...x) => { if (QUIET) { const at = clock(); a.quiet[what](...x); return at; } const p = x[0]; return (await watch.ask(what === 'click' ? `click ${p.x} ${p.y}` : `${what === 'text' ? 'type' : what} ${p}`)).at; };
/** Many small steps of the wheel, one for each picture the screen can show, so that no app looks smooth or rough only because of the steps. */
const wheels = async (a, p, down, times) => { if (!QUIET) return watch.ask(`wheels ${p.x} ${p.y} ${down} ${times} 16`); const at = clock(); for (let i = 0; i < times; i++) { a.quiet.wheel(p, down); await sleep(16); } return { at, end: clock() }; };
const points = part => part.map(Math.round).join(' '), settle = async (part, calm, max, at = 0) => (await watch.ask(`settle ${points(part)} ${calm} ${max} ${at}`)).settled;
/** What the pictures since `at` show. With too many of them, the try counts as failed. */
const read = (part, at) => watch.ask(`progress ${points(part)} ${at}`).catch(e => { if (!/too many/.test(e.message)) throw e; return { progress: [], changed: 0, of: 1 }; });
/** Does something, and waits until that part of the window has changed, stands still for `calm` ms and has what was waited for. Then it says after how many ms
 * it first looked as it did in the end: half, nearly (90%) and entirely (99%), and since when it stayed so. Not ok if too little changed or it isn't there. */
let looks = 0;
/** For looking closely at a try: every picture of it, named after the ms since it began. */
const looked = async (name, at) => { const d = path.join(process.env.LOOK, name); fs.mkdirSync(d, { recursive: true }); await watch.ask(`shots ${d} ${at}`); };
const timed = async (part, { calm = 1000, max = 10_000, least = 0.005, few, wait, there }, doing) => {
  await watch.ask('record'); const at = await doing(); let ok = true, why = '';
  if (wait) await sleep(wait); else {
    ok = await settle(part, calm, max, at); if (!ok) why = 'nothing changed, or it never came to rest. ';
    // The app may know its result a moment before the screen shows it, so once it says so there is always another look.
    if (there) { let is = await there(); if (!is) why += 'Not there at once. '; while (!is && (clock() - at) / 1e4 < max) { await sleep(500); is = await there(); } if (is) { await sleep(150); ok = await settle(part, calm, calm * 5, at); } else { ok = false; why += 'Never there. '; } }
    const seen = async () => (await read(part, at)).changed >= (few ?? least * (part[2] * part[3] / 4)); while (ok && !await seen()) { if ((clock() - at) / 1e4 > max) break; await sleep(100); if (await seen()) ok = await settle(part, calm, calm * 5, at); }
  }
  await watch.ask('stop'); const { progress, changed, of } = await read(part, at), first = share => progress.find(([, p]) => p >= share)?.[0] ?? null;
  if (changed < (few ?? least * of)) { ok = false; why += `Only ${changed} of ${of} points changed. `; }
  if (process.env.LOOK) { await looked(String(++looks).padStart(3, '0'), at); console.log(`look ${looks}:`, progress.map(([ms, p]) => `${Math.round(ms)}:${(p * 100).toFixed(1)}%`).join(' ')); }
  return { ok, why: `${why}${progress.length} pictures, ${changed} of ${of} points, 90% after ${first(0.9)} ms, at rest after ${progress.at(-1)?.[0]} ms`, half: first(0.5), near: first(0.9), full: first(0.99), still: progress[Math.min(progress.length - 1, progress.findLastIndex(([, p]) => p < 0.99) + 1)]?.[0] ?? null };
};
/** Keeps a value, or counts the try as failed. */
const note = (r, row, value, ok = true, why = '') => { if (process.env.LOOK) console.log(r.name, row, Math.round(value), ok ? 'ok' : 'FAILED', 'look', looks); (r.tried[row] ??= 0); r.tried[row]++; (r[row] ??= []); if (ok && value != null) r[row].push(value); else console.log(`  ${r.name}, ${row}: failed. ${why}`); };
const shot = async (a, name) => { if (SHOTS && DRY) await a.look(path.join(SHOTS, `${a.id}-${name}.png`)).catch(e => console.log('no picture:', e.message.slice(0, 100))); else if (SHOTS) await watch.ask(`shot ${path.join(SHOTS, `${a.id}-${name}.pgm`)}`); };
const rooms = {}, gaps = [], say = async (who, chat, text) => (await call(who, 'chat.postMessage', { channel: '#' + chat, text })).message._id;
/** A new text each time: with the same one everywhere, two chats look alike, and changing from one to the other changes nothing on the screen. */
const some = () => Array.from({ length: 3 + Math.random() * 9 }, () => 'plan printer order menu table invoice phone kitchen driver report monday branch update coffee window answer'.split(' ')[Math.random() * 16 | 0]).join(' ');
const newest = async (me, chat) => (await call(me, `channels.messages?roomId=${rooms[chat]}&count=20`)).messages.find(m => !m.t && !m.tmid)._id;

/** Starts an app and looks at its window from the first moment, in front of everything else. */
const begin = async a => {
  const at = clock(); a.begin(); const w = await watch.ask(`watch ${a.pid} 15000`); if (!DRY && (w.width < 1200 || w.height < 700)) throw new Error(`${a.name}: the window is ${w.width} x ${w.height}, too small to compare`);
  if (!QUIET && !(await watch.ask('front')).front) throw new Error(`${a.name} could not come to the front`); return at;
};
const openChat = async (a, r, me, chat, rows, pace, name) => {
  const from = performance.now(), id = await newest(me, chat), place = await a.at(chat), n = a.far.log.length, t = await timed(r.parts.chat, { least: 0.01, there: () => a.shows(id) }, () => act(a, 'click', place));
  // With nothing stored, a chat our app has already fetched by itself doesn't count.
  const early = r.bare && a.id === 'ours' && !a.far.log.slice(n).some(e => /loadHistory/.test(e.path)); if (early) r.early++; else if (rows) note(r, rows[0], t.near, t.ok, t.why);
  await shot(a, `${name}-${chat}`); await sleep(Math.max(0, pace - (performance.now() - from)));
};
/** The official app opens the last chat again when it starts, so that is made one that isn't measured. */
const park = async a => { await a.ready(); if (!QUIET) { await watch.ask(`watch ${a.pid} 15000`); await watch.ask('front'); } await act(a, 'click', await a.at('day-atlas')); await sleep(3000); };
/** Before an app is closed: the mouse leaves the chat list, and a chat further down than the list shows is opened. The official app opens
 *  its last chat again when it starts and marks it in the list, and that must not count as the list still changing. */
const leave = async a => {
  const [x, y, w, h] = a.parts_.chat, p = { x: Math.round(x + w / 2), y: Math.round(y + h / 2) }; if (!QUIET) await watch.ask(`move ${p.x} ${p.y}`);
  await act(a, 'key', 'ctrl-k'); await sleep(900); for (const l of 'billing') { await act(a, 'text', l); await sleep(110); } await sleep(1500); await a.pick(); await sleep(1500);
};
/** One start until the chat list is as the server has it, and two chats right after it. Someone wrote in `news` while the app was closed, so that chat has to move
 * above `top`, which was the first one before. The list counts as right when at most 0.1% of its points still differ from the end: a single row in the wrong place is more. */
const short = async (a, r, me, news, top, two, kind) => {
  if (r.bare) copy(a.data + '-bare', a.data); const { list } = r.parts, from = a.far.log.length, at = await begin(a), ok = await settle(list, 4000, 25_000); await a.ready(); const still = await settle(list, 1000, 25_000); await watch.ask('stop'); const { progress, of } = await read(list, at); const fetched = a.far.log.slice(from).reduce((n, e) => n + (e.bytes ?? 0), 0) / 1024; await shot(a, `${kind}-start`); if (process.env.LOOK) { await looked(`${a.id}-${kind}-start`, at); console.log(a.name, kind, 'points left of', of, progress.filter(([, , l], i, all) => i === all.length - 1 || l !== all[i + 1][2]).map(([t, , l]) => `${Math.round(t)}:${l}`).join(' ')); }
  const moved = (await a.at(news)).top < (await a.at(top)).top; note(r, 'start', progress.find(([, , left]) => left <= of / 1000)?.[0], ok && still && moved); note(r, 'startKB', fetched);
  for (const c of two) { await openChat(a, r, me, c, ['open'], 2500, kind); if (await a.broken?.()) throw new Error(`${a.name}: a picture in ${c} can't be loaded, so the times would be worth nothing`); } note(r, 'memory', (await meter.ask(a.mark)).memory); await leave(a); await a.quit(); await sleep(1000);
};
const session = async (a, r, me, ada, half) => {
  const n = x => QUICK ? 2 : x, mine = half ? ['day-grove', 'day-juno', 'day-koala'] : ['day-atlas', 'day-haven', 'day-iris'], find = half ? ['ember', 'fjord', 'juno', 'koala'] : ['birch', 'cedar', 'delta', 'lotus'], do_ = p => !only || only.includes(p), { chat, box, found, list } = r.parts;
  await begin(a); await settle(list, 2000, 20_000); await a.ready(); await sleep(1000); let connected = Date.now(); const before = await meter.ask(a.mark);
  // Opened at a person's pace: the server refuses the official app when it opens many within a minute, and that is counted in r.refused.
  for (const c of mine) await openChat(a, r, me, c, null, 4000, 'session'); if (do_('again')) for (let i = 0; i < n(6); i++) await openChat(a, r, me, mine[i % 3], ['again'], 2500, 'again'); await openChat(a, r, me, mine[0], null, 2500, 'session');
  // A lost connection, three times and apart from each other: our app waits longer before each attempt, and forgets that only after a minute's connection.
  const outage = async seconds => {
    if (!do_('offline')) return; await sleep(QUICK ? 0 : Math.max(0, connected + 62_000 - Date.now())); await openChat(a, r, me, mine[1], null, 1500, 'session'); await openChat(a, r, me, mine[0], null, 1500, 'session'); a.far.drop(true); await sleep(QUICK ? 4000 : seconds * 1000);
    const id = await say(ada, mine[0], `written while the connection was gone for ${seconds} seconds`); await sleep(300); const t = await timed(chat, { max: 60_000, there: () => a.shows(id) }, async () => { a.far.drop(false); return clock(); }); connected = Date.now(); note(r, 'offline', t.near, t.ok, t.why); await shot(a, 'back');
  };
  // Typed at a person's speed. What counts is how long after the last letter the results stop changing, or 0 if they were already right.
  if (do_('find')) for (const word of find.slice(0, n(4))) { await act(a, 'key', 'ctrl-k'); await sleep(900); let typed = 0; const t = await timed(found, { least: 0.002, there: () => a.finds('day-' + word) }, async () => { let first; for (const l of word) { if (first) await sleep(110); const at = await act(a, 'text', l); first ??= at; typed = (at - first) / 1e4; } return first; }); note(r, 'find', t.still === null ? null : Math.max(0, t.still - typed), t.ok, t.why); await shot(a, 'find-' + word); await act(a, 'key', 'escape'); await sleep(200); await act(a, 'key', 'escape'); await sleep(500); }
  await outage(6); await act(a, 'click', await a.box()); await sleep(500);
  if (do_('type')) { for (let i = 0; i < n(20); i++) { const t = await timed(box, { wait: 230 + Math.random() * 60, few: 12 }, () => act(a, 'text', 'mwnmwhum'[i % 8])); note(r, 'letter', t.half, t.ok, t.why); } await shot(a, 'typed'); }
  if (do_('send')) for (let i = 0; i < n(5); i++) { const old = await newest(me, mine[0]); for (const l of 'ok') await act(a, 'text', l); await sleep(300); const t = await timed(chat, { there: async () => { const id = await newest(me, mine[0]); return id !== old && a.shows(id); } }, () => act(a, 'key', 'enter')); note(r, 'send', t.near, t.ok, t.why); await shot(a, 'sent'); }
  if (do_('receive')) for (let i = 0; i < n(5); i++) { let id; const t = await timed(chat, { there: () => a.shows(id) }, async () => { const at = clock(); id = await say(ada, mine[0], `a new message ${i} for everybody here`); return at; }); note(r, 'receive', t.near, t.ok, t.why); }
  // In a chat nobody writes to, and never as far as its end, or an app with nothing left to show would look as if it stood still.
  if (do_('scroll')) await openChat(a, r, me, 'day-cedar', null, 2500, 'session'); if (do_('scroll')) for (let i = 0; i < n(6); i++) {
    const p = { x: chat[0] + chat[2] / 2, y: chat[1] + chat[3] / 2 }; await watch.ask('record'); const { at, end } = await wheels(a, p, i % 2 ? 40 : -40, i % 2 ? 20 : 25), took = (end - at) / 1e4, ok = await settle(chat, 500, 5000, at); await watch.ask('stop');
    const { frames } = await watch.ask(`frames ${at}`), l = [0, ...frames.filter(t => t > 0 && t < took), took]; gaps.push(...l.slice(2, -1).map((t, i) => t - l[i + 1])); note(r, 'hitch', Math.max(...l.slice(1).map((t, i) => t - l[i])), ok); await shot(a, 'scrolled-' + i); }
  if (!QUICK) await outage(11);
  const after = await meter.ask(a.mark); note(r, 'work', (after.time - before.time) / 1000); note(r, 'memoryAfter', after.memory); r.processes = after.processes;
  if (do_('idle')) { const x = await meter.ask(a.mark), t = Date.now(); await sleep(QUICK ? 5000 : 15_000); const y = await meter.ask(a.mark); note(r, 'idle', (y.time - x.time) / (Date.now() - t) * 100); }
  if (!QUICK) await outage(16); await leave(a); await a.quit();
};

(async () => {
  fs.mkdirSync(folder, { recursive: true }); if (SHOTS) fs.mkdirSync(SHOTS, { recursive: true }); const ada = await login('ada.dayton'), me = await login(user, env.TESTER_PASS), apps = (process.env.FIRST === 'theirs' ? [theirs(), ours()] : [ours(), theirs()]).filter(a => !process.env.APP || a.id === process.env.APP), out = {}, from = Date.now();
  const far = async roundTrip => { for (const a of apps) { a.far?.close(); a.far = await farServer({ port: ports[a.id], roundTrip }); } }, blank = (a, more) => ({ name: a.name, tried: {}, early: 0, refused: 0, ...more }), turns = i => i % 2 ? [...apps].reverse() : apps;
  const latest = {}; for (const r of (await call(me, 'rooms.get')).update) if (chats.includes(r.name)) { rooms[r.name] = r._id; latest[r.name] = +new Date(r.lastMessage?.ts?.$date ?? r.lastMessage?.ts ?? 0); }
  for (const n of ['haven', 'iris', 'juno', 'koala', 'lotus']) { for (let i = 0; i < 12; i++) await say(ada, 'day-' + n, some()); latest['day-' + n] = Date.now(); }
  let top = chats.reduce((x, y) => latest[y] > latest[x] ? y : x);
  try {
    apps.forEach(restore); await site(`https://localhost:${ports.theirs}`); await far(135);
    for (const a of apps) if (!fs.existsSync(path.join(folder, a.id + '.ready'))) { console.log('getting ready:', a.name); await a.signIn(); await a.settle(); await a.quit(); fs.writeFileSync(path.join(folder, a.id + '.ready'), ''); }
    if (process.env.PREPARE) return;
    // Both get up to date first, and say where things are.
    for (const a of apps) { const r = out[a.name] = blank(a); await a.signIn(); await park(a); r.parts = a.parts_ = await a.parts(); await leave(a); await a.quit(); console.log(a.name, JSON.stringify(r.parts, (k, v) => typeof v === 'number' ? Math.round(v) : v)); }
    // The same short start three ways, to see where the time goes: as it is, with the server next door, and with nothing stored in either app.
    // The news go round in five chats, always the one furthest down, so that it has to move past the others.
    const news = ['haven', 'iris', 'juno', 'koala', 'lotus'].map(n => 'day-' + n).sort((x, y) => latest[x] - latest[y]), pairs = [['birch', 'cedar'], ['delta', 'ember'], ['cedar', 'fjord'], ['ember', 'birch'], ['fjord', 'delta'], ['birch', 'ember']].map(p => p.map(n => 'day-' + n));
    const starts = async (kind, times) => { for (let i = 0; i < (QUICK ? 1 : times); i++) { const next = news.shift(); news.push(next); await say(ada, next, some()); await sleep(400); for (const a of turns(i)) await short(a, kind === 'far' ? out[a.name] : out[a.name][kind], me, next, top, pairs[i], kind); top = next; } console.log(`${kind}: starts done, refused by the server: ${apps.map(a => `${a.name} ${a.far.refused}`).join(', ')}`); }, want = p => !only || only.includes(p);
    if (want('start')) await starts('far', 6);
    if (!only || only.some(p => !['start', 'near', 'bare'].includes(p))) for (const half of QUICK ? [0] : [0, 1]) { for (const a of turns(half)) { await session(a, out[a.name], me, ada, half); console.log(`${a.name}: session ${half + 1} done, refused by the server so far: ${a.far.refused}${a.far.refused ? ` (${[...new Set(a.far.log.filter(e => e.status === 429).map(e => e.path))].join(', ') || 'over the live connection'})` : ''}`); } top = half ? 'day-grove' : 'day-atlas'; }
    for (const a of apps) out[a.name].refused = a.far.refused;
    for (const [kind, roundTrip] of [['near', 0], ['bare', 135]]) if (want(kind)) {
      await far(roundTrip); for (const a of apps) out[a.name][kind] = blank(a, { parts: out[a.name].parts, bare: kind === 'bare' });
      try { if (kind === 'bare') for (const a of apps) { a.begin(); await park(a); await leave(a); await a.quit(); await a.forget(me); } await starts(kind, 5); } finally { for (const a of apps) { out[a.name][kind].refused = a.far.refused; if (kind === 'bare') { await a.quit().catch(() => {}); restore(a); } } }
    }
  } catch (e) { out.stopped = e.message; console.log('STOPPED', e.message); for (const a of apps) { if (SHOTS) await shot(a, 'stopped').catch(() => {}); await a.quit?.().catch(() => {}); } } finally {
    const quickest = [...gaps].sort((a, b) => a - b)[Math.floor(gaps.length / 4)]; out.about = { pictures: quickest ? Math.round(1000 / quickest) : null, date: new Date().toLocaleDateString('sv'), minutes: Math.round((Date.now() - from) / 60_000), first: apps[0]?.name, quick: !!QUICK, quiet: !!QUIET, official: execFileSync('powershell', ['-NoProfile', '-Command', `(Get-Item '${OFFICIAL}').VersionInfo.ProductVersion`]).toString().trim(), pc: execFileSync('powershell', ['-NoProfile', '-Command', `(Get-CimInstance Win32_Processor).Name.Trim() + ', ' + [math]::Round((Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory / 1GB) + ' GB, ' + ((Get-CimInstance Win32_VideoController).CurrentRefreshRate | Select-Object -First 1) + ' Hz, ' + (Get-CimInstance Win32_OperatingSystem).Caption`]).toString().trim() };
    if (!DRY && !process.env.PREPARE) fs.writeFileSync(path.join(folder, 'result.json'), JSON.stringify(out, null, 1)); console.log(JSON.stringify(out, (k, v) => k === 'parts' ? undefined : typeof v === 'number' ? +v.toFixed(1) : v)); meter.end(); watch.end(); for (const a of apps) a.far?.close(); await site('http://localhost:3000').catch(e => console.log('the server keeps the wrong address:', e.message)); setTimeout(() => process.exit(out.stopped ? 1 : 0), 500);
  }
})().catch(e => { console.error(e.message); process.exit(1); });
