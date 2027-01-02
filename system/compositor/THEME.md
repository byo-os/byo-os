# Colors

Colors have names for what they are for. What they look like is up to the
[`appearance`](../../services/DESKTOP.md#appearance) object: dark or light, which accent color,
and how much contrast. If it changes, so does everything that uses these names, without any
program having to do something. A [theme](THEMES.md) can have other colors, corners and sizes, and change what buttons, menus and so
on look like.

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
| `field`, `on-field` | where one can write, and text there, which is `fg` unless a theme says something else |
| `tooltip`, `on-tooltip` | tooltips |
| `titlebar`, `titlebar-inactive` | |
| `titlebar-end`, `titlebar-inactive-end` | the same, unless a theme has a title bar that goes from one color to another |
| `on-titlebar`, `on-titlebar-inactive` | text on these |
| `control`, `control-hover`, `control-pressed` | buttons and so on |
| `control-line`, `accent-hover-line` … | the outline of something with the color before `-line`. It is hardly visible, but clear with high contrast |
| `hover` | behind something without its own background, while the pointer is there |
| `line`, `line-faint`, `line-strong` | borders of cards, between parts, and of controls |
| `fg`, `fg-muted`, `fg-faint` | text, less important text, and hints |
| `accent`, `accent-hover`, `accent-pressed` | what matters most |
| `accent-light` | a lighter one, such as for a light that is on |
| `on-accent` | text on that. White or black, whichever can be read |
| `highlight` | behind the item of a menu that the pointer is on. It has the accent color, or none if that is `multicolor`. One sees through it, so text on it stays `text-fg` |
| `selected`, `selected-inactive` | behind what is selected, with and without the focus |
| `row-selected` | behind the selected row of a sidebar: as `control`, but darker on screens with black and white only, where that is white. Themes give the skin `side-item-selected` something else instead |
| `danger`, `danger-hover`, `danger-pressed`, `on-danger` | what can't be undone |
| `success`, `warning` | |
| `edge-light`, `edge-lighter`, `edge-dark`, `edge-darker` | of [hard edges](THEMES.md#edges) |

### Accent colors of apps

A view can say `accent="#b4570b"`, and everything in it has that accent color, also what daemons draw there: `accent`, `on-accent`,
`selected`, `highlight` and so on. `accent=usual` ends that for a part. It only counts while the `appearance` has the flag
`app-accents`, which the [settings](../../services/settings/SETTINGS.md#accent-colors) decide about.

A menu that belongs to something else has `accent-from=<id of that>`. That is only looked up when it is made or changes.

If the theme has accent colors of its own, the one whose hue is the nearest counts instead, with all colors that belong to it, such
as those of title bars. These are `palette` objects with `for-accent`:

```
+palette p1 for-accent="#386a20" color-scheme=light accent="#386a20" surface="#f7fbf2" titlebar="#f7fbf2" …
```

Apps don't do this by themselves. They have `X-BYO-Accent` in their `.desktop` file, and what draws their windows, menus and so on
says it, see [`APPS.md`](../../services/apps/APPS.md#accent-colors).

Programs that should always look the same use fixed colors such as `bg-zinc-900`. Props such as
`background-color` only have fixed colors.

### Gradients

Classes for them work as in Tailwind: `bg-linear-to-b from-accent via-white/50 via-30% to-transparent`, `bg-linear-45`,
`bg-radial` from the middle to the corners, and `bg-conic` around it. They can have the colors above. With more stops, or
another place for the middle, `background-gradient` takes what CSS does, and also the names of colors:

```
+view sky background-gradient="linear-gradient(to top, #fde68a, #38bdf8 40%, #1e3a8a)"
+view spot background-gradient="radial-gradient(circle 40px at 30% 30%, white, transparent), linear-gradient(red, blue)"
```

A `background-image` that is only a shape in white can have a color: `background-image-color=fg` is that of the text around it, and it
takes all that classes such as `bg-` do.

One in color can say with `background-image-key="#3b82f6"` which of its colors is that of a symbol. Where that is hard to see, as in a selected
row or a title bar of nearly the same color, it has the color of the text there instead (`style/legible.rs`). Only the parts right on the
background change: scissors keep their red handles, and an arrow on a folder stays as it is. This is for pictures of up to 128 × 128
pixels in skins with `inside-fg-…`. `byo-icons` says it for all symbols.

A gradient is on top of the background color, and below a `background-image`. There are up to 8 for a view, the first one on top.
CSS mixes colors in sRGB unless one says `in oklab`, which classes always do. Transitions don't work for gradients, and
those of something with `relief` or `bubble` can't be seen. For lines that repeat, see
[`THEMES.md`](THEMES.md#lines-and-checks).

With `reduced-motion`, transitions of sizes, places and so on don't take any time. Those of colors,
opacity and `backdrop-blur` do.

## Corners and sizes

These have names as well, so that controls look alike wherever they come from:

| Classes | |
|---|---|
| `rounded-control`, `rounded-check`, `rounded-item`, `rounded-menu`, `rounded-card`, `rounded-window` | corners of buttons and fields, check boxes, one of a list or menu, and so on |
| `px-control`, `px-field`, `px-item`, `p-menu`, and `gap-group` between what belongs together | paddings. All that takes one can have any of them |
| `px-control-sm`, `px-control-lg`, `px-control-xl` | those of buttons in other sizes |
| `px-toolbar`, `gap-tool` | the sides of a toolbar (`px-safe-top-or-toolbar`), and between what is in it |
| `p-sidebar`, `px-side-item` | around the list at the side of a window, and in each of its lines |
| `p-list`, `px-tab`, `px-card`, `px-status` | around what is in a list, and in a tab, a card, and the line at the bottom of a window |
| `p-page`, `p-dialog`, `gap-stack` | around all that is in a window or a dialog, and between things below each other, such as a title and its card |
| `pl-document-tab`, `p-switcher`, `px-switcher-item`, `pl-shortcut`, `inset-tool-back`, `w-scroll-bar` | a tab with a document, the switcher and a window in it, before the keys in a menu, around what is behind a button in a group, and what a scroll bar takes from what scrolls |
| `gap-buttons` | between the buttons of a dialog |
| `h-toolbar`, `h-toolbar-md`, `h-toolbar-sm` | toolbars: 52, 48 and 44 px. Usually as `h-safe-top-or-toolbar` |
| `h-tool`, `w-tool-wide`, `h-tool-field`, `h-document-bar`, `h-document-tab`, `h-list-header` | what is in toolbars, a button in a group, a field there, the tabs of documents and the bar around them, and the names of columns. None of these grow with `text-scale` |
| `h-control`, `h-item`, `w-check` and `h-check`, `h-track` | heights. They grow with `text-scale` |
| `h-control-sm`, `h-control-lg`, `h-control-xl` | those of controls in other sizes |

Controls are as high as on a Mac: 24 px, and 20, 28 or 36 px if they are small, large or extra large. All that
can be next to each other in a row (buttons, `select`, `text-field`, `segmented`, `stepper`) has the same height.

### Corners inside of others

`rounded-concentric` gives something the same center for its corners as those of what it is in, so
that the space between the two is as wide around the corner as it is along the edges:

```
+view menu class="rounded-menu border p-1" {
  +view one class="rounded-concentric" { … }
}
```

- What it is in is the closest thing around it that is rounded, however much is between them.
- The radius is that of it, minus how far away the closer edge is. That comes from the layout, so
  it has borders, paddings and gaps in it, and stays right if any of them change. All items of a
  list get the same, not only the first and the last one.
- `rounded-concentric-item`, `rounded-concentric-md` and so on are at least as round as that name
  says, for what is too far inside.
- `rounded-t-concentric` or `rounded-br-concentric-sm` is for some corners. As a prop, it is
  `border-radius=concentric` or `border-radius="concentric(6) 0 0 concentric(6)"`.
- It isn't for what touches the edges, such as rows of a list without a padding. They get the whole
  radius then, each of them. Use `overflow-clip` on the container for those.
- With [`clip-corners`](LAYERS.md#effects), it is for cutting off what sticks out where the container ends, so a corner that
  only touches an edge stays square: below a title bar, both at the top, and next to a sidebar, also the one at the bottom left.

CSS has nothing like it yet, but there is a [proposal](https://github.com/w3c/csswg-drafts/issues/7707).
SwiftUI has it as `concentric(minimum:)`.

## What is covered

Classes such as `pt-safe` make space for what is on top of a view. See
[`SAFE_AREAS.md`](SAFE_AREAS.md).

## Classes for some appearances only

A class can have what it depends on in front of it, or several of these:

| | Counts |
|---|---|
| `dark:`, `light:` | with that `color-scheme` |
| `multicolor:` | without an accent color that someone has chosen |
| `contrast-more:` | with `contrast=high` |
| `motion-reduce:`, `motion-safe:` | with and without `reduced-motion` |
| `phone:`, `desktop:` | on [phones](../../services/PHONES.md), and everywhere else. It is about the object, see [`SCREENS.md`](SCREENS.md#a-phone-among-them) |
| `gpu:`, `software:` | with and without a [GPU](SOFTWARE.md) |
| `flat:` | if nothing is blurred or mirrored behind glass |
| `few-colors:` | if there are so few that edges aren't smooth and most colors are made of dots: less than 256, or less than 8 grays |
| `no-grays:` | if there are only black, white and maybe inks such as red, but no gray: with black and white, CGA, and most e-ink with colors |
| `gray:`, `mono:` | if there are only grays, and only two colors |
| `eink:` | on e-ink, where nothing should move that doesn't have to |

```
+view logo class="bg-white dark:bg-zinc-800 motion-safe:transition-all"
```

## Classes for some sizes only

The same way, classes can depend on how much space there is, as in Tailwind:

```
+view page class="flex flex-col md:flex-row" { +view side class="w-full md:w-64" }
+view card class="@container" { +view picture class="hidden @sm:block" }
```

| | Counts |
|---|---|
| `sm:`, `md:`, `lg:`, `xl:`, `2xl:` | if the window is at least 640, 768, 1024, 1280 or 1536 px wide |
| `@xs:`, `@sm:`, `@md:` … `@7xl:` | the same for the closest view with `@container`: 320, 384, 448 … 1280 |
| `max-md:`, `@max-md:` | if it is narrower than that |

What counts as the window is a view with the class `@window`. The content of every `app-window` is
one, and without any it is the screen. Give these to views that are as wide as what is around them,
not as what is in them: that would change again with each step.

If `text-scale` changes, all text gets larger or smaller. Views that should fit around it
shouldn't have a fixed height then.

## For those who draw by themselves

Whoever doesn't use views, but wants to look like everything else, can observe `theme`. The
compositor has one for the dark and one for the light, with all of these colors as `#rrggbb` or
`#rrggbbaa`, corners such as `control-radius=6` and sizes such as `control-size=24`,
`control-padding=12`, the `font`, `monospace-font` and `font-size` in pixels, and with the current accent color and contrast. The flag `current` is on the one that
everything has right now:

```
+theme compositor:theme-dark color-scheme=dark current surface="#18181b" fg="#f4f4f5" …
+theme compositor:theme-light color-scheme=light surface="#fafafa" fg="#18181b" …
```

[`byo-toolkits`](../../services/toolkits/TOOLKITS.md) makes themes for GTK and Qt from it.

## When the look changes

When there is another theme, or everything gets dark or light, programs draw themselves again one after the other. So that nobody sees that, the compositor
keeps the last picture on top (`render/cover.rs`) until nothing new has come for 0.1 seconds, or 0.6 at most. Then the picture fades, or for another theme, opens
in a circle around the pointer. It only ever fades with `reduced-motion`, and nothing of it is there while the screen is locked. This is so for `theme`, `theme-accent`,
`color-scheme`, `accent`, `contrast`, `text-scale` and `icon-theme` of the `appearance`, and for `skin` and `palette` objects.
