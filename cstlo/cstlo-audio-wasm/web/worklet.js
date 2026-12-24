// The AudioWorklet half: runs the engine on the audio thread. Loaded by lo-audio.js; do not import it yourself.
import { Engine } from './engine.mjs';

class LoAudioProcessor extends AudioWorkletProcessor {
  constructor() {
    super();
    this.engine = null;
    this.queue = []; // commands that arrive before the engine has finished building its built-in sounds
    this.port.onmessage = (ev) => this.onMessage(ev.data);
  }

  async onMessage(m) {
    if (m.type === 'init') {
      try {
        const x = await Engine.instantiate(m.module);
        this.engine = new Engine(x, sampleRate, { builtin: m.builtin !== false });
        for (const q of this.queue.splice(0)) this.run(q);
        this.port.postMessage({ type: 'ready' });
      } catch (e) {
        this.port.postMessage({ type: 'error', message: String(e) });
      }
    } else if (!this.engine) {
      this.queue.push(m);
    } else {
      this.run(m);
    }
  }

  run(m) {
    const e = this.engine;
    try {
      switch (m.type) {
        case 'loadScore': e.loadScore(m.text); break;
        case 'play': e.play(m.track); break;
        case 'stop': e.stop(m.fadeBeats); break;
        case 'intensity': e.setIntensity(m.value); break;
        case 'mode': e.setMode(m.mode); break;
        case 'stinger': e.stinger(m.name); break;
        case 'sfx': e.sfx(m.name, m.gain ?? 1); break;
      }
    } catch (err) {
      this.port.postMessage({ type: 'error', message: String(err) });
    }
  }

  process(_inputs, outputs) {
    const out = outputs[0];
    if (this.engine && out.length >= 1) {
      const left = out[0];
      const right = out[1] ?? out[0];
      this.engine.render(left, right);
    }
    return true;
  }
}

registerProcessor('lo-audio', LoAudioProcessor);
