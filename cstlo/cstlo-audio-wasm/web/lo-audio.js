// Main-thread helper: starts an AudioContext, loads the module into an AudioWorklet and gives you the music handle.
//
//   import { LoAudio } from './lo-audio.js';
//   const music = await LoAudio.start();          // call from a click: browsers only allow sound after a gesture
//   music.play('explore'); music.intensity(0.7); music.stinger('win'); music.sfx('hit');
export class LoAudio {
  // `context` lets you bring your own AudioContext (or an OfflineAudioContext, which the browser test uses).
  static async start({ wasmUrl = new URL('./cstlo_audio_wasm.wasm', import.meta.url), builtin = true, context = null } = {}) {
    const ctx = context ?? new AudioContext();
    await ctx.audioWorklet.addModule(new URL('./worklet.js', import.meta.url));
    const module = await WebAssembly.compileStreaming(fetch(wasmUrl));
    const node = new AudioWorkletNode(ctx, 'lo-audio', { numberOfInputs: 0, outputChannelCount: [2] });
    node.connect(ctx.destination);
    const music = new LoAudio(ctx, node);
    const ready = new Promise((resolve, reject) => {
      music._onReady = resolve;
      music._onFail = reject;
    });
    node.port.onmessage = (ev) => {
      if (ev.data.type === 'ready') music._onReady();
      else if (ev.data.type === 'error') {
        if (music.onerror) music.onerror(ev.data.message); else console.warn('lo-audio:', ev.data.message);
        music._onFail(new Error(ev.data.message));
      }
    };
    node.port.postMessage({ type: 'init', module, builtin });
    await ready.catch(() => {});
    return music;
  }

  constructor(ctx, node) { this.ctx = ctx; this.node = node; this.onerror = null; }
  _send(m) { this.node.port.postMessage(m); }
  loadScore(text) { this._send({ type: 'loadScore', text }); }
  play(track) { this._send({ type: 'play', track }); }
  stop(fadeBeats = 2) { this._send({ type: 'stop', fadeBeats }); }
  intensity(value) { this._send({ type: 'intensity', value }); }
  mode(mode) { this._send({ type: 'mode', mode }); }
  stinger(name) { this._send({ type: 'stinger', name }); }
  sfx(name, gain = 1) { this._send({ type: 'sfx', name, gain }); }
  resume() { return this.ctx.resume(); }
  close() { this.node.disconnect(); return this.ctx.close(); }
}
