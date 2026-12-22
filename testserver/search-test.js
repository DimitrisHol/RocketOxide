// Copies the made-up messages into SQLite with a search index and times searches.
const { DatabaseSync } = require('node:sqlite'), { spawn } = require('child_process'), fs = require('fs'), path = require('path'), readline = require('readline');
(async () => {
  const f = path.join(require('os').tmpdir(), `rc-search-${process.pid}.sqlite`), db = new DatabaseSync(f);
  db.exec(`PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; CREATE TABLE msg(id TEXT PRIMARY KEY, rid TEXT, ts INTEGER, user TEXT, body TEXT) WITHOUT ROWID; CREATE INDEX by_room ON msg(rid, ts DESC); CREATE VIRTUAL TABLE fts USING fts5(body, id UNINDEXED, prefix='2 3');`);
  const p = spawn('docker', ['compose', 'exec', '-T', 'mongo', 'mongosh', 'rocketchat', '--quiet', '--eval', "db.rocketchat_message.find({_id:/^seed/},{msg:1,rid:1,ts:1,'u.username':1}).batchSize(5000).forEach(m=>print(JSON.stringify([m._id,m.rid,+m.ts,m.u.username,m.msg])))"], { cwd: __dirname });
  const rows = []; for await (const l of readline.createInterface({ input: p.stdout })) if (l.startsWith('[')) rows.push(JSON.parse(l));
  const a = db.prepare('INSERT INTO msg VALUES(?,?,?,?,?)'), b = db.prepare('INSERT INTO fts(body,id) VALUES(?,?)'); let t = performance.now();
  db.exec('BEGIN'); for (const r of rows) { a.run(...r); b.run(r[4], r[0]); } db.exec('COMMIT'); db.exec('PRAGMA wal_checkpoint(TRUNCATE)');
  console.log(`${rows.length} messages stored and indexed in ${Math.round(performance.now() - t)} ms, file ${(fs.statSync(f).size / 1048576).toFixed(1)} MB`);
  const time = (n, sql, ...args) => { const q = db.prepare(sql), all = []; let k = 0; for (let i = 0; i < 50; i++) { const s = performance.now(); k = q.all(...args).length; all.push(performance.now() - s); } all.sort((x, y) => x - y); console.log(`${n.padEnd(38)} ${k} rows  typical ${all[25].toFixed(2)} ms  slowest ${all[49].toFixed(2)} ms`); };
  const S = 'SELECT m.* FROM fts JOIN msg m ON m.id = fts.id WHERE fts MATCH ? ORDER BY m.ts DESC LIMIT 50', big = rows.reduce((o, r) => (o[r[1]] = (o[r[1]] || 0) + 1, o), {}), rid = Object.entries(big).sort((x, y) => y[1] - x[1])[0][0];
  time('search all chats: printer screen', S, 'printer screen'); time('search as you type: prin*', S, 'prin*'); time('search one rare word', S, 'needle0x97'); time('open the biggest chat, last 50', 'SELECT * FROM msg WHERE rid = ? ORDER BY ts DESC LIMIT 50', rid);
  db.close(); for (const e of ['', '-wal', '-shm']) fs.rmSync(f + e, { force: true });
})().catch(e => { console.error('FAILED', e.message); process.exit(1); });
