// Posts one of everything into a new channel on the LOCAL test server: formatting, pictures, files, a quote, a thread
// and reactions. For looking at how the app shows them.
// Usage: node samples.js [user ...]    adds these users to the channel; without names: this checkout's test users, never tester,
// because every message can become a pop-up in the app the user has open
const zlib = require('zlib'), { env } = require('./window.js'), fs = require('fs'), path = require('path');
const elsewhere = () => ({ 'x-real-ip': `10.${[0, 0, 0].map(() => Math.random() * 250 | 0).join('.')}` });
const call = async (a, ep, body) => {
  const form = body instanceof FormData, r = await fetch('http://127.0.0.1:3000/api/v1/' + ep, { method: body ? 'POST' : 'GET', headers: { ...(!form && { 'Content-Type': 'application/json' }), ...elsewhere(), ...(a && { 'X-Auth-Token': a.t, 'X-User-Id': a.u }) }, body: form ? body : body && JSON.stringify(body) });
  const j = await r.json(); if (!r.ok || j.success === false) throw new Error(`${ep.split('?')[0]}: HTTP ${r.status} ${j.error || ''}`); return j;
};
const login = async (user, password = env.BOT_PASS) => { const { data } = await call(null, 'login', { user, password }); return { t: data.authToken, u: data.userId }; };

/** A picture with a colour gradient and a few circles. */
const png = (w, h, seed = 0) => {
  const raw = Buffer.alloc(h * (w * 3 + 1));
  for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) { const o = y * (w * 3 + 1) + 1 + x * 3, ring = Math.sin(Math.hypot(x - w * 0.6, y - h * 0.4) / (18 + seed)) > 0.7; raw[o] = ring ? 250 : 40 + 150 * x / w; raw[o + 1] = ring ? 220 : 90 + 90 * y / h; raw[o + 2] = ring ? 120 : 190 - 90 * x / w + seed * 5; }
  const crc = b => { let c = ~0; for (const v of b) { c ^= v; for (let k = 0; k < 8; k++) c = c >>> 1 ^ (c & 1 ? 0xEDB88320 : 0); } return ~c >>> 0; };
  const chunk = (t, d) => { const b = Buffer.concat([Buffer.from(t), d]), l = Buffer.alloc(4), e = Buffer.alloc(4); l.writeUInt32BE(d.length); e.writeUInt32BE(crc(b)); return Buffer.concat([l, b, e]); };
  const head = Buffer.alloc(13); head.writeUInt32BE(w); head.writeUInt32BE(h, 4); head[8] = 8; head[9] = 2;
  return Buffer.concat([Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]), chunk('IHDR', head), chunk('IDAT', zlib.deflateSync(raw)), chunk('IEND', Buffer.alloc(0))]);
};
const upload = async (a, rid, name, type, bytes, msg) => {
  const form = new FormData(); form.append('file', new Blob([bytes], { type }), name);
  const { file } = await call(a, `rooms.media/${rid}`, form);
  return (await call(a, `rooms.mediaConfirm/${rid}/${file._id}`, { msg })).message;
};
const TEXTS = [
  'Plain text, then *bold*, _italic_, ~struck~, *_both_* and `code`.',
  'Links: https://example.com/a?b=1&c=2, a [named link](https://example.com/docs) and www.example.org. Mail bo@example.com.',
  'Hello @TESTER, please ask @all or @here in #general-chat-team :rocket: :thumbsup: :smile: 🎉',
  '```js\nconst total = items\n  .map(i => i.price)\n  .reduce((a, b) => a + b, 0);\n```',
  'Text before\n```\nplain block, 1 * 2 * 3 and _not italic_\n```\nand after',
  '> A quoted line with *bold*\n> and a second one\nAnd an answer',
  '# Big heading\n## Smaller heading\nText',
  '- first\n- second with `code`\n- third\n\n1. one\n2. two',
  '- [ ] to do\n- [x] done',
  'snake_case_name, 2*3*4, a_b, ~ alone, * not a list, 5 > 3, file_name_v2.txt and path/to/__init__.py',
  '**double bold** __double italic__ ~~double strike~~',
  'Καλημέρα *σε όλους*, _τι κάνετε;_ :coffee:',
  ':tada:', '😀😀',
];
exports.png = png; exports.TEXTS = TEXTS; exports.call = call; exports.login = login; exports.upload = upload;

if (require.main === module) (async () => {
  const text = fs.readFileSync(path.join(__dirname, '.env'), 'utf8'), named = [...text.matchAll(/^(?:ENGINE|WINDOW)_USERNAME=(.+)$/gm)].map(m => m[1].trim()), members = process.argv.slice(2).length ? process.argv.slice(2) : named;
  if (!members.length) throw new Error("no test users in .env, see add-tester.js");
  const alex = await login('alex.ashford'), dana = await login('dana.ashford'), name = 'samples-' + Date.now();
  const rid = (await call(alex, 'channels.create', { name, members: [...members, 'dana.ashford'] })).channel._id, say = (a, msg, more) => call(a, 'chat.postMessage', { roomId: rid, text: msg, ...more }).then(r => r.message);
  for (const t of TEXTS) await say(alex, t.replace('TESTER', members[0]));
  await upload(alex, rid, 'wide picture.png', 'image/png', png(1200, 500), 'A wide picture, *with text*');
  await upload(dana, rid, 'tall.png', 'image/png', png(300, 900, 9));
  await upload(dana, rid, 'tiny.png', 'image/png', png(40, 24, 4));
  await upload(dana, rid, 'price list 2026.csv', 'text/csv', Buffer.from('item,price\ncoffee,2.50\n'), 'The new list');
  const first = await say(alex, 'Shall we order the new printers?');
  await say(dana, 'Yes, two of them', { tmid: first._id }); await say(alex, 'Ordered', { tmid: first._id });
  await call(dana, 'chat.react', { messageId: first._id, emoji: ':thumbsup:', shouldReact: true }); await call(alex, 'chat.react', { messageId: first._id, emoji: ':thumbsup:', shouldReact: true }); await call(dana, 'chat.react', { messageId: first._id, emoji: ':tada:', shouldReact: true });
  await say(dana, `[ ](http://localhost:3000/channel/${name}?msg=${first._id})\nWhich ones?`);
  console.log(name, rid);
})().catch(e => { console.error('FAILED', e.message); process.exit(1); });
