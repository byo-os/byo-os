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
