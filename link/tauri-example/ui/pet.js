// A very small companion that shows what joining lo-suite looks like. Replace it with your own.
const NAME = 'Pixel';
const pet = document.getElementById('pet');
const bubble = document.getElementById('bubble');
let hide;

function say(text) {
  bubble.textContent = text;
  bubble.hidden = false;
  clearTimeout(hide);
  hide = setTimeout(() => { bubble.hidden = true; }, 3500);
}

function hop() {
  pet.classList.remove('hop');
  void pet.offsetWidth; // start the animation again
  pet.classList.add('hop');
}

loSuite.on('timer-done', () => { hop(); say("Time's up!"); });
loSuite.on('alarm', () => { hop(); say('Your alarm!'); });
loSuite.on('focus-start', () => { pet.classList.add('quiet'); say('Focus time. Shh.'); });
loSuite.on('focus-pause', () => pet.classList.remove('quiet'));
loSuite.on('focus-done', () => { pet.classList.remove('quiet'); hop(); say('Well done!'); });
loSuite.on('break-start', () => { pet.classList.remove('quiet'); say('Break time!'); });
loSuite.on('music', (m) => pet.classList.toggle('dance', m.on));
loSuite.on('hello', (m) => {
  if (m.to === NAME) { hop(); say(`Hi, ${m.name}!`); }
});

// greet each lo-suite pet once, and say hello back through its own bubble
const met = new Set();
loSuite.on('pet-at', (m) => {
  if (m.name === NAME || met.has(m.name) || m.on) return;
  met.add(m.name);
  loSuite.hello(NAME, m.name);
  say(`Hello, ${m.name}!`);
});

// tell the pets where this window is, so they can come over
setInterval(async () => {
  const at = await window.__TAURI__.window.getCurrentWindow().outerPosition();
  loSuite.at(NAME, at.x, pet.classList.contains('quiet'));
}, 2000);

// drag only once the pointer has moved, so that a double click still arrives (Tauri's own drag region would take it)
let pressed = null;
pet.addEventListener('mousedown', (e) => { if (e.button === 0) pressed = [e.clientX, e.clientY]; });
window.addEventListener('mouseup', () => { pressed = null; });
window.addEventListener('mousemove', (e) => {
  if (pressed && e.buttons === 1 && Math.hypot(e.clientX - pressed[0], e.clientY - pressed[1]) > 4) {
    pressed = null;
    window.__TAURI__.window.getCurrentWindow().startDragging();
  }
});
pet.addEventListener('dblclick', () => { hop(); loSuite.say(`${NAME} says hi!`); });
say('Hi, I came from Tauri.');
