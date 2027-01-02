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
- `border-b-black` and so on give one side of a border another color than the others, and have to come after that of all sides.
- `order-…`, `border-dotted`, `select-none`, `@container` and `@window` do nothing in a skin.

A skin can also have an image, which is there instead of the background, border and edges of the classes before it:

```
+skin s name=button class="…" image=/themes/x/button.png image-2x=/themes/x/button@2x.png image-slice="4 4 4 4" image-version=1
```

`image-slice` and `image-repeat` are as in `background-image-slice` and `background-image-repeat`. The one that fits the display is taken, and the files are only read again if
`image-version` is another. They must be PNGs with at most 256 KB. If one can't be read, the classes count.

`bg-below-bar` has the background color begin where the safe area at the top ends, so that a toolbar is on what is behind the window.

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

Colors that begin with `few-colors-` or `no-grays-`, such as `few-colors-surface`, are what these are on [screens with few
colors](SOFTWARE.md#few-colors), with a gray and without. A palette with any of the first kind has all its colors there as they are, and else `surface`, `control`, `fg`
and so on are black and white.

The `theme` objects say the result, so whoever draws by itself has it as well.

## Edges

`edges` are hard lines around something, from the outside in. Each has a color for the top and left, and one for the bottom and right,
or only one for all sides. With `dotted`, every other pixel of it is there:

```
+view a edges="#ffffff #000000, #dfdfdf #808080"
+view b edges="black, dotted white"
+view c edges="dotted inverted"
```

`inverted` instead of a color is the opposite of what is behind the line, so one can see it on everything, such as an outline that follows
the pointer. A gray in the middle, whose opposite would be nearly the same, gets a much darker or brighter one. On [e-ink](SOFTWARE.md#e-ink) with
few colors, it is black or white. That of lines is only so [without a GPU](SOFTWARE.md), as a GPU can't know what is behind it that
easily: there, the line is made of black and white dots, which one can also see everywhere.

Without `dotted`, the whole line is inverted. Areas have [`backdrop-invert`](LAYERS.md#opposite-colors), also on a GPU.

As classes, they can have the colors of the palette. `_` is a space:

| Class | |
|---|---|
| `edge-raised`, `edge-pressed` | two lines, as if it stuck out, or were pushed in |
| `edge-sunken`, `edge-field` | one or two lines around what is lower |
| `edge-etched` | a groove |
| `edge-[edge-light_edge-dark,#fff_#808080]` | any others |
| `edge-dotted` | one more line of dots in `fg`, a pixel inside of the others, for what has the focus |
| `edge-inverted` | two lines, in which every other pixel has the opposite color of what is behind it |
| `edge-none` | nothing, also no dots |

- A line is as wide as a logical pixel, but always whole pixels of the screen, so it is sharp with any scale. Where two sides meet, each
  has its half of the corner.
- They take no space, and are over the background and below what is inside. There are up to 8.
- They are inside of a `border`. If that is wider than all of them, or at least 3 px, they are at its outside instead, as on the frame of
  a window, and with one side of at least 3 px, also at the others. There can be more of them than such a frame is wide.
- They follow round corners, also those of a circle. The light comes from the top left there, too: half of the corners at the top right
  and the bottom left has the first color, and the other half the second one.

## Lines and checks

`repeating-linear-gradient` works in `background-gradient` and as a class. It has up to 16 colors, with places in `px`, which are
whole pixels of the screen if it isn't tilted. `bg-checks` has squares as large as a logical pixel:

```
+view a class="bg-[repeating-linear-gradient(to_bottom,edge-light_0_1px,edge-dark_1px_2px)]"
+view b class="bg-checks from-white to-surface"
```

With `bg-anchored`, a repeating pattern begins where the parent does, so it stays in its place while the view moves over it, as the ripples in the thumb of
a scroll bar can.

There is one of these for a view, on top of its other background. All that look the same are drawn with the same material, so it
doesn't matter how many there are.

## Materials

`matter-[…]` makes a view out of something: a surface with a grain, in light from the top left, and with an outline of its own. It takes the place of `bg-…`, `border` and `edge-…`.

```
matter-[clay_rough_5px,#d2aa7a_#c0966a]                      raised clay with a crooked outline
matter-[leather_-2px,accent-pressed,#38100c,#f0d080_#8c6420] pressed leather with a dark line, and a gold one in it
matter-[steps_x2,#3c54c0_#101848,#080c28,white]              a frame of pixels that are 2 by 2
```

The first part says what it is, in any order, then come the color, or one for the top and one for the bottom, and then up to 8 lines from the outside in. Each has a color, or
one for the top and left and one for the bottom and right, as with [edges](#edges). With three or more, they are a ramp from the left to the right, such as a rainbow:
`matter-[cut,black,#c43c30_#e0a030_#38a058]`. All parts with more than two share the first ramp.

| | |
|---|---|
| `clay` `tablet` `parchment` `leather` `stone` `metal` `wood` | the grain. A `tablet` is clay that someone has written on, with wedges between ruled lines. They only look like writing. Without any, it is smooth |
| `cut` `steps` `rough` `slab` | what corners are like, which are as large as `rounded-…` says: cut off, steps of pixels, or crooked all around. A `slab` is as if someone had broken it out of a tablet: its sides go in and out by several pixels, with notches, and so does its shadow. Otherwise they are round |
| `3px`, `-3px` | how far it is raised, or pressed in |
| `80%` | how much one sees of the grain. Use less than half of it below text |
| `x2` | how wide lines and steps are |
| `lit-130%` | how bright the lines are. More than 100% is brighter than white can be, as with a lamp, which one sees with [bloom](#bloom) and in HDR |

- `matter-none` takes it away, and a state such as `button-pressed` replaces all of it.
- Views next to each other have different parts of the grain.
- Something raised only gets darker at its own edge. Give it a `shadow-…` for the one below it.
- With few colors, and on [e-ink](SOFTWARE.md#e-ink), only colors, lines and corners are left.
- `window-frame` can have one, which is behind the window then. What is in the window covers it.

The same is drawn with and without a GPU: `libs/raster/src/matter.rs` and `render/matter.wgsl` have to stay the same. Tiles with grains are calculated when something needs them first.

## Bloom

`bloom-[8px_15%]` has light spread from what is bright in a view: 15% of each color is replaced by the same picture with a blur of 8 pixels. So nothing gets brighter
altogether, as in a lens, and thin lines lose some of their light. Give those `lit-130%` or so. `bloom-none` takes it away. The view is drawn on its own for that, as with other
[effects of layers](LAYERS.md), so it is for a few large ones, such as windows and groups, and not for each button.

## Crooked text

`text-tilt` in the palette is up to how many degrees text is turned, from 0 to 5. Each `text` gets an angle of its own, around the middle of its letters, and long ones less, as
their ends would be too far from where they belong.

## Ink

With the class `splash`, a color spreads from where someone presses a view until it covers it, stays while it is held, and fades. It is over
the background and below what is inside, follows round corners, and takes no space. `splash` alone is a bit of `fg`, `splash-white/25` another color, and
`splash-none` takes it away, such as in the skin of something disabled.

- The app isn't told about it, and does nothing for it. It is only drawn while it is there, so it costs nothing on a list with thousands of rows.
- The closest view with the class gets it, unless something inside that takes `pointerdown` or `click` itself, and has no ink, was pressed.
- A finger that turns out to scroll has it fade at once.
- With `reduced-motion`, there is none. Ours has none in any case, it is for skins.

It has nothing to do with [`ripple`](RELIEF.md#ripples), which bends what is behind a view.

## Shadows of text and icons

`text-shadow-[1px_1px_0_white]` has the same letters behind a text, 1 px to the right and below, as disabled text has in some themes.
It is always sharp. `text-shadow` alone is something dark for text on pictures, `text-shadow-white` changes its color, and
`text-shadow-none` takes it away. As a prop, it is `text-shadow="1px 1px white"`. It goes on the text itself, so in skins it is for those of
labels, such as `button-label-disabled`.

`drop-shadow-[1px_1px_0_white]` is the same for a view, and has the shape of what is drawn in it, such as an icon. Each of these is drawn
into a texture first, so it isn't for hundreds of them.

## Text on other colors

Apps don't know what a theme puts behind their text, such as in selected rows of a list. `inside-fg-white` or `inside-fg-on-accent`
in a skin says what `fg` is in everything inside. `fg-muted` and `fg-faint` are the same with 75% and 55% of its opacity. Other colors
stay.

`inside-fg-on-field` and `inside-fg-on-tooltip` are the same as `inside-fg-normal`, unless the palette has these colors. Whatever has `bg-field` and
isn't one of our controls should have it.

`inside-fg-normal` ends that, for what has a background of its own. Our skins of buttons, fields and so on have it, so those of a theme
need it, too. `inside-fg-inherit` takes that back, as in `button-ghost`.
