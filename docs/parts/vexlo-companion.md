# The companion and game windows

[All parts](../DIAGRAMS.md)

## The companion and game windows: what is in it

![The companion and game windows: what is in it](../reference/vexlo-companion/00-map.svg)

**Trade-off:** One package builds the pet and every game window, so they share code and also dependencies.

## One tick of a pet

![One tick of a pet](../reference/vexlo-companion/10-tick.svg)

**Trade-off:** Everything happens on one thread, so slow work (commands, AI) has to run elsewhere and be polled.

## What the body is doing

![What the body is doing](../reference/vexlo-companion/11-state.svg)

**Trade-off:** One state at a time keeps animation simple; tricks and games have to be layered on top of it.

## What you type to a pet

![What you type to a pet](../reference/vexlo-companion/12-typed.svg)

**Trade-off:** Commands only start from the pet's own window, so no file or board message can trigger one.

## Which commands may run

![Which commands may run](../reference/vexlo-companion/13-commands.svg)

**Trade-off:** Only listed lines reach a shell; opening is limited by kind of target, which refuses some harmless files too.

## Asking the AI

![Asking the AI](../reference/vexlo-companion/14-ai.svg)

**Trade-off:** The AI can only suggest what the Book already allows, and every suggestion waits for your yes.

## Moods come from three needs

![Moods come from three needs](../reference/vexlo-companion/15-care.svg)

**Trade-off:** Nothing falls below 10 and time away counts for two days at most: gentle, and with little at stake.

## Three mini games

![Three mini games](../reference/vexlo-companion/16-games.svg)

**Trade-off:** The rules have no window in them, so they are tested alone and drawn separately by the companion.

## Pets noticing each other

![Pets noticing each other](../reference/vexlo-companion/17-friends.svg)

**Trade-off:** Pets need no connection to each other, so they react a moment late.

## How a pet is drawn

![How a pet is drawn](../reference/vexlo-companion/18-costume.svg)

**Trade-off:** Behaviour never knows its costume, so a costume cannot add moves of its own.
