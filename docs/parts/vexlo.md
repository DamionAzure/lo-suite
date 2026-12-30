# vexlo: the window library

[All parts](../DIAGRAMS.md)

One copy of ratatui-wgpu is vendored in vexlo/vendor.

## vexlo: the window library: what is in it

![vexlo: the window library: what is in it](../reference/vexlo/00-map.svg)

**Trade-off:** Apps are plain Rust behind one trait, so each shell has to be written once per platform.

## An app, the shell and two renderers

![An app, the shell and two renderers](../reference/vexlo/10-context.svg)

**Trade-off:** An app never touches windowing, so anything the shell does not offer through App is out of reach.

## One frame

![One frame](../reference/vexlo/11-frame.svg)

**Trade-off:** The GPU path redraws continuously, which is simple and costs battery while nothing changes.

## Where pointer and keys go

![Where pointer and keys go](../reference/vexlo/12-input.svg)

**Trade-off:** Two paths let simple apps handle clicks only; an app that wants both must not count a click twice.

## The message board

![The message board](../reference/vexlo/13-bus.svg)

**Trade-off:** A text file needs no server or sockets, but a message is only seen when someone polls, and old ones are lost.
