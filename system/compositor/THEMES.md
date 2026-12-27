# Themes

[`THEME.md`](THEME.md) has names for colors, corners and sizes. A theme can say what these are, and what whole classes of things look
like, such as all buttons. It is made of objects, which `byo-settings` makes from a file. What is in such a file, and which skins there
are, is in [`assets/themes/THEMES.md`](../../assets/themes/THEMES.md).

```
+skin skin-button name=button class="bg-control edge-raised"
+palette palette-light color-scheme=light surface="#c0c0c0" control-radius=0 control-size=23
```

Everything looks different at once if these change, and as always without them. If there are several with the same name or color
scheme, the one that was made last counts.

## Skins

The class `skin-button` stands for all the classes that the skin `button` has, at the place where it is: what comes later in the same
`class` counts more. Without a skin object, those in [`style/skins.rs`](src/style/skins.rs) count. A name that nobody knows does nothing.

- States are more classes, as in `skin-button skin-button-hover`.
- In a skin, classes can begin with `dark:`, `contrast-more:` and so on, but it can't have other skins in it.
- A daemon keeps classes for the layout to itself, such as `flex-row` or `h-control`. Only what is about the looks belongs in a skin.
- `order-…`, `border-dotted`, `select-none`, `@container` and `@window` do nothing in a skin.

## Palettes

A palette has the same props as the `theme` objects: colors, `control-radius`, `control-size`, `control-padding`, `font`,
`monospace-font`, `font-size` and so on. What it doesn't say is as always, and colors that depend on others, such as
`accent-hover`, follow these. Without a `color-scheme`, it is for both. If there is none for one of them, everything has the other,
whatever `appearance` says.

| | |
|---|---|
| `corners=square` | Classes like `rounded-md` do nothing, unless `rounded-always` is there, too |
| `effects=flat` | No `bubble`, `relief`, `mirror`, `ripple` and `backdrop-blur`, and no shadows that are blurred |
| `font-size` | that of `text-sm`, which controls have. Other sizes that have a name go with it |

The `theme` objects say the result, so whoever draws by itself has it as well.

## Edges

`edges` are hard lines around something, from the outside in. Each has a color for the top and left, and one for the bottom and right,
or only one for all sides. With `dotted`, every other pixel of it is there:

```
+view a edges="#ffffff #000000, #dfdfdf #808080"
+view b edges="black, dotted white"
```

As classes, they can have the colors of the palette. `_` is a space:

| Class | |
|---|---|
| `edge-raised`, `edge-pressed` | two lines, as if it stuck out, or were pushed in |
| `edge-sunken`, `edge-field` | one or two lines around what is lower |
| `edge-etched` | a groove |
| `edge-[edge-light_edge-dark,#fff_#808080]` | any others |
| `edge-dotted` | one more line of dots in `fg`, inside of the others, for what has the focus |
| `edge-none` | nothing, also no dots |

- A line is as wide as a logical pixel, but always whole pixels of the screen, so it is sharp with any scale. Where two sides meet, each
  has its half of the corner.
- They take no space, and are over the background and below what is inside. There are up to 8.
- They are inside of a `border`. If that is wider than all of them, they are at its outside instead, as on the frame of a window.
- They are straight. Round corners cut them off.

## Lines and checks

`repeating-linear-gradient` works in `background-gradient` and as a class. It has up to 16 colors, with places in `px`, which are
whole pixels of the screen if it isn't tilted. `bg-checks` has squares as large as a logical pixel:

```
+view a class="bg-[repeating-linear-gradient(to_bottom,edge-light_0_1px,edge-dark_1px_2px)]"
+view b class="bg-checks from-white to-surface"
```

There is one of these for a view, on top of its other background. All that look the same are drawn with the same material, so it
doesn't matter how many there are.

## Text on other colors

Apps don't know what a theme puts behind their text, such as in selected rows of a list. `inside-fg-white` or `inside-fg-on-accent`
in a skin says what `fg` is in everything inside. `fg-muted` and `fg-faint` are the same with 75% and 55% of its opacity. Other colors
stay.

`inside-fg-normal` ends that, for what has a background of its own. Our skins of buttons, fields and so on have it, so those of a theme
need it, too. `inside-fg-inherit` takes that back, as in `button-ghost`.
