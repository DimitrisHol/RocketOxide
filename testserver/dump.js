// Prints one user's chats and messages on the test server as JSON lines, for the "fill" example.
// Usage: node dump.js [user]    without a name: the user for window-test.js
const { execFileSync } = require('child_process');
const name = process.argv[2] ?? require('./window.js').env.TESTER_USERNAME; if (!/^[a-z0-9.]+$/.test(name)) throw new Error('not a username');
const js = `const t = db.users.findOne({username:"${name}"}), out = v => print(JSON.stringify(v));
const date = d => d && { $date: +d };
out({meta:"server",value:"http://localhost:3100"}); out({meta:"uid",value:t._id}); out({meta:"username",value:t.username});
const rids = []; db.rocketchat_subscription.find({"u._id":t._id}).forEach(s => { rids.push(s.rid); out({sub:{rid:s.rid,t:s.t,name:s.name,fname:s.fname,unread:s.unread,alert:s.alert,open:s.open}}); });
db.rocketchat_message.find({rid:{$in:rids}}).forEach(m => out({msg:{_id:m._id,rid:m.rid,msg:m.msg,t:m.t,ts:date(m.ts),u:m.u,_updatedAt:date(m._updatedAt),attachments:m.attachments,reactions:m.reactions,tmid:m.tmid,tcount:m.tcount,tlm:date(m.tlm)}}));`;
process.stdout.write(execFileSync('docker', ['compose', 'exec', '-T', 'mongo', 'mongosh', 'rocketchat', '--quiet', '--eval', js], { cwd: __dirname, maxBuffer: 1 << 28 }));
