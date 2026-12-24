// Makes livelier chats on the LOCAL test server for the benchmark: a dozen channels with people who have photos, pictures, code, links, quotes,
// threads and reactions. Everybody and everything is made up. Usage: node add-tester.js bench1, then node day-data.js [user who joins them, else bench1]
const { env } = require('./window.js'), { call, login, png, upload } = require('./samples.js'), [, , user = 'bench1'] = process.argv;
const people = 'Ada Bo Cleo Dov Esme Finn Gus Hana Ivo Jada Kai Lena'.split(' ').map(f => ({ name: `${f} Dayton`, username: `${f}.dayton`.toLowerCase() }));
const chats = 'atlas birch cedar delta ember fjord grove haven iris juno koala lotus'.split(' ').map(n => 'day-' + n);
let seed = 11; const rnd = n => (seed = (seed * 1103515245 + 12345) % 2147483648) % n, pick = l => l[rnd(l.length)];
const words = 'the plan printer page network update release please check today customer screen payment works again test build ticket call folder branch deploy report meeting later thanks done waiting address answer phone list login slow fast'.split(' '), text = n => Array.from({ length: n }, () => pick(words)).join(' ');
const says = [() => text(4 + rnd(8)), () => text(12 + rnd(22)), () => `${text(5)} *${text(2)}* and _${text(2)}_ :thumbsup:`, () => `see https://example.com/docs/${rnd(900)} for ${text(4)}`, () => 'try this:\n```js\n' + `const ${pick(words)} = ${pick(words)}s\n  .filter(x => x.${pick(words)} > ${rnd(50)})\n  .map(x => x.${pick(words)});` + '\n```', () => `- ${text(3)}\n- ${text(4)}\n- \`${pick(words)}_${pick(words)}\``, () => `@${pick(people).username} ${text(6)}?`, () => `:tada: ${text(3)}`];
const some = async (list, n, f) => { let i = 0; await Promise.all(Array.from({ length: n }, async () => { while (i < list.length) await f(list[i], i++); })); };
(async () => {
  const admin = await login(env.ADMIN_USERNAME, env.ADMIN_PASS), had = new Set((await call(admin, 'channels.list?count=500')).channels.map(c => c.name));
  if (!had.has(chats[0])) await some(people, 4, async (p, i) => { await call(admin, 'users.create', { ...p, email: `${p.username}@example.test`, password: env.BOT_PASS, verified: true, joinDefaultChannels: false, requirePasswordChange: false }).catch(e => { if (!/already in use/.test(e.message)) throw e; }); const f = new FormData(); f.append('image', new Blob([png(200, 200, i * 3)], { type: 'image/png' }), 'photo.png'); await call(await login(p.username), 'users.setAvatar', f); });
  const them = []; for (const p of people) them.push(await login(p.username)); let n = 0;
  await some(chats.filter(c => !had.has(c)), 3, async (name, k) => {
    const { channel } = await call(them[0], 'channels.create', { name, members: [user, ...people.slice(1).map(p => p.username)] }), rid = channel._id, sent = [], post = async (who, body) => { const { message } = await call(who, 'chat.postMessage', { roomId: rid, ...body }); sent.push(message); n++; return message; };
    for (let i = 0; i < 70; i++) {
      const who = pick(them);
      if (i % 17 === 9) { await upload(who, rid, `plan-${k}-${i}.png`, 'image/png', png(480 + rnd(300), 300 + rnd(120), k + i), text(3)); n++; continue; }
      const m = await post(who, { text: i > 4 && i % 9 === 4 ? `[ ](http://localhost:3000/channel/${name}?msg=${pick(sent)._id}) ${text(6)}` : pick(says)(), ...(i > 6 && i % 11 === 6 && { tmid: pick(sent.filter(s => !s.tmid))._id }) });
      if (i % 5 === 2) for (const e of [':thumbsup:', ':rocket:'].slice(0, 1 + rnd(2))) await call(pick(them), 'chat.react', { messageId: m._id, emoji: e, shouldReact: true });
    }
  });
  console.log(`${chats.filter(c => !had.has(c)).length} new chats, ${n} messages`); setTimeout(() => process.exit(), 300);
})().catch(e => { console.error(e.message); process.exit(1); });
