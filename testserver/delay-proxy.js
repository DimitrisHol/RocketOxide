// Makes the local test server feel far away: about 135 ms per round trip.
// Use http://localhost:3100 instead of :3000. Only listens on this PC.
const net = require('net');
const ONE_WAY = Number(process.argv[2] || 67);
const pipe = (from, to) => {
  from.on('data', d => setTimeout(() => to.writable && to.write(d), ONE_WAY));
  from.on('end', () => setTimeout(() => to.end(), ONE_WAY));
  from.on('error', () => to.destroy());
};
net.createServer(c => { const s = net.connect(3000, '127.0.0.1'); c.setNoDelay(true); s.setNoDelay(true); pipe(c, s); pipe(s, c); })
  .listen(3100, '127.0.0.1', () => console.log(`http://localhost:3100 -> :3000, +${ONE_WAY * 2} ms per round trip`));
