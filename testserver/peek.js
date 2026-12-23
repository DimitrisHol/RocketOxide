// Looks into what the app stored, which is encrypted. Needs the "peek" example beside the tested program, or in "examples" there:
// cargo build --release -p rocketoxide-core --example peek
const fs = require('fs'), os = require('os'), path = require('path'), { spawnSync } = require('child_process'), { DatabaseSync } = require('node:sqlite');
module.exports = exe => {
  const at = path.dirname(path.resolve(exe)), peek = [at, path.join(at, 'examples')].map(d => path.join(d, 'peek.exe')).find(f => fs.existsSync(f)); if (!peek) throw new Error('peek.exe is missing, see peek.js');
  // Nothing when it isn't stored.
  const read = (data, ...what) => {
    const to = path.join(os.tmpdir(), `rocketoxide-peek-${process.pid}-${Math.random().toString(36).slice(2)}`);
    try { const r = spawnSync(peek, [data, ...what, to]); if (r.status === 2) return null; if (r.status !== 0) throw new Error(`peek: ${r.stderr}`); return what[0] === 'database' ? to : fs.readFileSync(to); }
    finally { if (what[0] !== 'database') fs.rmSync(to, { force: true }); }
  };
  const database = (data, use) => { const file = read(data, 'database'), db = new DatabaseSync(file, { readOnly: true }); try { return use(db); } finally { db.close(); fs.rmSync(file, { force: true }); } };
  // Every stored message, name and picture has to be out of reach. Returns the files where something is not. Only tests have a popups.txt.
  const readable = data => {
    const words = database(data, db => [
      ...db.prepare('SELECT DISTINCT username w FROM message LIMIT 300').all(), ...db.prepare('SELECT display w FROM room LIMIT 300').all(),
      ...db.prepare('SELECT body w FROM message WHERE length(body) > 20 ORDER BY id LIMIT 300').all()].map(r => String(r.w ?? '').slice(0, 40)).filter(w => w.length > 5));
    const known = words.flatMap(w => [Buffer.from(w), Buffer.from(w, 'utf16le')]), pictures = ['\x89PNG', '\xff\xd8\xff', 'GIF8', 'RIFF'].map(s => Buffer.from(s, 'latin1'));
    if (words.length < 20) throw new Error('too little was stored to tell');
    return fs.readdirSync(data, { recursive: true, withFileTypes: true }).filter(f => f.isFile() && !['running.lock', 'popups.txt'].includes(f.name)).map(f => path.join(f.parentPath, f.name)).filter(f => {
      const all = fs.readFileSync(f), name = path.basename(f);
      return all.includes('SQLite format 3') || pictures.some(p => all.subarray(0, 64).includes(p)) || known.some(w => all.includes(w)) || words.some(w => name.includes(w) || name.includes(Buffer.from(w).toString('hex')));
    }).map(f => path.relative(data, f));
  };
  return { read, database, readable, count: data => database(data, db => db.prepare('SELECT count(*) n FROM message').get().n) };
};
