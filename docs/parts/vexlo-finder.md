# finder

[All parts](../DIAGRAMS.md)

## finder: what is in it

![finder: what is in it](../reference/vexlo-finder/00-map.svg)

**Trade-off:** Guessing where a library sits saves typing, and a wrong guess can only be fixed by an override.

## Where a sibling library is looked for

![Where a sibling library is looked for](../reference/vexlo-finder/10-order.svg)

**Trade-off:** The search is narrow on purpose, because loading a library runs its code.
