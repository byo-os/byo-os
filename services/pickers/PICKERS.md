# Colors, pictures, marks and printing

`byo-pickers` has what many apps need to ask for: a color, a picture, marks on something, and how to print. Each is a type
that any app can make, like a [file dialog](../files/FILES.md):

| Type | What it is |
|---|---|
| [`color-well`](#colors) | a small control with a color, which opens the rest below it |
| `color-picker` | all of that as a view |
| `color-dialog` | the same as a window, or a sheet of one |
| [`image-picker`](#pictures) | a dialog to choose a picture, and the part of it that the app gets |
| [`annotation-view`](#marks) | a picture, or a page of a PDF, that one can draw on |
| [`print-dialog`](#printing) | how to print something |

The app makes the object, hears what was done, and destroys it. With `parent`, dialogs are
[sheets](../windows/WINDOWS.md#sheets) of that window.

## Colors

```
+color-well ink value="#336699" label="Color of the pen"
!input 0 ink value="#3a6b9c"
!change 0 ink value="#3a6b9c"

+color-dialog ask parent=w title="Background" value="#ffffff"
!select 0 ask value="#fde68a"
!close 0 ask
```

| Prop | |
|---|---|
| `value` | `#rrggbb`, or `#rrggbbaa`. If the app says nothing new, what people choose stays |
| `alpha` | A flag: one can choose how much one sees through it |
| `label`, `disabled` | of a `color-well` |
| `title`, `parent` | of a `color-dialog`. With a `parent`, it has buttons, and only `!select` counts. Without one, it can stay open |
| `class` | of the well and the view. The view is 288 px wide |

`!input` comes while someone still chooses, `!change` once they have. `.open` and `.focus` are for a `color-well`.

There are five pages: a wheel, sliders (RGB, HSB, CMYK and gray, with a field for the hex value), palettes, a picture to take
colors from, and crayons. CMYK is only arithmetic, and doesn't know any printer. Recent and saved colors, own palettes and the
crayons are the same in all apps, and are in `$XDG_DATA_HOME/byo-os/pickers/colors.txt`.

There is a button to take a color from the screen if someone has a `capture-tool` with the flag `colors`, which answers
`?color`:

```
?color 0 capture:capture seat=compositor:seat
.color 0 value="#1d4ed8"
```

### Crayons

There are 60 in the box. Each gets shorter the more often it is used, in 10 stages. “New box” makes all of them long again. All tips are at the same height, as if
someone had pushed the short ones up in the box.

They are drawn from `byo-os/crayons/<128|256|512|1024>/crayon-0.png` (new) to `crayon-9.png` (a stub), in any of the
data folders. It is one crayon each, in red, standing on the same floor and in the same scale. The colors
are made from that: `rgb = mix(tex.ggg, tex.rrr, color.rgb)`, without multiplied alpha, which stays as it is. Without these
files, we draw simple ones ourselves.

## Pictures

```
+image-picker photo parent=w title="Picture of Ana" shape=round width=512 height=512 format=png
!select 0 photo path="/home/ana/.cache/byo-os/pickers/1766660000000-81-0.png" type=image/png width=512 height=512
  source="/home/ana/Pictures/ana.jpg"
```

| Prop | |
|---|---|
| `title`, `accept`, `parent` | The title, what the last button says, and the window |
| `path` | A picture to begin with, such as the one that there is already |
| `folder` | Where to look for others |
| `ratio` | `1:1`, `16:9` and so on. Without it, people can choose |
| `shape=round` | It will be shown as a circle, so one sees only that. The file still has corners, unless there is `cut-out` |
| `width`, `height` | Exactly so many pixels. That is a `ratio`, too |
| `max-size` | Or at most so many, for the longer side |
| `format` | `png`, `jpeg` or `webp`. Otherwise JPEG, or PNG if one sees through it |

People can move and zoom the picture, turn it, straighten it and flip it. What the app gets is always a new file in a
folder that only this user can read. The app should move it to where it belongs, as it is removed after a day.

## Marks

```
+annotation-view a path="/home/ana/plan.pdf" page=2 tools class="w-full h-full"
!load 0 a kind=application/pdf pages=12 width=794 height=1123
!change 0 a data="+page _ number=2 +arrow _ …" undo
?save 0 a to="/home/ana/plan.pdf" data="…"
.save 0 path="/home/ana/plan.pdf"
```

| Prop | |
|---|---|
| `path`, `type`, `page` | A picture or a PDF, and which page of it, from 1 |
| `modified` | Anything that is different when the file is. It is read again then |
| `detail` | How many pixels the longer side of the page should have, 2000 without it |
| `data` | Marks as `!change` has said them. Without any about this page, those that are in the file |
| `tool` | `select`, `pen`, `marker`, `eraser`, `line`, `arrow`, `rect`, `oval`, `text`, `note`, `number`, `signature`, `blur`, `pixels` or `cover` |
| `color`, `width`, `fill` | For new marks. `width` is 4 at first, and means the same on small and large pages |
| `tools` | A flag: it has a bar with all of these |
| `read-only` | One only sees them, and the app gets the events of the pointer |

| Event | |
|---|---|
| `!load` | What the file has: its `kind`, how many `pages`, the size of this one without zoom, and its marks as `data` if it has any, or an `error` |
| `!change data=…` | The marks of this page are others, with the flags `undo` and `redo` if that can be done, and `unfinished` while someone types |
| `!select` | With the flag `selected`: a mark is selected now. Without it, none is any more |
| `!tool value=…` | Someone has chosen another tool |

`.do a name=undo` does the same as the keys and the bar: `undo`, `redo`, `delete`, `clear`, `fill` and `sign` for a new
signature. For an app with a bar of its own, `color` and `width` change the selected mark to a `value`, and `deselect` ends that. The view fits the page into its space, so an app zooms by making it larger.

Each view has one page. The app keeps the `data` of all pages that were changed, puts them behind each other, and
gives them to `?save` of any of the views. It can say the `data` that it got in the prop, or leave that as it is. Something else there replaces all marks of the page,
so an app can also undo across pages by itself. Marks that weren't saved are kept [if this program
crashes](../../CLAUDE.md#state-reduction-and-crash-recovery).

### Saving

Nothing is written before the app says `?save`. Without `to`, it is a file in the same private folder as above, for sharing it.

- **In a PDF**, marks are annotations, as other programs make them: ink, lines, squares, circles, text and stamps.
  They can be printed, moved and removed elsewhere, and changed here again.
- **In a picture**, they become part of it, and the answer has the flag `flattened`. `format` or the ending of `to` says
  whether it is PNG, JPEG or WebP. What a camera has written into the old file isn't in the new one.
- **What is hidden is gone.** A page of a PDF with `blur`, `pixels` or `cover` on it becomes a picture of itself, with 200
  pixels per inch, which also has all other marks on it, so the answer is `flattened`, too. The text can't be selected any more,
  nor searched. Tags for screen readers, forms, attached files and metadata are removed from the whole document, as they can repeat
  what was on the page. The old content of the page isn't in the file any more. For passwords and names, use
  `cover`: from the colors of `blur` and `pixels`, one can sometimes guess what was there.

The document is written anew as a whole, so digital signatures in it aren't valid any more. Those that are encrypted can't be
opened. After saving over the same file, give all views another `modified`, and forget `data`.

A signature is drawn once, and kept in `$XDG_DATA_HOME/byo-os/pickers/signature.txt`, which only this user can read. It is a
drawing, and doesn't prove anything.

Letters are drawn with Inter, or another font of the system for those that it doesn't have, one next to the other. Arabic and
Indic scripts, whose letters depend on their neighbors, don't look right.

## Printing

```
+print-dialog p parent=w path="/home/ana/plan.pdf" title="Plan" page=2
!print 0 p printer=Office copies=2
!close 0 p
```

| Prop | |
|---|---|
| `path` | A PDF |
| `paths` | Or pictures, one in each line, each of which is a page |
| `title` | What the job is called |
| `page` | The one that someone sees, to print only that |
| `parent` | The window |

The app destroys the object after `!print` or `!close`. Printing goes on by itself, as a [`task`](../DESKTOP.md#tasks), and
the app may change or remove the file then. An app without PDFs has to make one first.

Printers are those of CUPS, on Linux and macOS, which are asked with `lpstat`, `lpoptions` and `lp`. If there is none, one can
still save a PDF. Which pages, the paper, the direction, the size and several pages on a sheet are done here: what is shown is
exactly what the printer gets, and what is saved. Only copies, sides and colors are up to the printer.

People can keep what they have chosen as presets, and find the last ones again the next time. They are in
`$XDG_DATA_HOME/byo-os/pickers/print.txt`.
