// A thin JavaScript wrapper over the module's C interface. It works anywhere WebAssembly does: the main thread,
// a worker, an AudioWorklet (which cannot fetch, so it is handed a compiled WebAssembly.Module), or Node.
// UTF-8 by hand: an AudioWorklet's scope has no TextEncoder or TextDecoder in some browsers.
function utf8Encode(s) {
  const out = [];
  for (const ch of s) {
    const c = ch.codePointAt(0);
    if (c < 0x80) out.push(c);
    else if (c < 0x800) out.push(0xc0 | (c >> 6), 0x80 | (c & 63));
    else if (c < 0x10000) out.push(0xe0 | (c >> 12), 0x80 | ((c >> 6) & 63), 0x80 | (c & 63));
    else out.push(0xf0 | (c >> 18), 0x80 | ((c >> 12) & 63), 0x80 | ((c >> 6) & 63), 0x80 | (c & 63));
  }
  return Uint8Array.from(out);
}
function utf8Decode(b) {
  let s = '';
  for (let i = 0; i < b.length; ) {
    const c = b[i++];
    if (c < 0x80) s += String.fromCodePoint(c);
    else if (c < 0xe0) s += String.fromCodePoint(((c & 31) << 6) | (b[i++] & 63));
    else if (c < 0xf0) { s += String.fromCodePoint(((c & 15) << 12) | ((b[i] & 63) << 6) | (b[i + 1] & 63)); i += 2; }
    else { s += String.fromCodePoint(((c & 7) << 18) | ((b[i] & 63) << 12) | ((b[i + 1] & 63) << 6) | (b[i + 2] & 63)); i += 3; }
  }
  return s;
}

export class Engine {
  static async instantiate(source) {
    // source: a WebAssembly.Module, or the .wasm bytes
    const module = source instanceof WebAssembly.Module ? source : await WebAssembly.compile(source);
    const instance = await WebAssembly.instantiate(module, {});
    return instance.exports;
  }

  // `x` is what instantiate() returned. `rate` is the sample rate of the audio output (the AudioContext's).
  constructor(x, rate, { builtin = true } = {}) {
    this.x = x;
    this.rate = rate;
    this.ptr = builtin ? x.lo_new(rate) : x.lo_new_empty(rate);
    this.scratch = 0;
    this.scratchFrames = 0;
  }

  _str(s, f) {
    const bytes = utf8Encode(s);
    const p = this.x.lo_alloc(bytes.length);
    new Uint8Array(this.x.memory.buffer, p, bytes.length).set(bytes);
    try { return f(p, bytes.length); } finally { this.x.lo_free(p, bytes.length); }
  }

  _check(code) {
    if (code === 0) return;
    const msg = utf8Decode(new Uint8Array(this.x.memory.buffer, this.x.lo_error_ptr(), code));
    throw new Error(msg);
  }

  loadScore(text) { this._check(this._str(text, (p, n) => this.x.lo_load_text(this.ptr, p, n))); }
  play(track) { this._check(this._str(track, (p, n) => this.x.lo_play(this.ptr, p, n))); }
  stop(fadeBeats = 2) { this.x.lo_stop(this.ptr, fadeBeats); }
  setIntensity(v) { this.x.lo_intensity(this.ptr, v); }
  setMode(m) { this._str(m, (p, n) => this.x.lo_mode(this.ptr, p, n)); }
  stinger(name) { this._check(this._str(name, (p, n) => this.x.lo_stinger(this.ptr, p, n))); }
  sfx(name, gain = 1) { this._check(this._str(name, (p, n) => this.x.lo_sfx(this.ptr, p, n, gain))); }

  // Fill `left` and `right` (Float32Arrays of equal length) with the next frames of sound.
  render(left, right) {
    const frames = left.length;
    if (frames > this.scratchFrames) {
      if (this.scratch) this.x.lo_free(this.scratch, this.scratchFrames * 8);
      this.scratch = this.x.lo_alloc(frames * 8);
      this.scratchFrames = frames;
    }
    this.x.lo_render(this.ptr, this.scratch, frames);
    const mem = new Float32Array(this.x.memory.buffer, this.scratch, frames * 2); // re-made each time: memory can grow
    for (let i = 0; i < frames; i++) { left[i] = mem[i * 2]; right[i] = mem[i * 2 + 1]; }
  }

  destroy() {
    if (this.scratch) this.x.lo_free(this.scratch, this.scratchFrames * 8);
    this.x.lo_destroy(this.ptr);
    this.ptr = 0;
  }
}
