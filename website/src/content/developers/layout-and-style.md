---
title: Layout and Style
description: Flexbox, classes in the style of Tailwind CSS, colors with meanings, and motion.
---
If you have written a web page with Tailwind CSS, you know most of this. Layout is flexbox and grid, and `class` takes the names that you would expect.

```byo
+view card class="flex-row items-center gap-3 p-4 rounded-card bg-raised border border-line" {
  +view dot class="w-3 h-3 rounded-full bg-success"
  +view words class="flex-1 min-w-0 flex-col" {
    +text title content="Backup complete" class="font-semibold text-fg truncate"
    +text when content="2 minutes ago" class="text-sm text-fg-muted"
  }
  +button show label="Show"
}
```

Each class is also a prop by itself, for values that you calculate: `width=240 opacity=0.5 translate-x=-12`.

## Colors that mean something

Say what a color is for, not what it is. `bg-surface`, `text-fg`, `bg-accent` and `border-line` are right in the dark, with every theme, and with the accent color that someone has chosen. `bg-zinc-900` and `#1e90ff` also work, and always stay the same.

[All of them](/developers/reference/theme/) are in the reference.

## When it depends

Put a condition in front of a class:

| | |
|---|---|
| `dark:bg-zinc-800` | in the dark |
| `md:flex-row` | if the window has at least 768 pixels |
| `@md:flex-row` | the same for the closest `@container` |
| `phone:hidden` | on a phone |
| `few-colors:border` | on a screen that can’t show a soft edge |
| `motion-reduce:transition-none` | if someone wants less motion |

The compositor looks at these again whenever something changes. The app doesn’t hear of it.

## Motion

Say how something changes, and then change it:

```byo
+view box class="w-16 h-16 rounded-xl bg-accent" transition="translate-x physics-spring(14,2.5)"
@view box translate-x=240
```

There are the easings of CSS, springs by formula with `spring(…)`, and real ones with `physics-spring(…)`, which keep their speed if the target moves while they are on the way. `enter` and `exit` say where something comes from and where it goes.

None of this needs a message for each frame, so it is as smooth over a slow network as it is here.

## Layers

A `layer` is drawn on its own, and then put together with the rest. Inside a view, it can have opacity, blur and glass. At the top level, it is a plane in 3D space, with light, materials and depth. [Layers and effects](/developers/reference/layers/) has the details.

## Writing for every size

Begin with [`navigation-view`](/developers/reference/controls/#navigation), which is a sidebar or one page after the other, depending on the space. An app that is right in a narrow window is right on a [phone](/developers/reference/phones/).
