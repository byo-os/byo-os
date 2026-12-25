# Colors

Colors have names for what they are for. What they look like is up to the
[`appearance`](../../services/DESKTOP.md#appearance) object: dark or light, which accent color,
and how much contrast. If it changes, so does everything that uses these names, without any
program having to do something.

```
+view card class="bg-raised border border-line rounded-xl p-4" {
  +text title content="Hello" class="text-fg"
  +text more content="It looks right in the dark, too" class="text-fg-muted text-sm"
}
```

They work like the other colors of classes, as in `bg-accent/50` or `border-t-line`.

| Name | What for |
|---|---|
| `backdrop` | behind windows |
| `surface` | what is behind everything in a window |
| `raised` | what lies on it: cards, menus, side bars |
| `field` | where one can write |
| `titlebar`, `titlebar-inactive` | |
| `control`, `control-hover`, `control-pressed` | buttons and so on |
| `hover` | behind something without its own background, while the pointer is there |
| `line`, `line-faint`, `line-strong` | borders of cards, between parts, and of controls |
| `fg`, `fg-muted`, `fg-faint` | text, less important text, and hints |
| `accent`, `accent-hover`, `accent-pressed` | what matters most |
| `on-accent` | text on that. White or black, whichever can be read |
| `selected`, `selected-inactive` | behind what is selected, with and without the focus |
| `danger`, `danger-hover`, `danger-pressed`, `on-danger` | what can't be undone |
| `success`, `warning` | |

Programs that should always look the same use fixed colors such as `bg-zinc-900`. Props such as
`background-color` only have fixed colors.

With `reduced-motion`, transitions of sizes, places and so on don't take any time. Those of colors
and opacity do.

## Corners and sizes

These have names as well, so that controls look alike wherever they come from:

| Classes | |
|---|---|
| `rounded-control`, `rounded-check`, `rounded-item`, `rounded-menu`, `rounded-card`, `rounded-window` | corners of buttons and fields, check boxes, one of a list or menu, and so on |
| `px-control`, `px-field`, `px-item`, `p-menu`, and `gap-group` between what belongs together | paddings. All that takes one can have any of them |
| `h-control`, `h-item`, `w-check` and `h-check`, `h-track` | heights. They grow with `text-scale` |

## Classes for some appearances only

A class can have what it depends on in front of it, or several of these:

| | Counts |
|---|---|
| `dark:`, `light:` | with that `color-scheme` |
| `contrast-more:` | with `contrast=high` |
| `motion-reduce:`, `motion-safe:` | with and without `reduced-motion` |

```
+view logo class="bg-white dark:bg-zinc-800 motion-safe:transition-all"
```

If `text-scale` changes, all text gets larger or smaller. Views that should fit around it
shouldn't have a fixed height then.

## For those who draw by themselves

Whoever doesn't use views, but wants to look like everything else, can observe `theme`. The
compositor has one for the dark and one for the light, with all of these colors as `#rrggbb` or
`#rrggbbaa`, corners such as `control-radius=8` and sizes such as `control-size=34`,
`control-padding=16`, the `font`, `monospace-font` and `font-size` in pixels, and with the current accent color and contrast. The flag `current` is on the one that
everything has right now:

```
+theme compositor:theme-dark color-scheme=dark current surface="#18181b" fg="#f4f4f5" …
+theme compositor:theme-light color-scheme=light surface="#fafafa" fg="#18181b" …
```

[`byo-toolkits`](../../services/toolkits/TOOLKITS.md) makes themes for GTK and Qt from it.
