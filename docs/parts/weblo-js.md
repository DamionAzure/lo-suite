# weblo-js: scripts for Weblo

[All parts](../DIAGRAMS.md)

## weblo-js: scripts for Weblo: what is in it

![weblo-js: scripts for Weblo: what is in it](../reference/weblo-js/00-map.svg)

**Trade-off:** QuickJS does the language, so only the DOM and browser globals had to be written.

## A script changes the page

![A script changes the page](../reference/weblo-js/10-bridge.svg)

**Trade-off:** Timers only fire when the caller advances them, which is repeatable and needs a driving loop.
