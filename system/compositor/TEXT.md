# Text

A `text` has its words in `content`, and looks as `class` says. It can wrap into several lines, unless it has
`whitespace-nowrap`. All positions in it are numbers of characters, as people who write programs count them
(Unicode code points).

With `truncate`, it is on one line, and ends with an ellipsis if there isn't enough space. Classes for where it is
among others work as for views: `hidden`, `flex-1`, `shrink-0`, `w-24`, `max-w-full`, `self-end`, margins and paddings. For a
background, a border or a height, put it into a view.

Lines can also go from top to bottom, for Japanese and Mongolian, see [`VERTICAL.md`](VERTICAL.md).

## Parts in other styles

```
+text t content="Not everything is bold" spans="18-22 font-bold, 4-14 italic text-accent"
```

`spans` are ranges, without the end, with more classes for them. Where they overlap, all of them count. Weights,
families, sizes and colors of text work, `italic`, `underline` and `line-through`.

## Fonts

`font-family` is a list as in CSS, or a class such as `font-mono`. It can have our fonts and those of the system,
which `byo-fonts` lists (see [`FONTS.md`](../../services/fonts/FONTS.md)). The first one that is there counts, and
characters that it doesn't have come from others.

| Prop | |
|---|---|
| `font-weight`, `font-style`, `font-stretch` | as in CSS. The closest one that the family has is used |
| `font-variation-settings` | axes of variable fonts: `"wght 350, wdth 80"`. The size and the weight are set without that |

A font that isn't installed can be shown with a `font` object, for as long as that is there:

```
+font new path="/home/ana/Downloads/Lato.ttf"
+text t content="Hello" font-family="$font(new), sans-serif"
```

| Prop | |
|---|---|
| `path` | A file in TrueType or OpenType format, or a collection of them, of up to 64 MB. All `font` objects can have 256 MB together |
| `index` | Which one in a collection, 0 otherwise |

The file is read when the object is made or changed, not later. If it isn't a font, the next one in the list is used.

After fonts were installed or removed, `font-library` objects have another `version`, and the compositor looks for
all fonts of the system again. Text that uses them changes without anyone doing something for it.

### Without smooth edges

With `text-smoothing=off` of [`appearance`](../../services/DESKTOP.md#appearance), letters are made of whole pixels, as they always are on
[screens with few colors](SOFTWARE.md#e-ink). With a number, only those of text that is smaller than that many pixels of the display are: `18` is about
what Windows and Mac OS did when they began to have smooth text. This works with and without a GPU, and only makes sense on displays that aren't sharp. Text can become a bit wider
or narrower, as each letter is a whole number of pixels wide. Text that is scaled or turned looks rough.

### Smooth edges

Letters are drawn for the quarter of a pixel that they begin at, and put at a whole one, with and without a GPU. Moving their pictures by parts of a pixel would blur
them. On displays with less than 1.5 pixels for a logical one, such as those at 100%, or with [larger pixels](SCALE.md#larger-pixels), flat strokes are also put onto
whole rows, as “slight” hinting of FreeType does. Upright ones stay where they are, so letters keep their shape and width.

Everything is mixed as light, which is right for shapes, but dark strokes on something light that are thinner than a pixel become faint, and light ones on something dark
heavy. So what a letter covers of a pixel is changed by how light its color is, as if what is behind it were the opposite. With `text-contrast=1`, which is usual, dark text
looks as on systems that mix sRGB, which are nearly all. Light text gets half of that. `0` is without it, and `2` the most. `letter_light` of `byo-raster` and `Letters` of
our copy of `bevy_ui_render` are the same.

Fonts that are made of pixels, which are those with `pixel-size` in `fonts.toml`, only have sizes at which each of these is one or more whole ones of the display. Text that asks
for one by name gets the nearest of them, so it can be a bit smaller or larger than it says.

### With the strips of an LCD

A pixel of most LCDs is a red, a green and a blue strip next to each other. With `text-smoothing=subpixel`, letters have another edge for each of them, which makes
them sharper from left to right, as ClearType of Windows did. `subpixel-bgr` is for displays whose blue strip is the first. Nothing finds that out, so it is never
on by itself. It makes sense for displays that aren't sharp and have such strips, which most OLEDs and everything that is turned on its side don't.

What a strip covers is spread over five of them, as one would see colors otherwise. `text-sharpness` says how much: with `0`, there are hardly any colors, `0.5` is what
FreeType does, and with `1`, letters are as sharp as they can be, but with colored edges. What is best depends on the display and on who looks at it.

With a GPU, it has to be able to blend with two sources, which those with Metal, DirectX 12 and nearly all with Vulkan can. Letters are as usual where the strips would be at
the wrong places:

- if a picture is made smaller for the display, also that of a single layer or view that is shown smaller than it is, or pixels are [larger](SCALE.md#larger-pixels), as each of them then has whole pixels of the display, or if the screen or the
  text is turned
- without a GPU, in parts of groups with nothing opaque behind them, as there is only one alpha. With one, their colors are a bit different there
- on paper and with few colors

A screenshot has the colors, too, which look wrong if it is enlarged.

## Larger and smaller

Text in a view with a `scale` stays laid out as it was, so its lines end at the same letters. Its letters are drawn again in the size that one sees
(`text/sharp.rs`), so they are as sharp as any. That is how pages of a fixed size can be zoomed, as in `byo-reader`.

- Their edges, contrast and [strips](#with-the-strips-of-an-lcd) are those of other letters. Each is drawn for the part of a pixel of the screen that it begins at.
- While the scale or place changes, the pictures of letters that are there are stretched and moved. Sharp ones come once it has been the same for 3 frames. New texts
  have them at once.
- It is done for scales from 0.75 on, except for those that are nearly 1. Below that, all of it is made smaller, see [`LAYERS.md`](LAYERS.md#what-is-scaled-down).
- Letters that would be higher than 400 pixels are stretched, and so are those without smooth edges.
- The pictures of these letters aren't with those of others, and all are forgotten once there are more than 48 sizes.

Without a GPU, it is the same.

## Marks

What is drawn behind or over text without changing where anything is:

```
+text t content="Hello wrold" marks="3 bg-fg, 0-2 bg-selected, 6-11 border-b-2 border-dotted border-danger"
```

- A range gets a background, with `bg-…` and `rounded-…`, behind the text, and a line below, with `border-b-…`
  and `border-…`. With `border-dotted`, it is made of dots, as below words that may be wrong. In text with several lines,
  each has its part.
- A single number is a place between characters, such as a caret: `3 w-[1px] bg-fg`. It is 2 px wide otherwise, or what the theme says (`caret-size`).

## Asking where something is

These wait for the layout, so they are right even if the text has changed in the same batch.

| | |
|---|---|
| `?text-hit 0 view client-x=… client-y=…` | Which text in that object, and which character, is closest to a point: `target` and `index` |
| `?text-move 0 view text=id index=5 by=line to=forward` | Where the caret would be after moving, see below |
| `?measure 0 text index=5` | The place and size of a caret before that character, in the window |
| `.reveal text index=5` | Scroll until that can be seen |

`?text-move` is for up and down, as only the compositor knows where lines wrap. `by` is `line`, `page` (what fits
into the view) or `edge`, for the start or end of a line. `to` is `forward` or `backward`, and there can be a
`count`. It goes from one text in the view to the next, in the order that they are in:

```
.text-move 0 target=id index=12 x=84.5
```

Give it that `x` the next time, so that the caret stays in its column when it goes through short lines. With the flag
`end`, there was nothing further.

With `by=character`, `to` is `left` or `right`: where the next place for a caret is for the eye, which only the compositor knows in text with
Hebrew or Arabic. Where text changes its direction, one index is at two places: next to the character before it, and next to the one after it. The flag `upstream`
means the first one. `.text-move` and `.text-hit` have it in their answers, `?text-move` and `?measure` with `index` take it, and a mark with the class
`upstream` is drawn there. Without it, it is the second one.

Lines begin where the direction of their paragraph does with `text-auto`, whatever the language of the interface is. Text without letters, such as a number, begins where the view does, as
it does with `text-start`.

Text with the class `select-none`, such as numbers of lines, is left out of all this.

The answer to `?text-hit` also has the places of the caret and of the whole text in the window, as `caret="x y width height"` and `text="x y width height"`.

### At a caret

A view at the top level can stay next to a character, such as a grip for fingers:

```
+view grip class=absolute left=-10 top=0 width=20 height=20 at-text=name-text at-index=5
```

`left` and `top` are then from the caret before that character, where its line ends towards the next one: in the middle of the caret at the bottom, or at its left or right in
[vertical text](VERTICAL.md). With `at-start`, it is where the line begins instead.
`at-upstream` is for the other of two places, as above. It goes along in the same frame if something scrolls or the text
changes, and isn't there while nobody can see the caret, as it was scrolled away. The text has to be of the same client.

What people type into is a `text-field`, see [`INPUT.md`](INPUT.md#text-fields).
