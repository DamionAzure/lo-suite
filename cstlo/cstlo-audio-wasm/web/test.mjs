// Runs the real .wasm in Node and checks it against the native engine's output. Usage:
//   node test.mjs path/to/cstlo_audio_wasm.wasm path/to/reference.f32
import { readFileSync } from 'node:fs';
import assert from 'node:assert/strict';
import { Engine } from './engine.mjs';

const [wasmPath, refPath] = process.argv.slice(2);
const x = await Engine.instantiate(readFileSync(wasmPath));
const rate = 22050;

// 1. the built-in explore track, rendered the way an AudioWorklet does (128-frame quanta), against the native render
const e = new Engine(x, rate);
e.play('explore');
e.setIntensity(0.8);
const frames = rate * 2;
const L = new Float32Array(frames), R = new Float32Array(frames);
for (let i = 0; i < frames; i += 128) e.render(L.subarray(i, i + 128), R.subarray(i, i + 128));
const ref = new Float32Array(readFileSync(refPath).buffer.slice(0));
assert.equal(ref.length, frames * 2);
let worst = 0, peak = 0;
for (let i = 0; i < frames; i++) {
  worst = Math.max(worst, Math.abs(L[i] - ref[i * 2]), Math.abs(R[i] - ref[i * 2 + 1]));
  peak = Math.max(peak, Math.abs(L[i]));
}
assert.ok(peak > 0.02, `explore is silent (peak ${peak})`);
assert.ok(worst < 1e-3, `wasm and native differ by ${worst}`);
console.log(`explore: peak ${peak.toFixed(3)}, worst difference from native ${worst.toExponential(2)}`);

// 2. effects and stingers sound; unknown names throw with a message
e.sfx('hit');
const a = new Float32Array(2048), b = new Float32Array(2048);
e.render(a, b);
assert.ok(a.some((v) => Math.abs(v) > 0.001), 'sfx is silent');
assert.throws(() => e.play('nope'), /nope/);
assert.throws(() => e.stinger('nope'), /nope/);
e.stinger('win');
console.log('sfx, stinger and error messages work');

// 3. a score loaded as text, with non-ASCII characters in a comment to exercise the UTF-8 code
const e2 = new Engine(x, rate, { builtin: false });
e2.loadScore('# ünïcödé — ♪\ntrack t\n  tempo 120\n  bars 2\n  layer a\n    instrument pad\n    notes C4:4 E4:4\n');
e2.play('t');
const c = new Float32Array(rate), d = new Float32Array(rate);
e2.render(c, d);
assert.ok(c.some((v) => Math.abs(v) > 0.01), 'loaded score is silent');
assert.throws(() => e2.loadScore('track broken\n  tempo fast\n'), /tempo|line/i);
console.log('text scores load and report errors');

e.destroy(); e2.destroy();
console.log('ok');
