// Drives the real window of a build with the "driver" feature. For tests on this PC only.
const fs = require('fs'), os = require('os'), path = require('path'), { spawn } = require('child_process');
const env = Object.fromEntries(fs.readFileSync(path.join(__dirname, '.env'), 'utf8').split(/\r?\n/).filter(l => /^[A-Z_]+=/.test(l)).map(l => [l.slice(0, l.indexOf('=')), l.slice(l.indexOf('=') + 1)]));
const sleep = ms => new Promise(r => setTimeout(r, ms));
env.TESTER_USERNAME = process.env.TESTER ?? env.WINDOW_USERNAME ?? env.TESTER_USERNAME; // see add-tester.js
exports.env = env; exports.sleep = sleep;
exports.open = (exe, { data = fs.mkdtempSync(path.join(os.tmpdir(), 'rocketoxide-window-')), size = '1100x760', extra = {} } = {}) => {
  const timing = path.join(data, 'timing.txt');
  const app = spawn(exe, [], { env: { ...process.env, RO_DATA: data, RO_FORGET_LOGIN: '1', RO_TIMING: timing, RO_POPUPS: path.join(data, 'popups.txt'), GPUI_KIT_DRIVER: 'stdin', GPUI_KIT_DRIVER_SIZE: size, ...extra }, stdio: ['pipe', 'pipe', 'pipe'] });
  const waiting = []; let rest = '', errors = ''; app.stderr.on('data', d => errors += d);
  app.stdout.on('data', d => { rest += d; const l = rest.split('\n'); rest = l.pop(); l.filter(x => x.startsWith('{')).forEach(x => waiting.shift()?.(JSON.parse(x))); });
  app.on('exit', () => waiting.splice(0).forEach(w => w({ ok: false, error: 'the window closed' })));
  const w = { data, app, errors: () => errors, timings: () => fs.existsSync(timing) ? fs.readFileSync(timing, 'utf8').trim().split('\n').map(l => { const [what, total, work, db] = l.split(' '); return { what, total: +total, work: +work, db: +db }; }) : [],
    do: async (...lines) => { let last; for (const line of lines) { last = await new Promise(r => { waiting.push(r); app.stdin.write(line + '\n'); }); if (!last.ok) throw new Error(`${line.replace(env.TESTER_PASS, '***')}: ${last.error}`); } return last; },
    has: async s => (await new Promise(r => { waiting.push(r); app.stdin.write('find ' + s + '\n'); })).count > 0,
    until: async (s, ms = 10_000) => { const t = Date.now(); while (Date.now() - t < ms) { if (await w.has(s)) return Date.now() - t; await sleep(50); } return null; },
    login: async server => { for (const [f, v] of [['Server', server], ['Username', env.TESTER_USERNAME], ['Password', env.TESTER_PASS]]) await w.do(`click label:${f}`, 'key ctrl-a', `type ${v}`); await w.do('key enter'); },
    close: async () => { app.stdin.write('quit\n'); await sleep(500); app.kill(); fs.rmSync(data, { recursive: true, force: true }); } };
  return w;
};
