// Makes app/core/src/emoji.txt from the server's own list, so the app knows exactly the names the server accepts.
// Usage: node emoji-list.js   (the test server has to be running)
// Each line: the emoji, its names, words to search for. "+" at the start: it comes in skin tones. "new" at the end:
// Windows 10 can't draw it. A line "#food" starts a group: the ones after it belong to it.
const { execFileSync } = require('child_process'), fs = require('fs'), path = require('path');
const from = '/app/bundle/programs/server/npm/node_modules/emoji-toolkit/';
const read = f => execFileSync('docker', ['compose', 'exec', '-T', 'rocketchat', 'cat', from + f], { cwd: __dirname, maxBuffer: 1 << 25, env: { ...process.env, MSYS_NO_PATHCONV: '1' } }).toString();
const all = Object.values(JSON.parse(read('emoji.json'))), kinds = ['people', 'nature', 'food', 'activity', 'travel', 'objects', 'symbols', 'flags'];
const bare = n => n.replaceAll(':', ''), lines = [];
let kind;
for (const e of all.filter(e => !e.diversity && kinds.includes(e.category)).sort((a, b) => kinds.indexOf(a.category) - kinds.indexOf(b.category) || a.order - b.order)) {
  if (e.category !== kind) lines.push(`#${kind = e.category}`);
  const names = [e.shortname, ...e.shortname_alternates].map(bare), known = names.join('_').toLowerCase().split(/[^\p{L}\d]+/u);
  const words = [...new Set([e.name, ...e.keywords].join(' ').toLowerCase().split(/[^\p{L}\d]+/u))].filter(w => w.length > 1 && !/^uc\d+$/.test(w) && !known.includes(w));
  const shown = e.code_points.fully_qualified.split('-').map(c => String.fromCodePoint(parseInt(c, 16))).join('');
  lines.push(`${e.diversity_children.length ? '+' : ''}${shown}\t${names.join(' ')}\t${words.join(' ')}${e.unicode_version > 12 ? '\tnew' : ''}`);
}
const out = path.join(__dirname, '../app/core/src/emoji.txt'); fs.writeFileSync(out, lines.join('\n') + '\n'); console.log(`${lines.length - kinds.length} emoji, ${fs.statSync(out).size >> 10} KB`);
