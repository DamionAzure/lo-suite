# Countant: a VarLed viewer

[All parts](../DIAGRAMS.md)

## Countant: a VarLed viewer: what is in it

![Countant: a VarLed viewer: what is in it](../reference/vexlo-countant/00-map.svg)

**Trade-off:** The VarLed library is loaded at run time, so the app builds without it and fails only when opened.

## Countant: watching a VarLed region

![Countant: watching a VarLed region](../reference/vexlo-countant/10-how.svg)

**Trade-off:** Polling sees the latest value only; changes between two reads are not counted.
