# link: join the message board

[All parts](../DIAGRAMS.md)

## link: join the message board: what is in it

![link: join the message board: what is in it](../reference/link/00-map.svg)

**Trade-off:** It copies the board format instead of depending on vexlo, so a test has to keep the two in step.

## A Tauri pet beside lo-suite

![A Tauri pet beside lo-suite](../reference/link/10-tauri.svg)

**Trade-off:** The page never touches files; anything new it should hear has to pass through the translation layer.

## Board lines and what they become

![Board lines and what they become](../reference/link/11-events.svg)

**Trade-off:** Unknown kinds arrive as Other, so a newer suite does not break an older pet.
