// Makes the .ico files from the drawings beside this script. Run it after changing one: node make.js
const fs = require('fs'), os = require('os'), path = require('path'), zlib = require('zlib'), { spawnSync } = require('child_process');
const SIZES = [16, 20, 24, 30, 32, 36, 40, 48, 64, 256];
// Up to 48 there is no tile, which a dark taskbar would swallow, and the rocket is as large as it can be.
const small = (name, size) => name + (size > 48 ? '' : '-small');
const ICONS = { oxide: s => small('oxide', s), orbit: s => small('orbit', s), 'close-up': s => small('close-up', s), pixels: s => s > 48 ? 'pixels' : s === 16 || s === 32 ? 'pixels-16' : 'pixels-12' };
// The small ones of "pixels" are 12 or 16 squares high. Sizes that don't fit are drawn larger, where they do, and averaged down.
const DRAWN = { 20: 60, 30: 60, 40: 120 };
const EDGE = 'C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe';

/** The pixels of a PNG with 8 bits each of red, green, blue and alpha. */
const read = png => {
  const wide = png.readUInt32BE(16), high = png.readUInt32BE(20), parts = [];
  if (png[24] !== 8 || png[25] !== 6) throw new Error('not a PNG with transparency');
  for (let at = 8; at < png.length; at += 12 + png.readUInt32BE(at)) if (png.toString('latin1', at + 4, at + 8) === 'IDAT') parts.push(png.subarray(at + 8, at + 8 + png.readUInt32BE(at)));
  const raw = zlib.inflateSync(Buffer.concat(parts)), row = wide * 4, out = Buffer.alloc(row * high);
  for (let y = 0; y < high; y++) for (let x = 0; x < row; x++) {
    const a = x < 4 ? 0 : out[y * row + x - 4], b = y ? out[(y - 1) * row + x] : 0, c = x < 4 || !y ? 0 : out[(y - 1) * row + x - 4], p = a + b - c;
    const [pa, pb, pc] = [a, b, c].map(v => Math.abs(p - v)), nearest = pa <= pb && pa <= pc ? a : pb <= pc ? b : c;
    out[y * row + x] = raw[y * (row + 1) + 1 + x] + [0, a, b, (a + b) >> 1, nearest][raw[y * (row + 1)]];
  }
  return { wide, out };
};

/** One square of the picture, `by` pixels averaged into one, weighted by how solid they are. */
const cut = ({ wide, out }, left, size, by) => {
  const to = Buffer.alloc(size * size * 4);
  for (let y = 0; y < size; y++) for (let x = 0; x < size; x++) {
    const sum = [0, 0, 0, 0];
    for (let j = 0; j < by; j++) for (let i = 0; i < by; i++) { const at = ((y * by + j) * wide + left + x * by + i) * 4, a = out[at + 3]; for (let k = 0; k < 3; k++) sum[k] += out[at + k] * a; sum[3] += a; }
    for (let k = 0; k < 3; k++) to[(y * size + x) * 4 + k] = sum[3] ? Math.round(sum[k] / sum[3]) : 0;
    to[(y * size + x) * 4 + 3] = Math.round(sum[3] / by / by);
  }
  return to;
};

const chunk = (name, data) => { const body = Buffer.concat([Buffer.from(name, 'latin1'), data]), out = Buffer.alloc(body.length + 8); out.writeUInt32BE(data.length); body.copy(out, 4); out.writeUInt32BE(zlib.crc32(body), body.length + 4); return out; };
const png = (rgba, size) => {
  const head = Buffer.alloc(13); head.writeUInt32BE(size); head.writeUInt32BE(size, 4); head[8] = 8; head[9] = 6;
  const rows = Buffer.alloc((size * 4 + 1) * size); for (let y = 0; y < size; y++) rgba.copy(rows, y * (size * 4 + 1) + 1, y * size * 4, (y + 1) * size * 4);
  return Buffer.concat([Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]), chunk('IHDR', head), chunk('IDAT', zlib.deflateSync(rows, { level: 9 })), chunk('IEND', Buffer.alloc(0))]);
};
/** What icon files hold for small sizes: blue, green, red and alpha from the bottom row up, then an unused mask. */
const bitmap = (rgba, size) => {
  const head = Buffer.alloc(40), mask = Buffer.alloc(Math.ceil(size / 32) * 4 * size), rows = Buffer.alloc(size * size * 4);
  head.writeUInt32LE(40); head.writeInt32LE(size, 4); head.writeInt32LE(size * 2, 8); head.writeUInt16LE(1, 12); head.writeUInt16LE(32, 14); head.writeUInt32LE(rows.length + mask.length, 20);
  for (let y = 0; y < size; y++) for (let x = 0; x < size; x++) { const f = (y * size + x) * 4, t = ((size - 1 - y) * size + x) * 4; rows[t] = rgba[f + 2]; rows[t + 1] = rgba[f + 1]; rows[t + 2] = rgba[f]; rows[t + 3] = rgba[f + 3]; }
  return Buffer.concat([head, rows, mask]);
};

const work = fs.mkdtempSync(path.join(os.tmpdir(), 'rocketoxide-icons-')), wait = new Int32Array(new SharedArrayBuffer(4));
for (const [name, drawing] of Object.entries(ICONS)) {
  const svg = size => fs.readFileSync(path.join(__dirname, drawing(size) + '.svg')).toString('base64'), page = path.join(work, name + '.html'), shot = path.join(work, name + '.png');
  let left = 0; const places = SIZES.map(size => { const drawn = name === 'pixels' && DRAWN[size] || size, place = { size, by: drawn / size, left }; left += drawn + 4; return { ...place, drawn }; });
  fs.writeFileSync(page, `<body style="margin:0">${places.map(p => `<img src="data:image/svg+xml;base64,${svg(p.size)}" width="${p.drawn}" height="${p.drawn}" style="position:absolute;top:0;left:${p.left}px">`).join('')}`);
  spawnSync(EDGE, ['--headless=new', '--disable-gpu', '--hide-scrollbars', '--no-first-run', '--force-device-scale-factor=1', '--default-background-color=00000000', `--user-data-dir=${work}/edge`, `--window-size=${left},300`, `--screenshot=${shot}`, 'file:///' + page.replace(/\\/g, '/')], { stdio: 'ignore', timeout: 30_000 });
  for (let i = 0; i < 100 && !(fs.existsSync(shot) && fs.readFileSync(shot).includes('IEND')); i++) Atomics.wait(wait, 0, 0, 100); // Edge writes it a moment later
  const picture = read(fs.readFileSync(shot)), images = places.map(p => { const rgba = cut(picture, p.left, p.size, p.by); return p.size === 256 ? png(rgba, 256) : bitmap(rgba, p.size); });
  const head = Buffer.alloc(6 + 16 * images.length); head.writeUInt16LE(1, 2); head.writeUInt16LE(images.length, 4);
  let at = head.length; images.forEach((image, i) => { const e = 6 + 16 * i, s = SIZES[i] % 256; head[e] = s; head[e + 1] = s; head.writeUInt16LE(1, e + 4); head.writeUInt16LE(32, e + 6); head.writeUInt32LE(image.length, e + 8); head.writeUInt32LE(at, e + 12); at += image.length; });
  fs.writeFileSync(path.join(__dirname, name + '.ico'), Buffer.concat([head, ...images])); console.log(name, at, 'bytes');
}
fs.rmSync(work, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 });
