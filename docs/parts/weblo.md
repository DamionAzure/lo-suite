# Weblo: the web engine

[All parts](../DIAGRAMS.md)

## Weblo: the web engine: what is in it

![Weblo: the web engine: what is in it](../reference/weblo/00-map.svg)

**Trade-off:** Everything is written from the specifications with no dependencies, so coverage grows one feature at a time.

## From source to computed styles

![From source to computed styles](../reference/weblo/10-pipeline.svg)

**Trade-off:** Weblo stops at styles: layout and drawing belong to whoever uses it.

## What the cascade weighs

![What the cascade weighs](../reference/weblo/11-cascade.svg)

**Trade-off:** calc(), most shorthands and animations are not evaluated, so pages that rely on them look different.

## Does a selector match?

![Does a selector match?](../reference/weblo/12-selector.svg)

**Trade-off:** Right to left rejects most elements at the first step.
