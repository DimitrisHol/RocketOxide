// Prints the test server's chats and messages for `tester` as JSON lines, for the "fill" example.
const { execFileSync } = require('child_process');
const js = `const t = db.users.findOne({username:"tester"}), out = v => print(JSON.stringify(v));
const date = d => d && { $date: +d };
out({meta:"server",value:"http://localhost:3100"}); out({meta:"uid",value:t._id}); out({meta:"username",value:"tester"});
const rids = []; db.rocketchat_subscription.find({"u._id":t._id}).forEach(s => { rids.push(s.rid); out({sub:{rid:s.rid,t:s.t,name:s.name,fname:s.fname,unread:s.unread,alert:s.alert,open:s.open}}); });
db.rocketchat_message.find({rid:{$in:rids}}).forEach(m => out({msg:{_id:m._id,rid:m.rid,msg:m.msg,t:m.t,ts:date(m.ts),u:m.u,_updatedAt:date(m._updatedAt)}}));`;
process.stdout.write(execFileSync('docker', ['compose', 'exec', '-T', 'mongo', 'mongosh', 'rocketchat', '--quiet', '--eval', js], { cwd: __dirname, maxBuffer: 1 << 28 }));
