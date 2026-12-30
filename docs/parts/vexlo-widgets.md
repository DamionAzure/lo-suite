# The desktop widgets

[All parts](../DIAGRAMS.md)

## The desktop widgets: what is in it

![The desktop widgets: what is in it](../reference/vexlo-widgets/00-map.svg)

**Trade-off:** Every widget is its own small window, so menus and drawing have to fit inside each one.

## One frame, many bodies

![One frame, many bodies](../reference/vexlo-widgets/10-frame.svg)

**Trade-off:** A widget only draws and answers clicks, so anything the frame does not pass on needs a new Body method.

## The pomodoro cycle

![The pomodoro cycle](../reference/vexlo-widgets/11-pomodoro.svg)

**Trade-off:** The timer only counts the time it is given, so it is easy to test and keeps no clock of its own.

## A timer that pets hear

![A timer that pets hear](../reference/vexlo-widgets/12-timer-pets.svg)

**Trade-off:** Widgets and pets share only word messages, so either works without the other.

## Your own music

![Your own music](../reference/vexlo-widgets/13-playlist.svg)

**Trade-off:** The list is capped at 5000 files, which bounds the walk through a very large folder.

## The jewel case controls

![The jewel case controls](../reference/vexlo-widgets/14-case.svg)

**Trade-off:** With no buttons the object is the player, so each control has to be found by trying it.

## Reading the meters

![Reading the meters](../reference/vexlo-widgets/15-meters.svg)

**Trade-off:** Elsewhere than Linux the widget says so instead of showing made-up numbers.

## The right-click menu

![The right-click menu](../reference/vexlo-widgets/16-menu.svg)

**Trade-off:** A menu cannot leave its window, so the window itself has to move and resize.
