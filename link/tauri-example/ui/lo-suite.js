// The page's side of the translation layer: `loSuite.on(...)` to hear lo-suite, and a few calls to talk back.
// Needs "withGlobalTauri": true in tauri.conf.json.
const loSuite = (() => {
  const { invoke } = window.__TAURI__.core;
  const handlers = {};
  window.__TAURI__.event.listen('lo-suite', ({ payload }) => {
    (handlers[payload.event] || []).forEach((fn) => fn(payload));
  });
  return {
    on(event, fn) { (handlers[event] ||= []).push(fn); },
    say: (text) => invoke('lo_say', { text }),
    at: (name, x, asleep) => invoke('lo_at', { name, x, asleep }),
    hello: (from, to) => invoke('lo_hello', { from, to }),
  };
})();
