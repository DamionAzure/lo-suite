// Runs the page code in headless Chromium: the real AudioWorklet, the real wasm, an OfflineAudioContext.
// Usage: node browser-test.mjs   (needs the `playwright` package and Chromium)
import http from 'node:http';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import path from 'node:path';
import { createRequire } from 'node:module';
const { chromium } = createRequire(import.meta.url)('playwright'); // CommonJS lookup honours NODE_PATH

const dir = path.dirname(fileURLToPath(import.meta.url));
const types = { '.js': 'text/javascript', '.mjs': 'text/javascript', '.wasm': 'application/wasm', '.html': 'text/html' };
const server = http.createServer((req, res) => {
  const f = path.join(dir, req.url === '/' ? 'index.html' : decodeURIComponent(req.url.split('?')[0]));
  try {
    res.writeHead(200, { 'content-type': types[path.extname(f)] ?? 'application/octet-stream' });
    res.end(readFileSync(f));
  } catch { res.writeHead(404); res.end(); }
});
await new Promise((r) => server.listen(0, '127.0.0.1', r));
const base = `http://127.0.0.1:${server.address().port}`;

const browser = await chromium.launch({ args: ['--autoplay-policy=no-user-gesture-required'] });
const page = await browser.newPage();
const logs = [];
page.on('console', (m) => logs.push(m.text()));
page.on('pageerror', (e) => logs.push('pageerror: ' + e.message));
await page.goto(base + '/index.html');

const result = await page.evaluate(async (base) => {
  const { LoAudio } = await import(base + '/lo-audio.js');
  const rate = 44100, secs = 3;
  const ctx = new OfflineAudioContext(2, rate * secs, rate);
  const music = await LoAudio.start({ context: ctx, wasmUrl: base + '/cstlo_audio_wasm.wasm' });
  music.play('explore');
  music.intensity(0.8);
  music.sfx('hit');
  const buf = await ctx.startRendering();
  const l = buf.getChannelData(0), r = buf.getChannelData(1);
  let peak = 0, sumsq = 0;
  for (let i = 0; i < l.length; i++) { peak = Math.max(peak, Math.abs(l[i])); sumsq += l[i] * l[i]; }
  return { peak, rms: Math.sqrt(sumsq / l.length), differ: l.some((v, i) => v !== r[i]), length: l.length };
}, base);
console.log(JSON.stringify(result));
let ok = result.peak > 0.02 && result.peak <= 1.0 && result.rms > 0.005 && result.length === 44100 * 3;
console.log(ok ? 'ok: the AudioWorklet produced sound' : 'FAILED');
if (logs.length) console.log('page log:', logs.join(' | '));
await browser.close();
server.close();
process.exit(ok ? 0 : 1);
