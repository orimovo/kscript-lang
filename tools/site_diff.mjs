// Side-by-side check of two running sites: the status of each route (redirects are followed, so a
// site that serves /download at /download/ matches one that serves it as is), then a screenshot of each page at
// desktop and mobile widths, compared pixel by pixel. No packages: Node 20+ and a Chromium headless
// shell (CHROME=/path/to/chrome-headless-shell, e.g. from Playwright's cache).
//
//   node tools/site_diff.mjs --old http://localhost:8801 --new http://localhost:8802 \
//        --routes /,/download,/releases,/benchmarks,/404 --out target/site-diff [--threshold 0.02]
//        [--top PX] [--bottom PX]   compare only the first or last PX rows of each page (the header or the footer,
//                                   when the content between them is meant to differ)
//
// Writes OUT/report.json and OUT/report.md, and the three images per page and width under OUT/images
// (old, new, diff: red where a pixel differs). With --old-root and --new-root (the built folders) it also lists
// the routes only one site has, in OUT/routes.json. Exits 1 when a compared route's status differs or a page is
// over the threshold (the share of differing pixels), so it can gate a change. It never writes to
// either site.
import { spawnSync } from 'node:child_process';
import { mkdirSync, readFileSync, writeFileSync, rmSync, readdirSync, statSync, existsSync } from 'node:fs';
import { inflateSync, deflateSync } from 'node:zlib';
import { join } from 'node:path';

const args = Object.fromEntries(process.argv.slice(2).reduce((rows, a, i, all) => (a.startsWith('--') ? [...rows, [a.slice(2), all[i + 1]]] : rows), []));
const need = (name) => args[name] ?? (console.error(`--${name} is required`), process.exit(2));
const oldBase = (args.old ?? '').replace(/\/$/, '');
const newBase = (args.new ?? '').replace(/\/$/, '');
const out = need('out');
const chrome = process.env.CHROME;
const threshold = Number(args.threshold ?? 0.02);
const [top, bottom] = [Number(args.top ?? 0), Number(args.bottom ?? 0)];
const routes = (args.routes ?? '').split(',').filter(Boolean);
if (routes.length && !chrome) { console.error('Set CHROME to a chrome-headless-shell binary'); process.exit(2); }
const widths = [['desktop', 1280, 4200], ['mobile', 390, 9000]];

mkdirSync(join(out, 'images'), { recursive: true });

// ---- PNG (8-bit, RGB or RGBA, not interlaced: what Chromium writes) --------------------------------------
function decode(buffer) {
  let at = 8, width = 0, height = 0, type = 0;
  const data = [];
  while (at < buffer.length) {
    const length = buffer.readUInt32BE(at), name = buffer.toString('latin1', at + 4, at + 8);
    const body = buffer.subarray(at + 8, at + 8 + length);
    if (name === 'IHDR') { width = body.readUInt32BE(0); height = body.readUInt32BE(4); type = body[9]; if (body[8] !== 8 || body[12] !== 0) throw new Error('unsupported PNG'); }
    if (name === 'IDAT') data.push(body);
    at += 12 + length;
  }
  const channels = type === 6 ? 4 : type === 2 ? 3 : (() => { throw new Error('unsupported PNG colour type'); })();
  const raw = inflateSync(Buffer.concat(data));
  const stride = width * channels, pixels = Buffer.alloc(stride * height);
  for (let y = 0; y < height; y++) {
    const filter = raw[y * (stride + 1)], row = raw.subarray(y * (stride + 1) + 1, (y + 1) * (stride + 1));
    for (let x = 0; x < stride; x++) {
      const left = x >= channels ? pixels[y * stride + x - channels] : 0;
      const up = y ? pixels[(y - 1) * stride + x] : 0;
      const corner = x >= channels && y ? pixels[(y - 1) * stride + x - channels] : 0;
      let v = row[x];
      if (filter === 1) v += left; else if (filter === 2) v += up; else if (filter === 3) v += (left + up) >> 1;
      else if (filter === 4) { const p = left + up - corner, a = Math.abs(p - left), b = Math.abs(p - up), c = Math.abs(p - corner); v += a <= b && a <= c ? left : b <= c ? up : corner; }
      pixels[y * stride + x] = v & 255;
    }
  }
  return { width, height, channels, pixels };
}

const crcTable = Array.from({ length: 256 }, (_, n) => { let c = n; for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1; return c >>> 0; });
const crc = (buf) => { let c = 0xffffffff; for (const b of buf) c = crcTable[(c ^ b) & 255] ^ (c >>> 8); return (c ^ 0xffffffff) >>> 0; };
function encode(width, height, rgba) {
  const raw = Buffer.alloc((width * 4 + 1) * height);
  for (let y = 0; y < height; y++) rgba.copy(raw, y * (width * 4 + 1) + 1, y * width * 4, (y + 1) * width * 4);
  const chunk = (name, body) => { const head = Buffer.alloc(8); head.writeUInt32BE(body.length, 0); head.write(name, 4, 'latin1'); const tail = Buffer.alloc(4); tail.writeUInt32BE(crc(Buffer.concat([head.subarray(4), body])), 0); return Buffer.concat([head, body, tail]); };
  const header = Buffer.alloc(13); header.writeUInt32BE(width, 0); header.writeUInt32BE(height, 4); header[8] = 8; header[9] = 6;
  return Buffer.concat([Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]), chunk('IHDR', header), chunk('IDAT', deflateSync(raw)), chunk('IEND', Buffer.alloc(0))]);
}

// Compare two screenshots; the shorter is padded with white. Returns the share of differing pixels and a diff image.
// The first `top` or last `bottom` rows of an image, when asked for.
function crop(img) {
  const [from, to] = top ? [0, Math.min(top, img.height)] : bottom ? [Math.max(img.height - bottom, 0), img.height] : [0, img.height];
  const stride = img.width * img.channels;
  return { ...img, height: to - from, pixels: img.pixels.subarray(from * stride, to * stride) };
}

function compare(a, b) {
  if (top || bottom) { a = crop(a); b = crop(b); }
  const width = Math.max(a.width, b.width), height = Math.max(a.height, b.height);
  const diff = Buffer.alloc(width * height * 4, 255);
  const at = (img, x, y, c) => (x < img.width && y < img.height ? img.pixels[(y * img.width + x) * img.channels + c] : 255);
  let different = 0;
  for (let y = 0; y < height; y++) for (let x = 0; x < width; x++) {
    const off = (y * width + x) * 4;
    let delta = 0;
    for (let c = 0; c < 3; c++) delta = Math.max(delta, Math.abs(at(a, x, y, c) - at(b, x, y, c)));
    if (delta > 8) { different++; diff[off] = 255; diff[off + 1] = 0; diff[off + 2] = 0; }
    else { const g = (at(a, x, y, 0) + at(a, x, y, 1) + at(a, x, y, 2)) / 3 | 0; diff[off] = diff[off + 1] = diff[off + 2] = 128 + (g >> 1); }
  }
  return { width, height, different, share: different / (width * height), diff: encode(width, height, diff) };
}

// ---- The pages ---------------------------------------------------------------------------------------------
async function status(base, route) {
  try {
    const r = await fetch(base + route);
    return { status: r.status, redirected: r.redirected ? new URL(r.url).pathname : null, type: (r.headers.get('content-type') ?? '').split(';')[0], bytes: (await r.arrayBuffer()).byteLength };
  } catch (e) { return { status: 0, error: e.cause?.code ?? 'ERR' }; }
}

function shoot(url, width, height, file) {
  rmSync(file, { force: true });
  const run = spawnSync(chrome, ['--no-sandbox', '--hide-scrollbars', '--force-device-scale-factor=1', `--window-size=${width},${height}`,
    '--virtual-time-budget=4000', `--screenshot=${file}`, url], { timeout: 60000, encoding: 'utf8' });
  return run.status === 0;
}

const slug = (route) => (route === '/' ? 'home' : route.replace(/[^a-z0-9]+/gi, '-').replace(/^-|-$/g, ''));
const rows = [];
for (const route of routes) {
  const [o, n] = [await status(oldBase, route), await status(newBase, route)];
  const row = { route, old: o, new: n, statusMatch: o.status === n.status, shots: {} };
  if (o.type === 'text/html' && n.type === 'text/html') {
    for (const [name, width, height] of widths) {
      const base = join(out, 'images', `${slug(route)}-${name}`);
      if (!shoot(oldBase + route, width, height, base + '-old.png') || !shoot(newBase + route, width, height, base + '-new.png')) { row.shots[name] = { error: 'screenshot' }; continue; }
      const result = compare(decode(readFileSync(base + '-old.png')), decode(readFileSync(base + '-new.png')));
      writeFileSync(base + '-diff.png', result.diff);
      row.shots[name] = { share: Number(result.share.toFixed(4)), pass: result.share <= threshold };
    }
  }
  rows.push(row);
}

// The routes each built folder serves: a/index.html is /a/, a.html is /a/ too. Archived releases (x.y.z) are skipped.
function served(root) {
  const found = new Set();
  const walk = (dir, rel) => {
    for (const name of readdirSync(dir)) {
      const full = join(dir, name), here = rel ? `${rel}/${name}` : name;
      if (statSync(full).isDirectory()) { if (!/^\d+\.\d+\.\d+$/.test(name)) walk(full, here); continue; }
      if (!name.endsWith('.html')) continue;
      const route = name === 'index.html' ? rel : here.slice(0, -5);
      found.add('/' + route + (route ? '/' : ''));
    }
  };
  walk(root, '');
  return found;
}
let routeReport = null;
if (args['old-root'] && args['new-root'] && existsSync(args['old-root']) && existsSync(args['new-root'])) {
  const [before, after] = [served(args['old-root']), served(args['new-root'])];
  const group = (set) => [...set].reduce((counts, r) => ({ ...counts, [r.split('/')[1] || '/']: (counts[r.split('/')[1] || '/'] ?? 0) + 1 }), {});
  routeReport = { old: before.size, new: after.size, both: [...before].filter((r) => after.has(r)).length,
    onlyOld: [...before].filter((r) => !after.has(r)).sort(), onlyNew: [...after].filter((r) => !before.has(r)).sort(),
    oldBySection: group(before), newBySection: group(after) };
  writeFileSync(join(out, 'routes.json'), JSON.stringify(routeReport, null, 1) + '\n');
  console.log(`routes: old ${routeReport.old}, new ${routeReport.new}, in both ${routeReport.both}, only old ${routeReport.onlyOld.length}, only new ${routeReport.onlyNew.length}`);
}

const failing = rows.filter((r) => !r.statusMatch || Object.values(r.shots).some((s) => s.error || s.pass === false));
writeFileSync(join(out, 'report.json'), JSON.stringify({ old: oldBase, new: newBase, threshold, routes: rows }, null, 1) + '\n');
const cell = (s) => (s ? (s.error ? 'error' : `${(s.share * 100).toFixed(1)}% ${s.pass ? '✅' : '❌'}`) : 'n/a');
writeFileSync(join(out, 'report.md'), ['| Route | Old | New | Status | Desktop diff | Mobile diff |', '| --- | --- | --- | --- | --- | --- |',
  ...rows.map((r) => `| ${r.route} | ${r.old.status} | ${r.new.status} | ${r.statusMatch ? '✅' : '❌'} | ${cell(r.shots.desktop)} | ${cell(r.shots.mobile)} |`)].join('\n') + '\n');
console.log(readFileSync(join(out, 'report.md'), 'utf8'));
// Route counts and the routes only one site has are information, since the docs structure was chosen
// to differ. --strict-routes makes a route the new site lacks fail, for the pages that must match.
process.exit(failing.length || (args['strict-routes'] !== undefined && routeReport && routeReport.onlyOld.length) ? 1 : 0);
