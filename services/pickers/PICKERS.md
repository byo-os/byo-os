# Colors, pictures, marks, printing and codes

`byo-pickers` has what many apps need to ask for: a color, a picture, marks on something, how to print, and what is in a QR code. Each is a type
that any app can make, like a [file dialog](../files/FILES.md):

| Type | What it is |
|---|---|
| [`color-well`](#colors) | a small control with a color. A click on it opens the panel with colors |
| `color-dialog` | the panel for that, or a sheet that waits for a color |
| `color-picker` | the same as a view |
| [`color-slider`, `color-wheel`, `color-spectrum`, `color-crayons`, `color-swatches`](#pieces) | what it is made of, each as a view |
| [`image-picker`](#pictures) | a dialog to choose a picture, and the part of it that the app gets |
| [`annotation-view`](#marks) | a picture, or a page of a PDF, that one can draw on |
| [`print-dialog`](#printing) | how to print something |
| [`code-scanner`](#codes) | the picture of a camera, which reads QR codes |

The app makes the object, hears what was done, and destroys it. With `parent`, dialogs are
[sheets](../windows/WINDOWS.md#sheets) of that window.

## Colors

```
+color-well ink value="#336699" label="Color of the pen"
!input 0 ink value="#3a6b9c"
!change 0 ink value="#3a6b9c"

+color-dialog colors parent=w title="Background" value="#ffffff"
!change 1 colors value="#fde68a"
!close 0 colors
```

`!input` comes while someone still chooses, `!change` once they have.

### The panel

Each app has one panel with colors, however many colors it has. It is small, stays open while people work in the app, is always in
front of its window, and comes up where they have put it the last time, or else next to the window. It closes with that window.

- A click on a `color-well` opens it, and it is about this color then. The well has a ring for as long as that is so. Another well
  that is clicked takes it over, and another click on the same one closes it.
- A `color-dialog` has it, too, for apps that open it from a menu or a button of their own. If a well takes it over, or someone closes it,
  there is `!close`, and the app destroys the object.

| Prop | |
|---|---|
| `value` | `#rrggbb`, or `#rrggbbaa`. If the app says nothing new, what people choose stays |
| `alpha` | A flag: one can choose how much one sees through it |
| `group` | See [below](#in-step) |
| `label`, `disabled`, `class` | of a `color-well`. `label` is the title of the panel, too |
| `variant`, `size` | of a `color-well`. With `variant=bubble`, it is round, with the color in a bubble, to be next to the [buttons of a toolbar](../controls/BUTTONS.md#in-toolbars). `sm`, `md`, `lg` and `xl` are as high as those of a button |
| `popover` | A flag for a `color-well`: the same comes up below it instead, and goes away with the next click elsewhere. “Show Colors…” there opens the panel. It is for places where one color is chosen and that is it |
| `title`, `parent` | of a `color-dialog`. Without a `parent`, it is the window of the app that was used last |
| `modal` | A flag for a `color-dialog`: it is a sheet of the `parent` with the buttons “Choose” and “Cancel”, and the window waits for it. Only `!select ask value="#fde68a"` counts then, and `!close` means that nobody wants another color. It has to be there from the beginning |

`.open` and `.focus` are for a `color-well`.

There are five pages: a wheel, sliders (RGB, HSB, CMYK and gray), palettes, a picture to take
colors from, and crayons. CMYK is only arithmetic, and doesn't know any printer. Below them are the color as text, a button to take one from the
screen, and recent and saved colors, of which all are among the palettes. These, own palettes, the crayons and where the panel was are the same in all apps, and are in
`$XDG_DATA_HOME/byo-os/pickers/colors.txt`.

There is the button for the screen if someone has a `capture-tool` with the flag `colors`, which answers `?color`:

```
?color 0 capture:capture seat=compositor:seat
.color 0 value="#1d4ed8"
```

### Those of the platform

If an app runs [on its own on another platform](../../platforms/PLATFORMS.md), the panel and the sheet are those of that platform, if it has one that can do what the app needs. Apps hear
the same as from ours. A well with `popover` opens it, too. People who miss something in it can have ours with `panels=byo` in the domain `appearance` of the [settings](../settings/SETTINGS.md).

### Pieces

An app that wants colors in a window of its own can have all of the above as a `color-picker`, or only what it needs. All of these take
`value`, `label`, `disabled`, `group` and `class`, say `!input` and `!change`, and can be used with the arrow keys (with Shift, in larger steps).

| Type | |
|---|---|
| `color-picker` | 232 px wide. `pages="wheel,crayons"` says which of `wheel`, `sliders`, `palettes`, `image` and `crayons` there are, and if it is one, there are no tabs. `parts="field,saved"` says what is below them, of `field`, `eyedropper`, `recent` and `saved`, and `parts=""` is nothing. Without these, everything is there. `alpha` as above |
| `color-slider` | `channel` is `red`, `green`, `blue`, `hue`, `saturation`, `brightness`, `cyan`, `magenta`, `yellow`, `black`, `gray` or `alpha`. The `value` is the whole color, so that the slider can show what it does to it. It is as wide as there is space, or, with `orientation=vertical`, 160 px high |
| `color-wheel` | Hue and saturation, 180 px large |
| `color-spectrum` | All hues, from white to black, 232 × 196 px |
| `color-crayons` | The [box](#crayons), 231 × 210 px, which can't have another size |
| `color-swatches` | Small squares: `colors="#111111,#222222"`, or a `palette`, which is `basic`, `pastel`, `dark`, `recent`, `saved` or the name of one that someone has made. With `columns`, the keys ↑ and ↓ know how many are in a row |

Other sizes are up to `class`:

```
+color-slider hue channel=hue value="#336699" class="w-48" group=ink
+color-slider strength channel=saturation class="h-32" orientation=vertical group=ink
+color-wheel wheel class="w-24 h-24" group=ink
```

#### In step

All that have the same `group` show the same color, whichever of them someone uses. The app only hears it from that one, and doesn't
have to do anything. One `value` is enough, too. The `group` can also be the ID of a `color-well`, `color-picker` or `color-dialog` that isn't in one, which is
in step with them then.

### Crayons

There are 60 in the box. The name of the one that the pointer is on is below it. Each gets shorter the more often it is used, in 10 stages.
“New Box of Crayons…” in the menu makes all of them long again, after a question. All tips are at the same height, as if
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
crashes](../../AGENTS.md#state-reduction-and-crash-recovery).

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

In a window that is less than 560 px wide, as on a phone, the preview is above the form.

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

## Codes

```
+code-scanner s kinds=qr class="w-full h-64"
!found 0 s text="https://example.org"
!problem 0 s text="No camera was found."
```

A view with the live picture of a camera and a quiet frame in its middle. It fills its space, and what doesn't fit isn't read, either. Without a `class`, it is
as large as what it is in.

| Prop | |
|---|---|
| `kinds` | Which codes to read. There is only `qr` now, also without it |
| `label` | What it is called for screen readers |
| `class` | As for a view |

`!found` comes once for each text, and again only if that code wasn't in the picture for 3 seconds. An app that has what it needs destroys the
object. **What is in a code is only data that anyone may have printed.** The scanner doesn't show or open it, and the app has to ask before it does
something with it. `byo_codes::meaning` says which texts are links, with the host that people should see, and which would add a device.

`!problem` comes if there is no camera, or it doesn't work. The scanner shows the same sentence itself.

The camera is only on while someone can see the scanner, as in [Camera](../../apps/camera/CAMERA.md#privacy), and there is a `camera-use` object with the
`app-id` of the app then. The one at the back is the first choice on a phone. If there are several, there is a button for the next one.

Apps never get the picture, only the text of codes. Those that aren't ours have to [ask](../../system/orchestrator/PERMISSIONS.md) before they can have
a scanner, with the permission `codes`.

Pictures come from [`libs/cameras`](../../libs/cameras), and [`libs/codes`](../../libs/codes) reads them. To try it without a camera, start everything with
`BYO_CAMERA_PATTERN=<path of a picture with a code>`.
