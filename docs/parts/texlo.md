# texlo: how the crates fit

[All parts](../DIAGRAMS.md)

## texlo: how the crates fit: what is in it

![texlo: how the crates fit: what is in it](../reference/texlo/00-map.svg)

**Trade-off:** Plugins are separate processes, so one crashing leaves the host running, and every call crosses a socket.

## What runs, and who talks to whom

![What runs, and who talks to whom](../reference/texlo/10-runtime.svg)

**Trade-off:** Everything goes through the hub, so plugins need not know each other and the hub is the one point of failure.

## Setting a key

![Setting a key](../reference/texlo/11-set.svg)

**Trade-off:** The writer is not sent its own change, and a client that stops reading loses replies instead of stalling the hub.

## The 64-byte header

![The 64-byte header](../reference/texlo/12-wire.svg)

**Trade-off:** A fixed header lets the hub route without reading values; 23 bytes are spent on room to grow.

## Where a key is kept

![Where a key is kept](../reference/texlo/13-registry.svg)

**Trade-off:** One file per key is easy to inspect and back up, and costs a disk block even for tiny values.

## A plugin's life

![A plugin's life](../reference/texlo/14-plugin.svg)

**Trade-off:** Giving up after several quick exits protects the machine, and a plugin then needs a manual start.

## A line typed in the shell

![A line typed in the shell](../reference/texlo/15-shell.svg)

**Trade-off:** The screen never freezes on a slow plugin, so each request needs its own timeout.
