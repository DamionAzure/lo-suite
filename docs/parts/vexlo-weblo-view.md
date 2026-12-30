# weblo-view: Weblo in a window

[All parts](../DIAGRAMS.md)

## weblo-view: Weblo in a window: what is in it

![weblo-view: Weblo in a window: what is in it](../reference/vexlo-weblo-view/00-map.svg)

**Trade-off:** It draws its own paint list instead of embedding a browser engine, so only what it implements works.

## From page to pixels

![From page to pixels](../reference/vexlo-weblo-view/10-pipeline.svg)

**Trade-off:** Taffy lays out boxes but not text, so inline formatting is done here and is deliberately small.

## A tap, and what follows

![A tap, and what follows](../reference/vexlo-weblo-view/11-events.svg)

**Trade-off:** A change to the document triggers a new layout, which is simple and grows with the page.
