# Text and interfaces from top to bottom

Mongolian in its own script is written from top to bottom, with the next line at the right. Japanese and Chinese can be, with the next line at the left. There are two things for
that, which don't need each other:

- **Text** in a view or a book goes down, and all around it stays as it is. That works as `writing-mode` in CSS.
- **Interfaces** for Mongolian are laid out in another way as a whole. **This is a beta**: nobody who reads Mongolian has tried it yet, and much of it is
  a guess. The same goes for the translation (`mn-Mong`), which is made by machines. The few texts where no good word was known are in another language, see
  [`STRINGS.md`](../../libs/strings/STRINGS.md#betas). People can have it with any language, with Settings > Language and Region > Vertical layout (`region vertical` is `auto`, `vertical-rl`, `vertical-lr`, `never`, or `always` for the one that suits
  the language). Only Mongolian and its relatives have it without being asked. [In Japanese and Chinese](#from-right-to-left), the first column is at the right.

[The example](example/vertical.sh) has all of it in some lines of bash.

## Text

| Class | |
|---|---|
| `writing-vertical-rl` | Lines go down, and the next one is at the left: Japanese, Chinese |
| `writing-vertical-lr` | Lines go down, and the next one is at the right: Mongolian |
| `writing-horizontal` | As usual, also inside of something that is turned |
| `writing-none` | As it was around the closest view with one of these, for something that isn't part of the text, such as a scroll bar on it |
| `combine-digits` | Numbers with one or two digits stand upright, in the space of one character (12月) |
| `combine-short` | So do words of one or two capital letters or digits (OK, A4) and the keys of shortcuts (⌘S). Interfaces from right to left have this by themselves |
| `combine-none` | Everything lies on its side that Unicode says so about |

They are for `text`, and for views, where they count for all that is inside. As a prop, it is `writing-mode`, with the names of CSS. The height says how long lines are, as
the width does otherwise, so a text needs `h-full` or so, or `inline-full`, which is right in both directions.

```
+text t content="吾輩は猫である。" lang=ja class="writing-vertical-rl h-full"
```

In a view, it does what it does in CSS:

- `flex-row` goes along the lines, so down, and `flex-col` from line to line, so to the left in Japanese. `gap-x-2` and `gap-y-2` follow.
- `w-4`, `h-4`, `pl-4`, `border-b` and `overflow-x-scroll` **stay what they are on the page**.
- Classes about lines follow: `ps-4`, `me-2`, `start-0`, `border-s`, `rounded-s-lg` and `text-start` along them, and `pbs-4`, `pbe-4`, `mbs-2`, `mbe-2`, `inset-bs-0`, `inset-be-0`, `border-bs`
  and `border-be` from line to line. For sizes, there are `inline-full`, `block-4`, `min-inline-0`, `max-block-full` and so on, as in Tailwind.
- `vertical:` and `horizontal:` are variants for it, such as `vertical:px-2`.

A `text-field` whose class has one is edited like that: ↓ goes to the next letter, and ← to the next line in Japanese, as → does in Mongolian. Home and End are the ends of a line. Page Up and Page Down
go by as many lines as one sees. Vim has the same letters, as those are about text.

```
+text-field f multiline variant=plain class="writing-vertical-rl"
```

How it is drawn:

- Lines are laid out as if they were horizontal, with width and height exchanged, and then placed on the page (`third_party/bevy_text/src/vertical.rs`).
  Letters lie on their side, other than those that stand upright in Unicode's table for that (UAX #50), such as 猫 and ☀. Brackets and `ー` stand
  upright if the font has a form for that (`vert`), and lie on their side otherwise.
- Bevy can only draw glyphs as they are in its atlas, so those that lie on their side are in there a second time, already turned. So there is no new
  shader, and they are as sharp as others.
- All fonts in a line have the same middle: the stem of Mongolian letters, and the middle of Chinese characters and of capital letters.
- An `underline` is at the right.
- `?text-hit`, `?text-move`, selections, carets, marks and `truncate` work as in horizontal text. `x` of `?text-move` is then how far down the caret wants to be.

What is missing:

- Small kana above or next to others (ruby, furigana), and dots for emphasis. Horizontal text doesn't have these either.
- Brackets and 。 next to each other should be closer, and ones at the start of a line as well. Numbers stand upright only if that is asked for.
- Hosts on [other platforms](../../platforms/PLATFORMS.md) get glyphs as runs, and can't turn these yet. The web has `writing-mode`, and GTK, Windows and Apple can
  turn what they draw.
- Terminals, which have a grid.

## Fonts for Mongolian

What was checked is which glyphs come out for the tests of Noto Sans Mongolian, which are from Unicode's description of the script (UTN #57) and the Chinese
national standard: 4923 of them.

- **Noto Sans Mongolian 3.103** (OFL) is right for all 3493 tests of the national standard, and for those of Hudum (the usual script), Todo, Sibe and Manchu, and for letters of
  Sanskrit and Tibetan. Two of these had another name for a glyph, and weren't looked at any further.
- **The same version from Google Fonts isn't.** Rules were lost when Latin letters were added to it, so that 955 of the 3493 are wrong, such as the `g` in ᠠᠷᠭᠠᠯ. So
  `assets/fonts/fetch.sh` gets it from Noto itself. Check the tests again before taking another version.
- **HarfRust**, which Parley shapes text with, makes the same glyphs as HarfBuzz for all 4923.
- It has only one weight. Bold text looks the same, so headings have to be larger instead. Numbers, Latin and Chinese letters come from our other fonts.
- It is the last one in `fonts.toml`, as it also has 。 and 「, which would be taken for Japanese otherwise.
- Its strokes are all equally thick. We found no free font with thick and thin ones, as in most books, that follows UTN #57. Mongolian Baiti of Windows isn't free.
- `lang` decides about forms: `mn`, `xwo` (Todo), `sjo` (Sibe), `mnc` (Manchu). Without it, all is taken for Hudum.
- Text from before UTN #57 may have other letters than one sees, as each font had its own rules. That can only be fixed in the text. Even the Declaration of Human
  Rights that is everywhere has wrong letters (`ᠪᠠᠢᠠᠭ`).
- Endings are after U+202F in older text, which decides about their form. Inter has that space as well, and endings looked wrong after it. So the font for
  Mongolian comes first for text with both (`font.rs`).

## Interfaces

Windows keep their structure: the title bar, the toolbar and a sidebar at the left are where they always are. What is in them is turned:

- **Sidebars** have their items next to each other, in rows, which we call *bands*. So a sidebar stays narrow, and still scrolls down. Fields for searching are as high as the sidebar, next to
  the bands, as one can't read a line that is as short as a toolbar is high.
- **A field for searching in a toolbar** is horizontal like the rest of it. While it has the focus, it hangs down from the toolbar over what is below, so that nobody has to type on its side.
- **Commands** (⇧⌘P) have a tall field at the left, with what was found next to it.
- **Small panels** next to something, such as for characters, fonts or the clipboard, still have a horizontal field. Lists in them are turned.
- **The menu with all apps** has the kinds of apps and folders in bands as well, with a line between groups, and its icons in columns.
- **Settings of an app** have their rows next to each other. That window is as high as it is wide otherwise, and as wide as there are rows.
- **The main part** has one row of columns as high as the window, and scrolls to the side.
- Lists that are much higher than wide are in bands as well, and others in one row. Menus have their items next to each other, and submenus are below. One that opens from a
  turned button is at the right of it.

Most of it follows by itself, as with `appearance` in dark colors or with `device=phone`. These classes are for the rest:

| Class | |
|---|---|
| `flow-auto` | Turned if `appearance` says `direction=vertical` |
| `flow-vertical` | Always turned |
| `flow-horizontal` | Not turned, also inside of something that is, whatever `flow-auto` is in it: code, maps, players, a calculator |
| `flow-normal` | Not turned, but what has `flow-auto` in it is |
| `vertical-ui:`, `horizontal-ui:` | If the interface is for such a script, or isn't, also for a view that isn't turned itself: `vertical-ui:flex-row` |
| `vertical:`, `horizontal:` | How this view itself is written |

In a view that is turned, it is as if all were mirrored at the line from the top left to the bottom right, except for letters and pictures: `w-4` is a height, `flex-col` a row, `pl-4`
is at the top, `border-b` at the right, and `md:` is about the height. This is done once the classes and props of a view are known (`style/vertical.rs`), so classes, skins of
themes, props of daemons and transitions all follow.

**The view that it begins with is different**: its own size, place, margins, borders and corners are about what is around it, which isn't turned, so these stay. Only what is in it is turned, with its
`padding`, `gap`, direction and what scrolls. So `w-64 h-full flex-col overflow-y-scroll flow-auto` is as large as ever, and scrolls to the side.

`scroll-view`, `list-view`, `grid-view`, `source-list`, sheets, alerts and menus begin it by themselves. An app that draws its main part in one of them has nothing to do. Others put
`flow-auto` on it. A picture (`background-image` with `$img`, `$buf` or `$view`) whose
width and height are in pixels keeps its shape. What is drawn with views and can't be turned, such as a preview of a window, needs `flow-horizontal`. In something that is turned, that is the other way around: the place and size
of the view are turned, and what is in it isn't. So `w-full h-[110px] flow-horizontal` is 110 px wide, and as high as what is around it. If both sizes are in pixels, they stay.

What is shown for its letters, such as a font, a sample or a single character, is horizontal unless its script goes down as well: Mongolian, and those of eastern Asia. Nobody wants to see how a
Latin font looks on its side. In Rust, `byo_kit::mirror::flow_of(text)` is the class for a view with such a text, and `writing_of(text)` the one for a `text`.

What is above a list, such as its name or a field, is a column next to it then, which is as high as the list. In Rust, the view with both has the class `byo_kit::split::LIST_AREA`, and what is above the
list `ABOVE_LIST` or `LIST_HEAD`. A sheet of the kit is 380 px high, as nothing in it says how long its lines are.

### From right to left

Japanese and Chinese are written from left to right in every interface today, and that is how it stays. Who wants it can have the order of their books and newspapers: with
`region vertical=vertical-rl`, `appearance` and `!configure` say `writing=vertical-rl` next to `direction=vertical`, and all of the above applies, with these differences:

- What is turned is also mirrored: the first row is at the right, and a list begins at its right edge and goes on to the left. `pt-4` is at the right, and `border-b` at the left.
- Windows begin at the right as well, as in Arabic: whatever has `dir-auto` is mirrored, so the sidebar and the buttons of the window are at the right, and Back points to the
  right, where the page before is in a Japanese book. `byo_kit::localized::is_mirrored()` is true. Bands in a sidebar begin at the right, too.
- Menus open to the left of a click or of a turned button.
- Short numbers, short words in capital letters and the keys of shortcuts stand upright. Longer words lie on their side.
- A wheel that is turned down goes on to the left. `.scroll-to` and `scroll-y` still count from where something begins.

In Rust, `byo_kit::mirror::interface()` says which of both it is. Most only need `mirror::event`, which takes care of it.

### For programs

- `!configure` of a window says `direction=vertical` (or `rtl`), and comes again if that changes. In Rust, `byo_kit::mirror::is_vertical()` knows it, once
  `byo_kit::device::configured` has seen that, as for phones. Few apps need it: those that compute where things are, or that want another layout.
- Events say `writing=vertical-lr` or `vertical-rl` if the view that they are about is written like that, and have the flag `turned` if its layout is turned as well. What they say is always what is on the screen:
  `x`, `width`, `delta-y`, `key=ArrowDown`. `byo_kit::mirror::event` makes what it would be if nothing were turned, as for right to left. So a list, a slider or an
  editor has one piece of code for all three directions.
- `.scroll-to` and `.scroll-by` are the other way: their `x` and `y` are those of the layout before it is turned, as with the props `scroll-x` and `scroll-y`.
- A wheel scrolls sideways what can only be scrolled like that.

### How it was decided

There are three ways, which were drawn as mock-ups first:

1. **All turned**: the sidebar is at the top, and everything scrolls sideways. That is what the W3C's [requirements for Mongolian](https://www.w3.org/TR/mlreq/) describe for pages. The sidebar takes much of the height,
   which computers have little of.
2. **Bands** everywhere. They need a fixed height, so long labels are cut off.
3. **Both**: bands in the sidebar, and a main part that scrolls sideways. This is what there is now.

What we found about it (January 2027):

- No study compares such layouts. Those about reading are of text on a page, and one is of signs in hospitals.
- A frame that stays horizontal, with a rail at the left and text in columns that scrolls sideways, is what two libraries for the web recommend:
  [vertical-ui](https://github.com/gege-mn/vertical-ui) and [mgl-common-ui](https://github.com/amjil/mgl-common-ui.js). Those are opinions of their authors.
- A [website](https://github.com/Enkhdavaa/UlziiAssociation/pull/3) has vertical text in blocks that wrap onto new rows, so that it never scrolls sideways. A
  [weather app](https://github.com/DB-DB09/mongolian-weather) scrolls sideways as a whole. Nobody seems to have tried bands in a sidebar.
- The W3C asks in [an issue](https://github.com/w3c/mlreq/issues/62) how switches should be. Liang Jinbao, who made a phone system for Mongolian, says that there is no convention, but that the knob
  at the bottom for “on” is generally more acceptable. So a `switch` should be turned.
- Mongolian columns go from left to right, unlike those of Japanese. So the sidebar stays at the left, and nothing is mirrored as for Arabic.
- Back and forward are ‹ and › as long as pages and columns go to the right. Nothing that we found says otherwise. Up and down are for the next letter.

So what we want to hear from people who read it, most of all:

- Are bands easy to scan, or is one row that scrolls sideways better in a sidebar, too?
- Is it right that ↓ goes to the next letter in text, and → to the next item in a list?
- Should titles in toolbars lie on their side, as they do now, or should bars be at the side instead? The W3C's requirements know Mongolian in horizontal text, but don't say whether people like it. Latin letters
  in Mongolian text lie on their side as well, but there is no other way for those.
- Are back and forward ‹ and ›, or up and down?
- Is a field that only hangs down while one types in it good, or should it always be a tall one somewhere else? The requirements say that fields and buttons
  [need vertical input](https://www.w3.org/TR/mlreq/#x8-4-forms-user-interaction).

[That issue](https://github.com/w3c/mlreq/issues/62) is a good place to ask.

## Books and documents

`byo-reader` shows books as they are written: with `writing-mode`, or `-epub-writing-mode` and `-webkit-writing-mode` of older ones, for a page or what is around all of it. Pages then go to the left. People can
read any book or article in any direction, whatever the interface is: a horizontal one in an interface that goes down, a vertical one in any other, and both kinds of vertical. Ruby is in brackets after the word, as in browsers that don't know it. See [`READER.md`](../../apps/reader/READER.md).

`byo-editor` has the same four choices in *View > Text Direction*, for each document. It is the `class` of its `text-field`, such as `writing-vertical-rl`. Rich text keeps it in its file, for
vertical text from right to left with what other programs know (`\\stextflow1`).

`byo_kit::mirror::CHOICES` are the values and names of these choices, and `Writing::of_text` says that a text in Mongolian script is vertical if nobody has chosen.

## What it costs

The changes to Bevy's crates are more than 500 lines, about half of them in a file of their own, which have to be carried along until Bevy has something like that. In horizontal text, nothing is done
other than asking whether it is.
