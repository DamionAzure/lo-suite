# cstlo-audio-wasm

[All parts](../DIAGRAMS.md)

## cstlo-audio-wasm: what is in it

![cstlo-audio-wasm: what is in it](../reference/cstlo-audio-wasm/00-map.svg)

**Trade-off:** A plain C interface needs no binding generator, and the JavaScript has to copy memory by hand.

## Sound in a web page

![Sound in a web page](../reference/cstlo-audio-wasm/10-web.svg)

**Trade-off:** Audio runs on its own thread, so every change from the page travels as a message.
