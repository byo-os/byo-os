# Themes

A theme says what everything looks like: colors, sizes, fonts, and how buttons, fields, menus, windows and so on are
drawn. It is one file, and apps know nothing about it. Without one, everything looks as we made it, which is “Standard” in the
settings.

| File | |
|---|---|
| [`redmond-classic.toml`](redmond-classic.toml) | “Redmond Classic”: gray and square, with two lines around everything that can be pressed |
| [`cupertino-classic.toml`](cupertino-classic.toml) | “Cupertino Classic”: light gray, with fine lines and small round corners |

They are in the manner of desktops of that time, but all is drawn by us. There are no pictures, fonts or names of the originals
in them. What we looked at for colors, lines and sizes, in this order:

- pictures of [Windows 98](https://guidebookgallery.org/screenshots/win98) and
  [Mac OS 9](https://guidebookgallery.org/screenshots/macos90) at GUIdebook, pixel by pixel
- Microsoft's guide, about the [design of visual elements](https://learn.microsoft.com/en-us/previous-versions/ms997615(v=msdn.10))
- Apple's [Mac OS 8 Human Interface Guidelines](https://dev.os9.ca/techpubs/mac/HIGOS8Guide/thig-2.html), for sizes and distances
- [98.css](https://github.com/jdan/98.css) and [platinum.css](https://github.com/mat-sz/platinum.css), to compare

Neither has switches, so those buttons are our own. The pictures of Mac OS 9 have no button that is held down, so its colors are those
of other pressed things there.

## Having another one

Put a file `<id>.toml` into `~/.local/share/byo-os/themes`. It is in the settings, on the page Appearance, at once, and what is
changed in the file can be seen as soon as it is saved. The same without the settings:

```sh
byo-settings write appearance theme cupertino-classic
byo-settings delete appearance theme            # ours again
```

`<id>` has letters, digits, `-` and `_`. If there are several files by the same name, the first of these places counts:
`~/.local/share/byo-os/themes`, the same in each of `$XDG_DATA_DIRS`, such as `/usr/share/byo-os/themes`, and `assets/themes`, for
programs that run where they were built.

## What is in the file

```toml
name = "Mine"

[appearance]
window-buttons = "right"

[palette]                  # in the light and in the dark
control-radius = 2

[palette.light]
surface = "#e8e4d8"
fg = "#201810"

[palette.dark]
surface = "#201810"
fg = "#e8e4d8"

[skins]
button = "rounded-control bg-control edge-raised"
button-pressed = "edge-pressed"
```

All of it is optional. What it doesn't say stays as it is without a theme.

### `[appearance]`

How things are made. If someone has set one of these themselves (`byo-settings write appearance titlebars auto`), that counts.

| Key | Values |
|---|---|
| `titlebars` | `always`: also above windows whose content has our buttons in it otherwise. Their toolbars don't move them then. `auto` |
| `window-buttons` | `left`, `right`, or `split`, with the one that closes at the left |
| `window-title` | `center` or `left` |
| `window-signs` | what the buttons are: `dots`, `squares` or `boxes`. With `boxes`, one can also move windows by their frame, and resize them at its corners |
| `sheet-look` | what a dialog about one window is: a `sheet` below its toolbar, a `window` with a title bar in front of it, or a `box` in the middle of the screen that can't be moved, see [there](../../services/windows/WINDOWS.md#in-themes-without-sheets) |
| `dock-look` | what the [dock](../../apps/launcher/TASKBAR.md) is, if someone has left that to the theme: `dock` or `taskbar` |
| `taskbar-height` | 28 to 48 pixels, usually 40 |
| `titlebar-height` | 16 to 48 pixels. 36 with `dots`, where it is at least 28, and otherwise 26. It is higher if larger text needs that |
| `window-button-width`, `window-button-height` | 11 to 24 pixels, for `squares` (20 by 18) and `boxes` (16 by 16). One can also hit them a bit next to what is drawn |
| `window-frame-width` | 2 to 8 pixels, usually 4: the frame around windows with `squares` or `boxes` |
| `window-frame-top` | how much of that is above the title bar, if that is something else |
| `window-animation` | how windows open and close: `zoom` (they fade, and get a little larger), `fade` or `none` |
| `window-zoom` | what the zoom button does: `fit` the window to its content, or `fill` the screen |
| `scroll-bars` | `overlay`, or `always`, with their own space while there is something to scroll |
| `overscroll` | `on`: one can scroll a bit further than the ends, and it comes back. With `off`, it stops there |
| `scroll-arrows` | buttons at their ends: `ends` (or `true`) for one at each, or `together` for both at the bottom or right. With `ends`, dragging the thumb far away from the bar takes it back |
| `pixel-fonts` | when text has the `pixel-font`: `auto`, `always` (also on sharp displays, with larger pixels) or `never` |
| `menu-look` | `glass` or `plain` |
| `group-look` | `card`, or `etched`: settings are closer together, in a box with the title in its line |
| `switch-look` | `slide`, or `button`: one that stays down while it is on, with a light in it |
| `tab-look` | `pill`, or `folder`: tabs at the left that stick out of the page, and are open at the bottom. The one that is chosen is 2 px larger |
| `stepper-look` | `sides`, or `stacked`: a field with two arrows above each other after it |
| `select-look` | what opens below a `select`: a `menu`, or a `list` right below it, with the skins `select-list` and `select-list-item` |

Text size, contrast, less motion and icons aren't up to themes, only to people.

### `[palette]`

The [colors](../../system/compositor/THEME.md) by their names, as `#rgb`, `#rrggbb` or `#rrggbbaa`, and the names of corners and sizes
as in the compositor's `theme` objects, in pixels. GTK, Qt and Wine get these, too.

| Key | |
|---|---|
| `titlebar-end`, `titlebar-inactive-end` | if a title bar goes from one color to another |
| `on-titlebar`, `on-titlebar-inactive` | the title |
| `accent-light` | a lighter accent color, for the light in a switch and so on |
| `edge-light`, `edge-lighter`, `edge-dark`, `edge-darker` | of hard edges, from the brightest to the darkest |
| `control-radius`, `check-radius`, `item-radius`, `menu-radius`, `card-radius`, `window-radius` | corners |
| `control-size`, `control-sm-size`, `control-lg-size`, `control-xl-size`, `check-size`, `item-size`, `track-size` | heights |
| `toolbar-size`, `toolbar-md-size`, `toolbar-sm-size` | How high toolbars are: usually 52, 48 and 44, depending on the app. Leave a few pixels around `tool-size` |
| `tool-size`, `tool-wide-size` | How high what is in them is, and how wide a button in a group. Icons get smaller to fit |
| `document-bar-size`, `document-tab-size`, `list-header-size` | heights of the bar with the tabs of documents, of one of them, and of the names of columns |
| `control-padding`, `field-padding`, `item-padding`, `menu-padding`, `group-padding` | |
| `control-sm-padding`, `control-lg-padding`, `control-xl-padding`, `toolbar-padding`, `tool-padding`, `sidebar-padding`, `side-item-padding`, `list-padding`, `tab-padding`, `card-padding`, `page-padding`, `dialog-padding`, `status-padding`, `stack-padding`, `document-tab-padding`, `switcher-padding`, `switcher-item-padding`, `shortcut-padding`, `tool-back-padding` | How much space there is in more things, see [the classes](../../system/compositor/THEME.md#corners-and-sizes). `tool` is between what is in a toolbar, `stack` between a title and its card |
| `font`, `monospace-font`, `font-size` | A list as in CSS. The first font that is there counts |
| `bold-font` | for bold text, if it has another font |
| `pixel-font` | One that is made of pixels, such as `BYO Pixel Sans`. Text has it on displays that aren't sharp (less than 1.5 pixels for each of ours), if its size is near one with whole pixels, such as 11 or 22. Otherwise, it has `font`, which should be about as wide. See `pixel-fonts` |
| `corners` | `square`: nothing is round, except for what has the class `rounded-always` |
| `effects` | `flat`: no bubbles, relief, soft shadows, or blur |

With only one of `[palette.light]` and `[palette.dark]`, there is only that scheme, whatever someone has chosen, and the
settings say so. If someone wants more contrast, `fg-muted`, `fg-faint` and the colors of lines are ours.

### `[accents]`

Accent colors that people can choose in the settings instead of ours. Each has a name, and the colors of the palette that are
different with it:

```toml
[accents]
navy = { name = "Navy" }
moss = { name = "Moss", accent = "#30582c" }
berry = { name = "Berry", accent = "#a03050", titlebar = "#a03050", titlebar-end = "#e08098" }
```

- `accent` is enough. `accent-hover`, `accent-pressed`, `accent-light`, `on-accent`, `selected` and `highlight` are made from it, unless
  they are there, too. All other colors stay as in the palette.
- The first one counts until someone chooses another. It is usually the one of the palette, so it only needs a name.
- With both schemes, `light = { … }` and `dark = { … }` in it are for one of them.
- If text can't be read with one, it isn't there. See [Mistakes](#mistakes).
- What someone has chosen is `theme-accent` in the settings. Another theme with the same `<id>` has it as well.

So that skins follow it, use names such as `bg-accent`, `accent-light` and `accent-pressed` in them, not numbers.

Without this table, but with an `accent` in the palette, there is only that one.

### `[skins]`

Apps and daemons only say what something is, such as `skin-button`. A skin is the list of classes that this stands for, as
in any `class`. It replaces ours completely, so say all that it needs.

- States are more classes after the first one: `skin-button skin-button-hover`. They only have to say what is different.
- Classes can begin with `light:`, `dark:`, `multicolor:`, `contrast-more:`, `motion-reduce:` and `motion-safe:`.
- `edge-raised`, `edge-sunken`, `edge-field`, `edge-pressed`, `edge-etched` and `edge-none` are hard edges. Others are
  `edge-[edge-light_edge-dark,#fff_#808080]`: rings from the outside in, each with a color for the top and left, and one for the
  bottom and right.
- `bg-[repeating-linear-gradient(to_bottom,#fff_0px_1px,#777_1px_2px)]` has lines, and `bg-checks from-white to-surface` checks. In
  brackets, `_` is a space.
- `edge-dotted` is one more line of dots, for what has the focus, a pixel inside of the others.
- Triangles and other shapes are gradients, so they need no pictures. An arrow that points up is
  `w-[7px] h-[4px] bg-[conic-gradient(from_135deg_at_50%_0%,fg_0%_25%,transparent_25%_100%)]`: a quarter of a circle around the middle
  of the top. With `from_315deg_at_50%_100%`, something higher than wide becomes a knob that is pointed at the bottom, and a
  `linear-gradient(105deg,…)` is a slanted side.
- Some parts are only there if a skin says how large they are, as ours is `hidden`: `slider-ticks`, `scroll-grip`,
  `select-sign-up`, `tab-left` and `tab-right`.
- `text-shadow-[1px_1px_0_white]` in the skin of a text has the same letters behind it, and `drop-shadow-[1px_1px_0_white]` in others the
  shape of what is in them.
- Some text has skins of its own, with `-label` or `-text` in their names. All other text, such as what apps have in lists, gets
  its color from `inside-fg-white`, `inside-fg-on-accent` and so on in the skin of what it is in: `list-selected = "bg-accent inside-fg-white"`.
- `inside-fg-normal` ends that. What has a background of its own needs it, as it can be in a selected row, too: `button`, `bubble`,
  `group`, `select`, `segmented`, `tab-bar`, `stepper`, `field`, `field-inline`, `field-bubble`, `well`, `font-well` and `card`. Ours have
  it, but a skin replaces them. `inside-fg-inherit` takes it back, for `button-ghost`, which comes after `button`.
- `window-frame` is on top of the window, and wider at each side by `window-frame-width`, which its border is as wide as. So it has to be
  hollow: `border-4 border-surface edge-raised`.

More about these classes is in the [`THEMES.md`](../../system/compositor/THEMES.md) of the compositor.

## What a skin can have

Themes also change what asks for permissions and passwords. So they are only about how something looks. They can't hide
it, move it, or make it so small that nobody sees it, and `byo-settings` leaves out all classes but these:

- colors, gradients, borders and rings of up to 4 px, corners, edges, shadows, bubbles and so on, fonts, and transitions
- `opacity-40` and more, and text in colors that one sees through as little as that
- text from `text-xs` to `text-xl`
- paddings, margins and gaps of up to 16 px, such as those of `form-group` and `form-row`
- heights from 16 to 48 px, but not for what is around something else, such as `alert` and `menu`
- `window-frame` and `overview-ring` only have what is at their edges: no backgrounds, and no shadows, which would be on top of the window
- any size from 1 to 48 px, `rotate-45`, and negative margins, only for small parts: `scroll-…`, `slider-…`, `progress-…`,
  `checkbox…`, `radio…`, `switch…`, `stepper…`, `window-button…`, `select-sign…`, `select-button`, `row-sign…`, `menu-arrow…`, `tab-left…`, `tab-right…`,
  `form-separator` and other separators. `select-button` can also have `h-auto self-stretch`, so that it is as high as the `select`

Besides `inside-fg-…`, it can't know which text ends up on which color of a skin. So only use themes of people that you trust, as with fonts.

## Mistakes

A file that isn't right never leaves anyone with a desktop that they can't use. What is wrong is in the log of `byo-settings`, with
its line, and the settings show the first one. The rest of the file counts.

- Lines that aren't TOML are left out.
- Sizes have to be in a range that makes sense, such as 18 to 40 for `control-size`.
- Text has to be readable: `fg` needs a contrast of 4.5 on `surface`, `raised`, `field` and `control`, and `on-accent` 3 on
  `accent`. If it isn't, both colors are ours. Ours count for this as well if a theme only has one of the two.
- `inside-fg-…` needs a contrast of 3 on the `bg-…` of the same skin, if both are plain colors. If it hasn't, ours counts instead of that
  skin.

## Names of skins

| What | Skins |
|---|---|
| Buttons | `button` `button-hover` `button-pressed` `button-disabled` `button-focus`. With what comes on top of them: `button-primary` `button-primary-hover` `button-primary-pressed` `button-primary-disabled` `button-danger` `button-danger-hover` `button-danger-pressed` `button-danger-disabled` `button-ghost` `button-ghost-hover` `button-ghost-pressed` `button-ghost-disabled` |
| Their text | `button-label` `button-label-pressed` `button-label-disabled` `button-primary-label` `button-primary-label-disabled` `button-danger-label` `button-danger-label-disabled` `button-ghost-label` `button-ghost-label-disabled`. The cross that some have instead: `button-sign` `button-sign-disabled` |
| Buttons in toolbars | `bubble` `bubble-solid` `bubble-disabled` `bubble-solid-disabled` `bubble-accent` `bubble-danger` `bubble-quiet` `bubble-label` `bubble-label-disabled` `bubble-accent-label` `bubble-danger-label` |
| On top of these, below the pointer and so on | `bubble-back` `bubble-hover` `bubble-pressed` `bubble-selected` `bubble-toned-hover` `bubble-toned-pressed` |
| Groups of them | `group` `group-lines` `group-solid` `group-disabled` `group-solid-disabled` `group-item` `group-line` `toolbar` `toolbar-shade` |
| Fields | `field` `field-focus` `field-disabled` `field-inline` `field-bubble` `field-bubble-focus` |
| Where one drops a color or a font | `well` `well-active` `well-disabled` `well-bubble-active` `font-well` `font-well-hover` `font-well-active` `font-well-disabled` |
| All controls | `focus-ring` `control-label` `control-label-disabled` `control-disabled` |
| Check boxes | `checkbox` `checkbox-hover` `checkbox-on` `checkbox-on-hover` `checkbox-disabled` `checkbox-sign` |
| Radio buttons | `radio` `radio-hover` `radio-on` `radio-on-hover` `radio-sign` |
| Switches | `switch` `switch-hover` `switch-on` `switch-on-hover` `switch-knob` |
| Signs in buttons instead of a label, such as a cross | `button-sign` `button-sign-disabled` |
| Switches as buttons, and the light in them | `switch-button` `switch-button-on` `switch-button-pressed` `switch-led` `switch-led-on` |
| Settings, with a label for each | `form-group` `form-group-title` `form-group-note` `form-row` `form-row-held` `form-grip` `form-separator` `form-label` `form-note` |
| Choosing from a menu | `select` `select-label` `select-list` `select-list-item` `select-hover` `select-disabled` `select-bubble-hover` `select-focus` `select-button` `select-sign` `select-sign-disabled` `select-sign-up` (above the other one) |
| Steppers | `stepper` `stepper-disabled` `stepper-button` `stepper-button-hover` `stepper-sign` `stepper-sign-disabled`. With `stacked`, also `stepper-value` (the number), `stepper-side` (around the buttons), `stepper-arrow` `stepper-arrow-up` `stepper-arrow-down` `stepper-arrow-disabled` |
| Sliders and progress | `slider-track` `slider-fill` `slider-fill-hover` `slider-knob`, in it `slider-face`, which leaves 1 px of it free, and in that `slider-grip`; `slider-ticks` below it, with one `slider-tick` for each step, `progress-track` `progress-fill` `progress-fill-error` `progress-fill-paused` |
| One of several | `segmented` `segmented-item` `segmented-hover` `segmented-selected` `segmented-label` `segmented-label-hover` `segmented-label-selected` `tab-bar` `tab` `tab-hover` `tab-selected` `tab-label` `tab-label-hover` `tab-label-selected` |
| Tabs of documents | `document-tab-bar` `document-tab-bar-side` `document-tab` `document-tab-hover` `document-tab-selected` `document-tab-button` `document-tab-button-hover` `document-tab-sign` `document-tab-sign-hover` `document-tab-dragged`. Next to a toolbar, unless `tab-look` is `folder`: `document-tab-bubble` `document-tab-bubble-solid` (behind the active one) `document-tab-bubble-item` `document-tab-bubble-hover` `document-tab-bubble-dragged`. Their buttons are `bubble`, and have no own ones |
| Lists | `list` `list-header` `list-header-cell` `list-header-cell-selected` (the one that the list is sorted by) `list-header-line` `list-item` `list-selected` `list-selected-inactive` `grid-item` |
| The sign at the start of a row that opens it | `row-sign` `row-sign-open` `row-sign-minus` `row-sign-plus` (the lines in it, for a box as in Windows 98) |
| Their text, and what is fainter in them | `list-label` `list-label-selected` `list-detail-label` `list-detail-label-selected` |
| The list of pages at the side of a window | `source-list` `side-item` `side-item-selected` |
| With `folder`: the page below `tabs`, and the sides of a tab | `tab-page` `tab-left` `tab-left-hover` `tab-left-selected` `tab-right` `tab-right-hover` `tab-right-selected` |
| The line at the bottom of a window, and the parts of it | `status-bar` `status-field` |
| Around others | `card` `group-box` `separator` `tooltip` `alert` `sheet` `popover` |
| Menus | `menu` `menu-plain` `menu-item` `menu-item-active` `menu-item-plain` `menu-item-label` `menu-item-label-danger` `menu-item-label-disabled` `menu-item-label-active` `menu-item-keys` `menu-item-keys-disabled` `menu-item-keys-active` `menu-arrow` `menu-arrow-active` `menu-arrow-disabled` (with `menu-look=plain`) `menu-separator` `menu-bar` `menu-bar-item` `menu-bar-item-active` `menu-bar-label` |
| Dock and launcher | `dock` `dock-item` `launcher` |
| Taskbar | `taskbar` `taskbar-button` (also folders and apps that are kept there) `taskbar-button-hover` `taskbar-button-pressed` (that of the active window) `taskbar-button-attention` `start-button` `start-button-pressed` |
| Windows | `window` `window-active` `window-content` `window-content-line` `window-frame` `window-frame-active` `window-frame-box` (after these two, with `sheet-look=box`) `titlebar` `titlebar-active` `titlebar-lines` `titlebar-lines-active` `titlebar-text` `titlebar-text-active` |
| Their buttons, as squares and boxes | `window-button` `window-button-inactive` `window-button-hover` `window-button-pressed` `window-sign` `window-sign-inactive` |
| Their buttons, as dots | `window-tray` `window-dot` `window-dot-active` `window-handle` `window-handle-resting` |
| Going from one to another | `switcher` `switcher-item` `switcher-item-active` `switcher-text` `switcher-text-active` `overview` `overview-name` `overview-name-current` `overview-title` `overview-title-text` `overview-close` `overview-mini` `overview-ring` `overview-space` `overview-space-current` `overview-space-over` `overview-new-space` |
| Halves of the screen, and dragging | `snap` `snap-picker` `snap-tile` `snap-tile-chosen` `snap-tile-other` `drag-file` `shelf` `shelf-over` `shelf-glow` `shelf-slot` |
| Scroll bars | `scroll-track` `scroll-track-idle` `scroll-thumb` `scroll-thumb-hover` `scroll-thumb-pressed` `scroll-thumb-hidden` `scroll-button` `scroll-button-pressed` `scroll-sign`. If there is nothing to scroll, `scroll-track-empty` `scroll-button-disabled` `scroll-sign-disabled`. For each direction, `scroll-sign-up` `scroll-sign-down` `scroll-sign-left` `scroll-sign-right`, which are turned as the usual sign needs, unless they have `rotate-0`. In the thumb, `scroll-grip`, also with `scroll-grip-horizontal`. Between two of them, `scroll-corner` |

A name that nobody uses does nothing.
