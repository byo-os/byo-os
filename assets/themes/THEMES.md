# Themes

A theme says what everything looks like: colors, sizes, fonts, and how buttons, fields, menus, windows and so on are
drawn. It is one file, and apps know nothing about it. Without one, everything looks as we made it, which is “Standard” in the
settings.

| File | |
|---|---|
| [`redmond-classic.toml`](redmond-classic.toml) | “Redmond Classic”: gray and square, with two lines around everything that can be pressed |
| [`cupertino-classic.toml`](cupertino-classic.toml) | “Cupertino Classic”: light gray, with fine lines and small round corners |
| [`redmond-glass.toml`](redmond-glass.toml) | “Redmond Glass”: windows and the taskbar are panes of [glass](../../system/compositor/LAYERS.md#glass), and buttons shine |
| [`redmond-blue.toml`](redmond-blue.toml) | “Redmond Blue”: blue title bars, and a green button for all apps. It can have [images](#images) |
| [`redmond-vintage.toml`](redmond-vintage.toml) | “Redmond Vintage”: white windows with a thick frame, gray buttons, and icons on the desktop for minimized windows |
| [`cupertino-vintage.toml`](cupertino-vintage.toml) | “Cupertino Vintage”: black lines on white, and six stripes in the title bar |
| [`cupertino-pinstripe.toml`](cupertino-pinstripe.toml) | “Cupertino Pinstripe”: pinstripes, buttons like drops of gel, and three beads for windows |
| [`mountain-view-classic.toml`](mountain-view-classic.toml) | “Mountain View Classic”: oblong buttons, a single one in the title bar, and scroll bars with both arrows on the thumb |
| [`mountain-view-studio.toml`](mountain-view-studio.toml) | “Mountain View Studio”: slanted titles and menus, pink fields, red ticks, and diamonds that are half blue |
| [`workstation-classic.toml`](workstation-classic.toml) | “Workstation Classic”: everything is a block with a light and a dark side, also the frames of windows |

| [`redwood-classic.toml`](redwood-classic.toml) | “Redwood Classic”: black and gray, with the menus of an app in a panel at the top left, scroll bars at the left, and the dock at the right |
| [`menlo-classic.toml`](menlo-classic.toml) | “Menlo Classic”: windows have a yellow tab instead of a title bar |
| [`ceramic.toml`](ceramic.toml) | “Ceramic”: everything looks glazed, and titles are in a bubble that sticks out of the window |
| [`paper.toml`](paper.toml) | “Paper”: tonal surfaces of one color, pills whose corners get square while one presses them, and flat buttons in the title bar. It is light and dark |
| [`code-amber.toml`](code-amber.toml) | “Code Amber”: a control room in an emergency: black, flat orange, red and green, squeezed letters in two languages, cut corners and warning stripes |
| [`illuminated.toml`](illuminated.toml) | “Illuminated”: an old book, or the menus of a role-playing game: parchment, leather, gold, and a vine with flowers, which are [images](#images) |
| [`ea-nasir.toml`](ea-nasir.toml) | “Ea-nāṣir”: everything is pressed from wet clay by someone in a hurry. Title bars have wedges all over, and no two letters are the same |
| [`santa-clara.toml`](santa-clara.toml) | “Santa Clara”: a home computer of 1985 with four colors: blue, white, orange and almost black, tall letters, and striped title bars |
| [`palo-alto.toml`](palo-alto.toml) | “Palo Alto”: a computer in a research lab of 1973: black ink on white, letters with serifs, and dotted frames around buttons |
| [`cupertino-pocket.toml`](cupertino-pocket.toml) | “Cupertino Pocket”: the first phones without keys, up to 2011: glossy steel blue bars, pinstripes and white lists |
| [`text-mode.toml`](text-mode.toml) | “Text Mode”: programs on PCs around 1990: cells of 8 by 16 pixels, 16 colors, double lines, and hard black shadows |
| [`phosphor.toml`](phosphor.toml) | “Phosphor”: a terminal on a cargo ship between the stars: one green, on the lines of a picture tube |
| [`light-grid.toml`](light-grid.toml) | “Light Grid”: the inside of a computer, as people imagined it in the eighties: thin lines that glow on black glass |
| [`hologram.toml`](hologram.toml) | “Hologram”: panes of light in a cockpit, with fine lines, cut corners, and a warm color for what matters |
| [`rack-unit.toml`](rack-unit.toml) | “Rack Unit”: music players with skins: brushed metal, brass, lamps, and a green display |
| [`candy-shell.toml`](candy-shell.toml) | “Candy Shell”: themes that people made for their colorful computers around 2000: see-through plastic in colors of fruit |
| [`captains-desk.toml`](captains-desk.toml) | “Captain’s Desk”: a desk on a ship: mahogany, brass, green leather and old paper |
| [`save-point.toml`](save-point.toml) | “Save Point”: role-playing games on consoles of the nineties: blue boxes with a frame of large pixels, and gold for what is selected |
| [`pocket-quest.toml`](pocket-quest.toml) | “Pocket Quest”: games for a handheld computer with a screen of four shades |
| [`gingerbread.toml`](gingerbread.toml) | “Gingerbread”: cookies with icing, and candy to press |
| [`blueprint.toml`](blueprint.toml) | “Blueprint”: the plan of a desktop: white lines on blue paper |
| [`sketchbook.toml`](sketchbook.toml) | “Sketchbook”: a desktop that someone has drawn with a pen and crayons, without a ruler |

They are in the manner of desktops of that time, but all is drawn by us. There are no pictures, fonts or names of the originals
in them. What we looked at for colors, lines and sizes, in this order:

- pictures of [Windows 98](https://guidebookgallery.org/screenshots/win98) and
  [Mac OS 9](https://guidebookgallery.org/screenshots/macos90) at GUIdebook, pixel by pixel
- Microsoft's guide, about the [design of visual elements](https://learn.microsoft.com/en-us/previous-versions/ms997615(v=msdn.10))
- Apple's [Mac OS 8 Human Interface Guidelines](https://dev.os9.ca/techpubs/mac/HIGOS8Guide/thig-2.html), for sizes and distances
- [98.css](https://github.com/jdan/98.css) and [platinum.css](https://github.com/mat-sz/platinum.css), to compare
- for “Redwood Classic” and “Menlo Classic”, pictures of OPENSTEP 4.2 and BeOS R5 at GUIdebook, pixel by pixel
- for “Ceramic”, the [guide to KDE 3.1](https://kde.org/info/1-2-3/3.1/feature_guide_5.html), which only shows controls. How large its title bars
  are isn’t measured
- for “Redmond Glass” and “Redmond Blue”, screenshots in Wikipedia's articles about Windows 7 and XP, and
  [7.css](https://github.com/khang-nd/7.css) and [XP.css](https://github.com/botoxparty/XP.css)
- for “Redmond Vintage”, pictures of [Windows 3.1](https://guidebookgallery.org/screenshots/win31), and a
  [list of its color schemes](https://techshelps.github.io/MSDN/KB/Source/winnt/q102976.htm)
- for “Cupertino Vintage”, those of [Mac OS 7.0](https://guidebookgallery.org/screenshots/macos70)
- for “Mountain View Classic” and “Workstation Classic”, those of [OpenWindows](https://guidebookgallery.org/screenshots/openwindows) and of
  [CDE](https://guidebookgallery.org/screenshots/solaris26), and a [desktop](https://toastytech.com/guis/sol2.html) at Toastytech
- for “Cupertino Pinstripe”, those of [Mac OS X 10.0](https://guidebookgallery.org/screenshots/macosx100) and
  [10.3](https://guidebookgallery.org/screenshots/macosx103), pixel by pixel. The stripes are halfway between both.
  It was made for the [Go fonts](https://go.dev/blog/go-fonts), which Settings offers, too
- for “Mountain View Studio”, [pictures of IRIX 6.5](https://www.operating-system.org/betriebssystem/_english/bs-irix.htm), and figures in SGI's
  [IRIX Interactive Desktop User Interface Guidelines](https://www.tech-pubs.net/sgi_developer/books/007-2167-006/ch03.html), pixel by pixel

“Paper” is in the manner of [Material 3 Expressive](https://m3.material.io/blog/building-with-m3-expressive), with sizes, corners and colors from
the specs there, and windows as in pictures of the [desktop mode of Android](https://developer.android.com/develop/adaptive-apps/guides/support-desktop-windowing):

- Bars have the color of the window, and how high something is mostly says its tone, not its shadow.
- Buttons are 40 pixels high (32, 48 and 56 for other sizes) and round. While one is pressed, its corners get 8 pixels, with a spring. Buttons in groups are
  2 pixels apart, with corners of 8 pixels between them, and the selected one gets round. In toolbars, there is nothing around single ones until the pointer is there.
- Sliders and progress are thick bars with a gap before what is left. They are never wavy.
- Each of its `[accents]` has all colors, as they are tones of the same color, made with
  [material-color-utilities](https://github.com/material-foundation/material-color-utilities) (“tonal spot”). `[colors]` are only for themes with one scheme.
- What isn't as there: rows of menus are 36 pixels high instead of 44, switches 28 instead of 32, handles of sliders 32 instead of 44, and what is
  left of a bar is a bit darker, so that one sees it on cards.

It was made for the font Roboto, which the page Appearance in Settings [offers](../../services/COMPONENTS.md). Without it, text has our own. It
recommends the flat [icons](../../services/icons/ICONS.md#paper) of the same name.

The themes in the manner of old systems after that, and what we measured:

- for “Santa Clara”, pictures of [Workbench 1.0](https://toastytech.com/guis/amiga1.html) at Toastytech, pixel by pixel: its four colors (`#0055aa`, `#ffffff`,
  `#000020` and `#ff8800`), the lines around buttons, the stripes, and that menus show what is selected in orange on black
- for “Palo Alto”, pictures of [programs for the Alto](https://toastytech.com/guis/salto.html) in an emulator there: letters with serifs, bold ones for what can be pressed, dotted frames, and lists with
  what is selected in white on black. Title bars are tabs as in Smalltalk, which is from memory
- for “Text Mode”, the palettes in the [source of Turbo Vision](https://github.com/magiblot/tvision/blob/master/include/tvision/app.h) (`cpAppColor`), and a
  [picture of Turbo Pascal 7](https://winworldpc.com/product/turbo-pascal/7x)
- for “Cupertino Pocket”, pictures of iOS 4 and 5 in reviews by GSMArena ([4](https://m.gsmarena.com/apple_ios4-review-489p5.php),
  [5](https://www.gsmarena.com/apple_ios_5-review-657p4.php)), pixel by pixel: bars, buttons in bars, stripes (5 and 2 pixels) and titles of groups. The blue of selected rows is from memory. Windows
  didn’t exist there, so their buttons are those of its bars

All others are only in the manner of a kind of film, game or object. They have names, colors, shapes and ornaments of their own, and we measured none of them by something.

Most have no switches, so those buttons are our own. The pictures of Mac OS 9 have no button that is held down, so its colors are those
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

### `preview`

`preview = "look.png"`, before the first table, is a picture of what the theme looks like, for those who choose one in the settings:

- It is a PNG in the folder `<id>` next to `<id>.toml`, where [images](#images) are, too. Files that are somewhere else don't count, also
  through links.
- It has 8:5, such as 512 × 320 pixels, and at most 1024 pixels at each side, and 256 KB. It is shown up to 240 pixels wide.
- When only the picture changes, save the `.toml` as well.

Without one, the settings draw a small window with some of the colors. Our own themes don't say anything here: their pictures, and those of
the look without a theme (`default-light.png` and `default-dark.png`), are in [`previews`](previews), with the IDs as names. After a
change to a theme, to a control or to the frame of windows, take them again, once everything is built:

```sh
assets/themes/previews/make.sh                       # all of them
assets/themes/previews/make.sh ceramic default-dark  # only these
```

That needs Xvfb, xdotool, ImageMagick and Vulkan (Mesa has a driver without a graphics card). It opens the window of
[`demo.sh`](previews/demo.sh) in a private desktop for each theme, so there is nothing of yours in the pictures.

### `[appearance]`

How things are made. If someone has set one of these themselves (`byo-settings write appearance titlebars auto`), that counts.

`window-buttons`, `scroll-bars`, `scroll-bar-side`, `overscroll`, `titlebars`, `toolbar-look`, `window-animation`, `window-drag`, `window-zoom`, `sheet-look`, `menu-bar`,
`menu-bar-style`, `panel-look`, `dock-look`, `launcher-look`, `dock-side`, `desktop-look`, `icon-theme`, `symbol-theme`, `app-icon-shape`, `app-icon-shading` and `app-accents` are only what the theme recommends. If people choose it in Settings,
these stay as they were, except for `sheet-look`, `titlebars`, `toolbar-look`, `scroll-bars`, `window-animation`, and those for icons and accent colors, and they are asked once whether to match the theme, see [there](../../services/settings/SETTINGS.md#another-theme).
So a theme has to look right without them, too, such as with a dock instead of a taskbar. All others belong to the look, and always count.

| Key | Values |
|---|---|
| `titlebars` | `always`: also above windows whose content has our buttons in it otherwise. Their toolbars don't move them then. `auto` |
| `toolbar-look` | `labels`: what is in [toolbars](../../services/controls/TOOLBARS.md) has its name below it, and they are 14 px higher than their sizes say. `icons` |
| `window-buttons` | `left`, `right`, or `split`, with the one that closes at the left. With `menu`, the one at the left opens the menu of the window, and closes it if it is pressed twice, and `menu-only` has no others. `split-minimize` has one that minimizes at the left and one that closes at the right, `split-zoom` one that closes at the left and one that makes the window as large as it can be at the right. A double click on the title does what has no button |
| `symbol-theme` | the same for toolbars, buttons and sidebars: `Nudge`, `NudgeFlat`, or `NudgeMonochrome` and `Material`, which have the color of the text |
| `app-accents` | whether [apps have accent colors of their own](../../services/apps/APPS.md#accent-colors) while people have chosen none: `multicolor`, or `off`, which is how it is without this |
| `icon-theme` | the icons of apps, files and folders that fit to the theme, `Nudge` or `NudgeFlat`. If someone has chosen others that they have installed, these stay, and nobody is asked |
| `app-icon-shape` | the shape of [tiles behind icons of apps](../../services/icons/ICONS.md#shapes): `none`, `rounded`, `squircle` or `circle` |
| `app-icon-shading` | `on`, or `off` for flat ones |
| `titlebar-shape` | `bar`, `wide` (it goes across the frame up to the edge of the window, which is good for shading), `tab` (only as wide as the title, and people can drag it along the window with Shift) or `bubble` (the title is in one that is higher than the title bar), unless the signs are `dots` or `flat` |
| `titlebar-raise` | how far a `bubble` sticks out of the title bar, up to 10 pixels. What `window-frame-top` has of that is on the frame |
| `menu-bar` | where the menus of apps are: `global` (in the panel), `window` (in each window), or `vertical`, a panel at the top left whose submenus can be torn off. See [there](../../services/DESKTOP.md) |
| `menu-bar-style` | `titles`, `button`: all menus are behind one button, or `auto`: windows with a toolbar have the button, and the others a row, unless the app or someone wants the other one |
| `panel-logo` | our logo in the panel: `light` or `dark`, if the skin `menu-bar` has a color that needs it. Otherwise, it follows the color scheme. Text there gets its color from `inside-fg-…` in `menu-bar-content` |
| `search-sign` | where search fields have a magnifying glass: `left`, `right` or `none` |
| `menu-bar-height` | 18 to 40 pixels, for the menus in windows |
| `panel-look` | `bar`, `corner`: only as wide as what is in it, at the top right, or `taskbar`: icons and the clock are at the end of the taskbar, and there is nothing at the top. The menu with all apps then touches the taskbar. That needs `menu-bar` to be `window` or `vertical`. Without a taskbar, as people can choose the dock, it is like `corner` |
| `window-title` | `center` or `left` |
| `window-signs` | what the buttons are: `dots`, `squares`, `flat`, `boxes`, or `arrows` and `blocks`, which can be as high as the title bar and touch its ends. `wedges` are `squares` with a bar, and a triangle above it for the full size. `beads` are round, have colors of their own (`window-button-close`, `window-button-minimize` and `window-button-maximize`), and show signs while the pointer is over any of them. A `strip` is one piece that hangs from the upper edge of the window. With `boxes`, one can also move windows by their frame, and resize them at its corners. `flat` are thin signs with nothing around them until someone points at them. Windows then have round corners and a shadow as with `dots`, instead of a frame, and with `window-title=left`, a small sign after the title opens the menu of the window |
| `sheet-look` | what a dialog about one window is: a `sheet` below its toolbar, a `window` with a title bar in front of it, or a `box` in the middle of the screen that can't be moved, see [there](../../services/windows/WINDOWS.md#in-themes-without-sheets) |
| `sheet-backdrop` | what the page behind a sheet does on a phone: it gets a bit smaller (`recede`), or stays where it is (`still`), as on Android |
| `button-order` | `cancel-first`, or `confirm-first`: in dialogs, OK is before Cancel, as in Windows |
| `dialog-buttons` | `row` at the end of a dialog, or `bar`: at its top, next to the title, as on phones. Questions always have a row |
| `dock-look` | what the [dock](../../apps/launcher/TASKBAR.md) is, if someone has left that to the theme: `dock`, `taskbar`, or `icons` for minimized windows as icons on the desktop |
| `launcher-look` | the style of the [menu with all apps](../../apps/launcher/ALL-APPS.md), if someone has left that to the theme: `menu`, `list`, `two-columns` or `full-screen` |
| `dock-side` | `bottom`, `left` or `right`, if someone has left that to the theme |
| `taskbar-height` | 28 to 48 pixels, usually 40 |
| `file-icon-size` | how large icons of files are if nobody has chosen that, from 32 to 96 pixels |
| `desktop-look` | what the desktop has if nobody has chosen a wallpaper: our `picture`, only the color `backdrop` (`plain`), or `wallpaper.jpg` in the folder of the [images](#images) of the theme (`own`), and the color if there is none |
| `dock-tile` | 48 to 80 pixels, if everything in the dock should be on a square tile of this size, which looks like `dock-item` |
| `dock-gap` | 0 to 8 pixels between two things in the dock, usually 4. With 0, the tiles touch, and there are no lines between the parts of the dock |
| `dock-margin` | 0 to 16 pixels between the dock and the edge of the screen, usually 8 |
| `start-look` | the button for all apps in the taskbar: `label`, an icon with a name, `round`, only the icon in a circle, or `logo`, only our logo in its colors, on a button that is as wide as that needs |
| `titlebar-height` | 16 to 48 pixels. 36 with `dots`, where it is at least 28, 40 with `flat`, and otherwise 26. It is higher if larger text needs that |
| `window-button-gap` | the space between buttons, up to 12 pixels. Otherwise there is only a bit next to the one that closes |
| `window-close-width` | 11 to 64 pixels, if the button that closes isn't as wide as the others |
| `window-button-width`, `window-button-height` | 11 to 48 pixels wide and 11 to 32 high, for `squares` (20 by 18), `flat` (32 by 32) and `boxes` (16 by 16). One can also hit them a bit next to what is drawn |
| `window-frame-width` | 1 to 40 pixels, usually 4: the frame around windows with `squares` or `boxes` |
| `window-frame-top` | how much of that is above the title bar, if that is something else. With a `tab`, that is below it, and `titlebar-height` is both together |
| `window-frame-bottom` | 1 to 40 pixels, if it is wider or narrower below the window |
| `window-box-width` | 1 to 8 pixels, if the frame is wider or narrower around dialogs without a title bar (`sheet-look=box`) |
| `window-frame-corners` | what shows where the frame can be resized to both sides: `plain`, `notches` (lines across it) or `arms` (two bars at each corner), with the skin `window-frame-mark` |
| `window-labels` | `frame`: the frame says below the window which app it is, whether it is active, and its size, in the skins `window-label` and `window-label-active`. It needs about 16 pixels of `window-frame-bottom` |
| `window-words` | words on the buttons of windows instead of signs: `usual` (Minimize, Maximize, Close) or `stern` (Terminate) |
| `second-language` | labels are in this language, too, such as `ja`. Whoever reads that one anyway gets English. People can choose another, or none, see [there](../../services/localization/LOCALIZATION.md#labels-in-two-languages) |
| `second-language-for` | which labels, and how large, such as `title=lg group=base menu=none` |
| `desktop-picture` | a wallpaper that is drawn, such as `drawn:ziggurat`, if `desktop-look` is `own`. Those in [`SCENES.md`](../../libs/scenes/SCENES.md) |
| `window-animation` | how windows open, close, and are minimized: `zoom` (they fade, and get a little larger), `fade`, `glass` (they fade and tilt a bit, and go down to the taskbar), `outlines` (which fly between icons and windows), `minimize-outlines` (only to where they are minimized), `title` (only the title bar flies to the taskbar and back) or `none` (nothing moves). See [there](../../services/windows/WINDOWS.md#as-themes-want-it) |
| `window-drag` | what follows the pointer while someone moves or resizes a window: the window (`live`), an `outline`, or a `frame` that is as wide as that of windows. See [there](../../services/windows/WINDOWS.md#moving-and-resizing) |
| `window-zoom` | what the button for the size does: `full` (the full screen, as without a theme), `fill` the screen (maximize), or `fit` the window to its content. A theme in the manner of a system with another button should say so |
| `scroll-bars` | `overlay`, or `always`, with their own space while there is something to scroll |
| `scroll-bar-side` | `right` or `left`, for those that are always visible |
| `overscroll` | `on`: one can scroll a bit further than the ends, and it comes back. With `stretch`, what is scrolled gets longer from that end, with `glow`, there is a light in the accent color, and with `off`, it only stops |
| `scroll-arrows` | buttons at their ends: `ends` (or `true`) for one at each, `together` for both at the bottom or right, or `thumb` for both on a thumb that is always equally long (`scroll-knob`). A line behind that shows how much there is, and small buttons at the ends go there. With `ends`, dragging the thumb far away from the bar takes it back |
| `pixel-fonts` | when text has the `pixel-font`: `auto`, `always` (also on sharp displays, with larger pixels) or `never` |
| `menu-look` | `glass` or `plain` |
| `menu-signs` | `auto`, or `always`, so all menus have space for check marks at the left |
| `group-look` | `card`, or `etched`: settings are closer together, in a box with the title in its line |
| `switch-look` | `slide`; `radio`: the radio buttons On and Off, as on nearly all systems before there were phones; `segmented`: On and Off as buttons that touch each other, as in OPEN LOOK; `check`: a checkbox at the end of the row, as in NeXTSTEP; or `button`: one that stays down while it is on, with a light in it, as on workstations of SGI |
| `tab-look` | `pill`, `wide` (the same, but together as wide as the page), or `folder`: tabs at the left that stick out of the page, and are open at the bottom. The one that is chosen is 2 px larger |
| `navigation-look` | Back and Forward in toolbars: `group`, like all other buttons, or `round`, two round ones with thick arrows and the skins `navigation…`. Toolbars know them by their icons, so apps have nothing to do with it. A single Back, as in narrow windows, is round, too |
| `stepper-look` | `sides`, or `stacked`: a field with two arrows above each other after it |
| `dial-look` | what is around a `dial`: an `arc`, or `ticks` |
| `select-look` | what opens below a `select`: a `menu`, or a `list` right below it, with the skins `select-list` and `select-list-item` |

Text size, contrast and less motion aren't up to themes, only to people.

### `[palette]`

The [colors](../../system/compositor/THEME.md) by their names, as `#rgb`, `#rrggbb` or `#rrggbbaa`, and the names of corners and sizes
as in the compositor's `theme` objects, in pixels. GTK, Qt and Wine get these, too.

| Key | |
|---|---|
| `titlebar-end`, `titlebar-inactive-end` | if a title bar goes from one color to another |
| `on-titlebar`, `on-titlebar-inactive` | the title |
| `accent-light` | a lighter accent color, for the light in a switch and so on |
| `on-field`, `tooltip`, `on-tooltip` | text in fields and lists, unless it is `fg`, and what tooltips look like |
| `edge-light`, `edge-lighter`, `edge-dark`, `edge-darker` | of hard edges, from the brightest to the darkest |
| `control-radius`, `check-radius`, `item-radius`, `menu-radius`, `card-radius`, `window-radius` | corners |
| `control-size`, `control-sm-size`, `control-lg-size`, `control-xl-size`, `check-size`, `item-size`, `track-size` | heights |
| `caret-size` | how wide carets are, usually 2 |
| `progress-block` | How wide the blocks are that progress bars are filled with, with the gap after each, so that there are only whole ones. The skin `progress-fill` has to draw them. Without it, bars are filled evenly |
| `toolbar-size`, `toolbar-md-size`, `toolbar-sm-size` | How high toolbars are: usually 52, 48 and 44, depending on the app. Leave a few pixels around `tool-size` |
| `tool-icon-size` | How large the icons of buttons are that are alone in a toolbar, if they are larger than `tool-size` allows, such as 32. `toolbar-size` has to have space for them |
| `tool-size`, `tool-wide-size` | How high what is in them is, and how wide a button in a group. Icons get smaller to fit |
| `tool-field-size` | How high fields are there, if that is something else than `tool-size` |
| `document-bar-size`, `document-tab-size`, `list-header-size` | heights of the bar with the tabs of documents, of one of them, and of the names of columns |
| `control-padding`, `field-padding`, `item-padding`, `menu-padding`, `group-padding` | |
| `control-sm-padding`, `control-lg-padding`, `control-xl-padding`, `toolbar-padding`, `tool-padding`, `sidebar-padding`, `side-item-padding`, `list-padding`, `tab-padding`, `card-padding`, `page-padding`, `dialog-padding`, `buttons-padding`, `status-padding`, `stack-padding`, `document-tab-padding`, `switcher-padding`, `switcher-item-padding`, `shortcut-padding`, `tool-back-padding`, `scroll-bar-padding` | How much space there is in more things, see [the classes](../../system/compositor/THEME.md#corners-and-sizes). `buttons` is between the buttons of a dialog, `tool` between what is in a toolbar, `stack` between a title and its card |
| `font`, `monospace-font`, `font-size` | A list as in CSS. The first font that is there counts |
| `bold-font` | for bold text, if it has another font |
| `pixel-font` | One that is made of pixels, such as `BYO Pixel Sans`. Text has it on displays that aren't sharp (less than 1.5 pixels for each of ours), if its size is near one with whole pixels, such as 11 or 22, and nothing is made smaller for the display after it was drawn. Otherwise, it has `font`, which should be about as wide. See `pixel-fonts` |
| | Fonts that are only for themes are in [`assets/fonts/themes`](../fonts/themes/make.py): `BYO Pixel Mono` (16), `BYO Pixel Tall` (16), `BYO Pixel Square` (8 or 16), `BYO Pixel Serif` (12), `BYO Squeezed Caps` and `BYO Squeezed Sans` (for large text, they are squeezed more), `BYO Crooked` and `BYO Wedge` |
| `corners` | `square`: nothing is round, except for what has the class `rounded-always` |
| `effects` | `flat`: no bubbles, relief, soft shadows, or blur |

With only one of `[palette.light]` and `[palette.dark]`, there is only that scheme, whatever someone has chosen, and the
settings say so. If someone wants more contrast, `fg-muted`, `fg-faint` and the colors of lines are ours.

#### Few colors

With black and white or 16 colors, all windows, controls and text are black and white, as most themes would be hard to read there otherwise. A theme that
fits to such screens can have tables with the colors that are different, at the end of its palette:

```toml
[palette.light.few-colors]
titlebar-end = "#000080"
edge-lighter = "#c0c0c0"

[palette.light.no-grays]
titlebar = "#000000"
on-titlebar = "#ffffff"
```

- `few-colors` is for 16 colors, 4 grays and so on. If it is there, all the other colors of the palette count as well, so use those that there are: `#000000`, `#808080`,
  `#c0c0c0`, `#ffffff`, `#000080`, `#008080` and so on.
- `no-grays` is for black and white, CGA, and most e-ink with colors. What it doesn't say is black and white as always.

`[palette.few-colors]` and `[palette.no-grays]` are for both schemes. They can only have colors. With a [combination](#colors) that someone has chosen, they don't count. Skins can have classes such as
`few-colors:border` and `no-grays:bg-black`. Look at all of them with `--colors=16`, `gray4`, `cga` and `mono`.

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
- The first one counts until someone chooses another. It is usually the one of the palette, so it only needs a name. Until then, people see
  “Multicolor”: an [app with an accent color](../../services/apps/APPS.md#accent-colors) has the one of these whose hue is the nearest. So they should be
  spread over all hues.
- People see its `accent` in the settings, or another color of its palette with `shown = "accent-light"`.
- With both schemes, `light = { … }` and `dark = { … }` in it are for one of them.
- If text can't be read with one, it isn't there. See [Mistakes](#mistakes).
- What someone has chosen is `theme-accent` in the settings. Another theme with the same `<id>` has it as well.

So that skins follow it, use names such as `bg-accent`, `accent-light` and `accent-pressed` in them, not numbers.

Without this table, but with an `accent` in the palette, there is only that one.

### `[colors]`

Combinations of colors, which people choose as “Color scheme” in the settings. If there is this table, they can also make their own there.
Each has a name and a few colors. Everything else follows from them:

```toml
[colors]
standard = { name = "Standard" }
sand = { name = "Sand", face = "#d5ccbb", window = "#ffffff", title = "#008080", title-end = "#a0c8c8", selection = "#008080", desktop = "#a28d68" }
night = { name = "Night", face = "#000000", window = "#000000", title = "#800080", selection = "#800080", desktop = "#000000", edge-dark = "#808080" }
```

| Key | | In the palette |
|---|---|---|
| `face` | buttons, windows, toolbars and menus | `surface`, and all that depends on it |
| `text` | text on that | `fg`, `fg-muted`, `fg-faint` |
| `window` | fields and lists | `field` |
| `window-text` | text in them. Usually the same as `text` | `on-field` |
| `title`, `title-end`, `title-text` | the title bar of the active window. Without `title-end`, it has only one color | `titlebar`, `titlebar-end`, `on-titlebar` |
| `inactive-title`, `inactive-title-end`, `inactive-title-text` | those of others | `titlebar-inactive`, `titlebar-inactive-end`, `on-titlebar-inactive` |
| `selection`, `selected-text` | what is selected | `accent`, `on-accent` |
| `desktop` | behind the windows | `backdrop` |
| `tooltip` | text on it is black or white | `tooltip`, `on-tooltip` |

- All of them are optional, and must be opaque. What one doesn't say is as in the palette. The first one counts until someone chooses another,
  so it usually only has a name.
- The names of colors in the palette work, too, and count more than what follows from the others, such as `edge-dark`, `raised` or `hover`.
- `raised`, `control…`, `hover`, `line…`, `selected-inactive` and `edge-…` follow from `face`: what is two thirds as bright as `surface` in the palette is two
  thirds as bright as `face`, and what is half way from there to white is that here, too. Title bars do the same if they are gray and the
  combination doesn't say anything about them. If `face` is almost black, what was darker is lighter instead, so that one still sees it.
- **In skins, use the names of the palette. Grays such as `#aaaaaa` in brackets follow `face` in the same way, but other colors, and the words `white` and
  `black`, always stay as they are.**
- Text can always be read: one that has too little contrast is black or white instead, also `inside-fg-…` in skins. If a title can't be read on both ends of its bar, these
  come closer to each other.
- With a dark `face`, the whole desktop has the dark `color-scheme`, also websites, for example.
- This is only for themes with one of `[palette.light]` and `[palette.dark]`.
- With `[accents]`, too, an accent color that someone chooses comes on top of the combination. The first one, if it only has a name, is what the combination says.

What someone has chosen is in the domain `appearance`, for each theme on its own: `colors-<id>` is the ID of a combination, or the colors themselves, such as
`"face=#d5ccbb title=#008080"`. `saved-colors-<id>` has those that people have saved, one in each line, such as `Mine: face=#d5ccbb title=#008080`.

### `[skins]`

Apps and daemons only say what something is, such as `skin-button`. A skin is the list of classes that this stands for, as
in any `class`. It replaces ours completely, so say all that it needs.

- States are more classes after the first one: `skin-button skin-button-hover`. They only have to say what is different.
- Classes can begin with `light:`, `dark:`, `multicolor:`, `contrast-more:`, `motion-reduce:`, `motion-safe:`, `ltr:` and `rtl:`. Use `ps-3`, `me-2` and `border-s` rather than `pl-3` and so on, as everything is turned around in Arabic and Hebrew.
- `edge-raised`, `edge-sunken`, `edge-field`, `edge-pressed`, `edge-etched` and `edge-none` are hard edges. Others are
  `edge-[edge-light_edge-dark,#fff_#808080]`: rings from the outside in, each with a color for the top and left, and one for the
  bottom and right.
- `bg-[repeating-linear-gradient(to_bottom,#fff_0px_1px,#777_1px_2px)]` has lines, and `bg-checks from-white to-surface` checks. In
  brackets, `_` is a space.
- `edge-dotted` is one more line of dots, for what has the focus, a pixel inside of the others.
- `matter-[clay_rough_5px,#d2aa7a]` is a [material](../../system/compositor/THEMES.md#materials): clay, parchment, leather, stone, metal or wood, also for corners that are cut or
  have steps of pixels, and sides as crooked as those of a broken tablet. `bloom-[8px_15%]` has [light spread](../../system/compositor/THEMES.md#bloom) from what is bright.
- `splash` has ink spread from where something is pressed, in a bit of `fg`, or another color, as in `splash-white/25`. `splash-none` takes it away
  again, so `button-disabled` needs it if `button` has `splash`.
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
  `group`, `select`, `segmented`, `tab-bar`, `stepper`, `field`, `field-inline`, `field-bubble`, `well`, `font-well`, `location-well` and `card`. Ours have
  it, but a skin replaces them. `inside-fg-inherit` takes it back, for `button-ghost`, which comes after `button`.
- `window-frame` is on top of the window, and wider at each side by `window-frame-width`, which its border is as wide as. So it has to be
  hollow: `border-4 border-surface edge-raised`. A material or an image is behind the window instead, so that ornaments have to be within the width of the frame, and
  `window-content`, `titlebar` and `window-menu-bar` need a background.

More about these classes is in the [`THEMES.md`](../../system/compositor/THEMES.md) of the compositor.

### `[images]`

A skin can have an image instead of its background, border and edges. It is cut into nine parts: the corners stay as they are, and what is
between them gets longer.

```toml
[skins]
button = "rounded-control border border-control-line bg-control"

[images]
button = 4                                          # pixels at each side
titlebar = "6 6 4 6"                                # top, right, bottom, left
progress-fill = { slice = "2 0", repeat = "tile" }   # `stretch` without it
```

- The files are PNGs in the folder `<id>` next to `<id>.toml`, and have the names of the skins: `button.png`, `button@2x.png` and
  `button@3x.png`. One is enough. The compositor takes the one that fits the display.
- Slices are in the pixels of `button.png`, and the others have to be exactly 2 and 3 times as large. An image has at most 256 KB,
  and 256 × 256 pixels at 1x. Its slices have to be smaller than it is.
- The skin has to be in `[skins]`, too. Its classes count as long as there is no file, or something is wrong with it. Paddings,
  sizes and colors of text always do.
- Each state needs an image of its own, such as `button-hover`. If it has none, its classes are on top of the image of `button`, or
  instead of it with `bg-none`.
- `window-frame` and `window-frame-active` can have one, which is behind the window. [`frames.py`](frames.py) draws those of our themes:
  `python3 assets/themes/frames.py gingerbread`. `overview-ring` can't have one, as it is only around something.
- When images change, save the `.toml` as well. Only that is watched.
- Images don't follow accent colors and combinations. For all but the first ones, they are in a folder with the ID of the accent color or
  combination, such as `<id>/olive/button.png`. Without that folder, the classes count for them.

### `[colored]`

Skins that are different as soon as someone chooses another accent color or combination than the first ones, for those with colors that
aren't of the palette. They take the place of those in `[skins]`.

#### Those of “Redmond Blue”

They are our own drawings (“Meadow”), which `assets/nudge/fetch.sh` gets, to `assets/nudge/themes/redmond-blue/`. Folders of images there, or
in `byo-os/theme-images` of the data folders, count if there is none next to the theme. Without them, its classes do. These are their names,
sizes at 1x and slices. They have no text and no signs on them, and transparent corners where they are round:

| File | Size | Slices (top, right, bottom, left) | |
|---|---|---|---|
| `button` | 21 × 21 | 4 | the outline and the light face |
| `button-hover` | 21 × 21 | 4 | orange inside of the outline |
| `button-pressed` | 21 × 21 | 4 | a bit darker, the shadow at the top |
| `button-primary` | 21 × 21 | 4 | blue inside of the outline |
| `button-primary-hover` | 21 × 21 | 4 | as `button-hover` |
| `button-primary-pressed` | 21 × 21 | 4 | as `button-pressed` |
| `window-button` | 21 × 21 | 4 | blue, without a sign, also around it |
| `window-button-inactive` | 21 × 21 | 4 | paler |
| `window-button-hover` | 21 × 21 | 4 | lighter |
| `window-button-pressed` | 21 × 21 | 4 | darker |
| `window-button-close` | 21 × 21 | 4 | red |
| `window-button-close-inactive` | 21 × 21 | 4 | pale red |
| `window-button-close-hover` | 21 × 21 | 4 | lighter red |
| `window-button-close-pressed` | 21 × 21 | 4 | darker red |
| `taskbar` | 16 × 30 | 4 0 | from the light line at the top to the dark one at the bottom |
| `start-button` | 48 × 24 | 4 12 4 4 | green, round at the right |
| `start-button-hover` | 48 × 24 | 4 12 4 4 | a bit lighter |
| `start-button-pressed` | 48 × 24 | 4 12 4 4 | darker |
| `taskbar-button` | 24 × 24 | 4 | light blue |
| `taskbar-button-hover` | 24 × 24 | 4 | lighter |
| `taskbar-button-pressed` | 24 × 24 | 4 | dark, for the active window |
| `scroll-thumb` | 15 × 24 | 4 | without the lines in the middle |
| `scroll-thumb-hover` | 15 × 24 | 4 |  |
| `scroll-thumb-pressed` | 15 × 24 | 4 |  |
| `scroll-button` | 15 × 15 | 4 | without the arrow |
| `scroll-button-pressed` | 15 × 15 | 4 |  |
| `progress-fill` | 10 × 11 | 2 0, tile | one block with the gap after it, tiled |

With one number, it is for all sides, and with two, the first is for the top and bottom.

## What a skin can have

Themes also change what asks for permissions and passwords. So they are only about how something looks. They can't hide
it, move it, or make it so small that nobody sees it, and `byo-settings` leaves out all classes but these:

- colors, gradients, borders and rings of up to 4 px, corners, edges, shadows, bubbles and so on, fonts, and transitions
- `opacity-40` and more, and text in colors that one sees through as little as that
- text from `text-xs` to `text-xl`
- paddings, margins and gaps of up to 16 px, such as those of `form-group` and `form-row`
- heights from 16 to 48 px, but not for what is around something else, such as `alert` and `menu`
- `window-frame` and `overview-ring` only have what is at their edges: no backgrounds, and no shadows. `window-frame` can also have `matter-…`, `glass…` and
  `backdrop-blur-…`, which are behind the window, and `window-frame-filled` all that others can
- any size from 1 to 48 px, `rotate-45`, and negative margins, only for small parts: `scroll-…`, `slider-…`, `progress-…`,
  `checkbox…`, `radio…`, `switch…`, `stepper…`, `dial-…`, `spinner-…`, `status-light…`, `window-button…`, `select-sign…`, `select-button`, `row-sign…`, `menu-arrow…`, `tab-left…`, `tab-right…`,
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
| Buttons | `button` `button-hover` `button-pressed` `button-disabled` `button-focus`. With what comes on top of them: `button-primary` `button-primary-hover` `button-primary-pressed` `button-primary-disabled` `button-danger` `button-danger-hover` `button-danger-pressed` `button-danger-disabled` `button-ghost` `button-ghost-hover` `button-ghost-pressed` `button-ghost-disabled`. For whole rows, without `button`: `button-row` `button-row-hover` `button-row-pressed` `button-row-disabled` |
| Their text | `button-label` `button-label-pressed` `button-label-disabled` `button-primary-label` `button-primary-label-disabled` `button-danger-label` `button-danger-label-disabled` `button-ghost-label` `button-ghost-label-disabled` `button-row-label` `button-row-label-pressed` `button-row-label-disabled`. The cross that some have instead: `button-sign` `button-sign-disabled` |
| Buttons in toolbars | `bubble` `bubble-solid` `bubble-disabled` `bubble-solid-disabled` `bubble-accent` `bubble-danger` `bubble-quiet` `bubble-raised` `bubble-label` `bubble-label-disabled` `bubble-accent-label` `bubble-danger-label` |
| On top of these, below the pointer and so on | `bubble-back` `bubble-hover` `bubble-pressed` `bubble-selected` `bubble-toned-hover` `bubble-toned-pressed` |
| Control Center | `tile` (what one presses) `tile-on` (what is on) `tile-pressed` (on top of these) `tile-button` (round ones) `tile-box` (around a slider), and on a desktop `tile-group` (around rows) `tile-line` (between them). `pull-down` is what they are on on a phone |
| Widgets | `widget` (below what they show, which often has a color of its own) `widget-shape` (only its corners) `widget-corner` (the round buttons at its corners while widgets are changed) |
| Groups of them | `group` `group-lines` `group-solid` `group-disabled` `group-solid-disabled` `group-idle` (all buttons in it are disabled) `group-item` `group-line`, on top of `bubble-back` for the buttons at the ends `group-first` `group-last` `group-only`, for all of them `group-back` (before these) and `group-selected` (after all others), so that each can have a shape of its own, `toolbar` `toolbar-shade` `toolbar-label` `toolbar-caption` `toolbar-caption-disabled` (the names below what is in it) (what is only read there) |
| A page with its title right below the toolbar | `page-top`, for more space where the toolbar has a color or an edge of its own |
| Back and Forward, with `navigation-look=round` | `navigation` (around both) `navigation-button` `navigation-button-hover` `navigation-button-pressed` `navigation-button-disabled` `navigation-arrow` (around the arrow, for a shadow) `navigation-sign` (its lines) `navigation-sign-disabled` |
| Fields | `field` `field-focus` `field-disabled` `field-inline` `field-bubble` `field-bubble-focus` `field-search` `field-search-focus` (on top of these, for searching) `field-wrong` (on top of them, if what is in it isn’t right) |
| Tokens, such as people in a field for addresses | `token`, and on top of it `token-selected` `token-wrong`, and for the text `token-label` `token-label-selected` `token-label-wrong` |
| Where one drops a color or a font, and where one chooses a place | `well` `well-active` `well-disabled` `well-bubble-active` `font-well` `font-well-hover` `font-well-active` `font-well-disabled` `location-well` `location-well-hover` `location-well-active` `location-well-disabled` |
| All controls | `focus-ring` `control-label` `control-label-disabled` `control-disabled` |
| Check boxes | `checkbox` `checkbox-hover` `checkbox-on` `checkbox-on-hover` `checkbox-disabled` `checkbox-sign` `checkbox-mixed` (the line if only some of what it stands for is on) |
| Radio buttons | `radio` `radio-hover` `radio-on` `radio-on-hover` `radio-sign` |
| Switches | `switch` `switch-hover` `switch-on` `switch-on-hover` `switch-knob` `switch-knob-on` (on top of it) |
| Signs in buttons instead of a label, such as a cross | `button-sign` `button-sign-disabled` |
| Switches as buttons, and the light in them | `switch-button` `switch-button-on` `switch-button-pressed` `switch-led` `switch-led-on` |
| Settings, with a label for each | `form-group` `form-group-head` (around the title and what is next to it) `form-group-title` `form-group-note` `form-row` `form-row-held` `form-grip` `form-separator` `form-label` `form-note` |
| Choosing from a menu | `select` `select-label` `select-list` `select-list-item` `select-hover` `select-disabled` `select-bubble` (in a toolbar, on top of `bubble`) `select-bubble-hover` `select-focus` `select-button` `select-sign` `select-sign-disabled` `select-sign-up` (above the other one) |
| Steppers | `stepper` `stepper-disabled` `stepper-button` `stepper-button-hover` `stepper-sign` `stepper-sign-disabled`. With `stacked`, also `stepper-value` (the number), `stepper-side` (around the buttons), `stepper-arrow` `stepper-arrow-up` `stepper-arrow-down` `stepper-arrow-disabled` |
| Sliders and progress | `slider-track` `slider-fill` `slider-fill-hover` `slider-knob`, in it `slider-face`, which leaves 1 px of it free, and in that `slider-grip`; `slider-mark`, a line at the value that is recommended; `slider-ticks` below it, with one `slider-tick` for each step. With these, `slider-knob-ticks`, `slider-face-ticks` and `slider-grip-ticks` are on top of the others, for knobs that point at them. For a gap next to the knob, `slider-done` and `slider-rest` are the line before and after it, instead of `slider-track` and `slider-fill`, with a margin at that side. If a slider begins at another value, `slider-done-plain` is on top of the first, and `slider-fill-part` on top of `slider-fill`. `progress-track` `progress-fill` `progress-fill-error` `progress-fill-paused` `progress-rest` (what isn't done yet, for the same) |
| Dials | `dial-knob` `dial-knob-hover` `dial-knob-pressed` `dial-mark` (the line on it) `dial-value` (the number below it) `dial-tick` `dial-tick-on` (the lines around it, and those up to its value). The arc has the colors `accent` and `line-strong` |
| Spinners | `spinner-spoke`, one of its eight lines, which are fainter one after the other |
| Status lights | `status-light`, and on top of it `status-light-good` `status-light-warning` `status-light-bad` `status-light-info` `status-light-off` |
| The round button with a question mark | `help-button` `help-button-hover` `help-button-pressed` `help-button-disabled` `help-button-label` `help-button-label-disabled` |
| Links | `link` `link-visited` `link-hover` `link-pressed` `link-disabled`, and those that explain a word `link-term` `link-term-visited` `link-term-hover` `link-term-pressed` `link-term-disabled` |
| One of several | `segmented` `segmented-item` `segmented-hover` `segmented-selected` `segmented-first` `segmented-last` (at the ends, on top of these) `segmented-label` `segmented-label-hover` `segmented-label-selected` `tab-bar` `tab` `tab-hover` `tab-selected` `tab-first` `tab-last` `tab-front` (around the selected one, which is 2 px into its page, or 1 with `mb-px`) `tab-label` `tab-label-hover` `tab-label-selected` |
| Tabs at the bottom of a phone | `bottom-bar` `bottom-bar-item` `bottom-bar-item-selected` |
| Tabs of documents | `document-tab-bar` `document-tab-bar-side` `document-tab` `document-tab-hover` `document-tab-selected` `document-tab-button` `document-tab-button-hover` `document-tab-sign` `document-tab-sign-hover` `document-tab-dragged` (also the small picture of a window that a dragged tab becomes, so `rounded-full` would look odd). Next to a toolbar, unless `tab-look` is `folder`: `document-tab-bubble` `document-tab-bubble-solid` (behind the active one) `document-tab-bubble-item` `document-tab-bubble-hover` `document-tab-bubble-dragged`. Their buttons are `bubble`, and have no own ones |
| Lists | `list` `list-header` `list-header-cell` `list-header-cell-selected` (the one that the list is sorted by) `list-header-line` `list-item` `list-selected` `list-selected-inactive` `list-selected-inside` (as `side-item-selected-inside` below) `grid-item` `grid-selected` (on top of the ones before, for icons) |
| The sign at the start of a row that opens it | `row-sign` `row-sign-open` `row-sign-minus` `row-sign-plus` (the lines in it, for a box as in Windows 98) |
| Their text, and what is fainter in them | `list-label` `list-label-selected` `list-detail-label` `list-detail-label-selected`. The last of each are also there when the list doesn’t have the focus, so white text belongs into `list-selected`, as `inside-fg-white` |
| The list of pages at the side of a window | `source-list` `sidebar` (all of the pane at the side, where `pt-safe` makes it begin below a toolbar) `sidebar-back` (what fills that in most apps, on top of it) `side-item` `side-item-label` `side-item-selected` `side-item-selected-inside` (only for looks of platforms that draw the row themselves: `inside-fg-…` for what apps have in it) |
| With `folder`: the page below `tabs`, and the sides of a tab | `tab-page` `tab-left` `tab-left-hover` `tab-left-selected` `tab-right` `tab-right-hover` `tab-right-selected` |
| Around a picture or page that one looks at or works on, such as in Paint | `canvas` |
| Buttons in notifications | `card-button` `card-button-label` |
| The frame of small pictures, such as those of themes in Settings: 2 pixels, with a border, or padding below edges | `picture`, and `picture-chosen` on top of it |
| The line at the bottom of a window, and the parts of it | `status-bar` `status-field` |
| Around others | `card` `group-box` `separator` `tooltip` `alert` `dialog` (the content of other dialogs, on top of `window-content`) `sheet` `sheet-title` (its heading, which isn’t there if dialogs have a title bar) `popover` `floating` (small bars over what is in a window) `floating-list` (suggestions below a field) `prompt` (a question over a page of the browser) |
| Small panels that people can move, such as the dictionary and the writing tools, unless windows have a frame | `floating-panel` `floating-panel-content` `floating-panel-title` (the bar at the top) `floating-panel-label` (its text) `floating-panel-close` `floating-panel-close-hover` `floating-panel-close-pressed` `floating-panel-sign` (the cross, only on phones; elsewhere they have the dot of windows). With `window-signs`, they have the frame, title bar and close button of windows instead, but a bit smaller, and `window-content` behind what is in them |
| Menus | `menu` `menu-plain` `menu-item` `menu-item-active` `menu-item-plain` `menu-item-label` `menu-item-label-danger` `menu-item-label-disabled` `menu-item-label-active` `menu-item-keys` `menu-item-keys-disabled` `menu-item-keys-active` `menu-arrow` `menu-arrow-active` `menu-arrow-disabled` (with `menu-look=plain`) `menu-separator` `menu-bar` `menu-bar-content` (around what is in the panel) `menu-bar-item` `menu-bar-item-active` `menu-bar-label` |
| Menus that stay on the screen, menus in windows, and the panel with `panel-look=corner` | `menu-title` `menu-title-label` `menu-title-close` `window-menu-bar` `pulldown` `pulldown-active` (its titles, on top of `menu-bar-item`) `pulldown-sign` (after each of them) `panel-corner` (on top of `menu-bar`) |
| Dock and launcher | `dock` `dock-item` `dock-dot` (below what runs, where one can see the dock) `dock-dot-active` `launcher` `launcher-main` (around the list of apps, for space next to it) `launcher-header` (the name of whoever uses this, with `launcher-look=two-columns`) `launcher-pins` (the column with apps, with that or `list`) `launcher-side` (the column with folders, next to that) `launcher-item` `launcher-item-selected` (kinds of apps in it) |
| The [keyboard on the screen](../../services/keyboard/KEYBOARD.md) | `keyboard`, with `keyboard-loose` on top of it where it isn't at the edge of the screen, `keyboard-key`, and on top of it `keyboard-key-special` (keys that type nothing, such as Shift), `keyboard-key-primary` (Return, if it does something else than a new line), and one of `keyboard-key-pressed` and `keyboard-key-primary-pressed`. `keyboard-preview` is the letter above a finger, and what one can choose there |
| [Controllers of games](../../services/controllers/CONTROLLERS.md) on the screen | `controller-button` (buttons, and what is moved of sticks and sliders, always round), `controller-well` (what these lie in), `controller-cross`, and in it its four arms `controller-arm` and `controller-middle`. Ours is one bubble in the shape of a cross. Most themes have a transparent one, and arms that look like buttons. `controller-button-pressed` `controller-arm-pressed`. On top of a game, each also gets `controller-button-over` `controller-well-over` `controller-cross-over` `controller-arm-over` `controller-middle-over`, `controller-button-over-pressed` `controller-arm-over-pressed`, and what is written on them `controller-label-over` |
| Around what has the focus while someone uses a controller [without a game](../../system/compositor/INPUT.md#without-a-pointer) | `controller-focus`, and `controller-focus-entered` if the arrows are for what is in it, such as a slider. It is on top of what is in it, and its border is 3 px away from that |
| Taskbar | `taskbar` `panel-taskbar` (its end with icons and the clock, with `panel-look=taskbar`) `taskbar-button` (also folders and apps that are kept there) `taskbar-button-hover` `taskbar-button-pressed` (that of the active window) `taskbar-button-attention` `start-button` `start-button-hover` `start-button-pressed` |
| What people read or write, such as a note or a page of Help, if it fills a part of a window | `document` |
| Names of files on the desktop, unless the wallpaper is bright, and what is behind each line of them | `desktop-name` `desktop-name-plate` |
| Icons on the desktop, with `dock-look=icons` | `desktop-icon` `desktop-icon-selected` `desktop-icon-label` (around the title) `desktop-icon-label-selected` `desktop-icon-text` `desktop-icon-text-selected` |
| Windows | `window` `window-active` `window-scrim` (over one that waits for a dialog, with `sheet-look=box`, and `hidden` without a theme) `window-content` `window-content-line` `window-frame` `window-frame-active` `window-frame-box` (after these two, with `sheet-look=box`) `window-frame-mark` `window-frame-mark-level` (what is at the corners, and what is different about it if it is level) `titlebar` `titlebar-active` `titlebar-lines` `titlebar-lines-active` `titlebar-text` `titlebar-text-active`, and with `window-signs=flat` `titlebar-menu` (around the sign after the title) `titlebar-menu-sign` `titlebar-menu-sign-active` |
| Their buttons, unless they are dots | `window-button` `window-button-inactive` `window-button-hover` `window-button-pressed` `window-button-menu` (the one at the left with `window-buttons=menu`) `window-menu-sign` (what is in that) `window-menu-sign-inactive` `window-sign-on` (of `blocks`, when the window is as large as it can be) `window-sign` `window-sign-inactive`; of a `strip`, `window-sign-line` `window-sign-line-inactive` (around its signs), `window-strip` `window-strip-inactive` (the border around it) and `window-strip-line` `window-strip-line-inactive` (between its buttons) |
| What is below the window with `window-labels=frame`, and the words with `window-words` | `window-label` `window-label-active` `window-button-word` `window-button-word-inactive` `window-button-close-word` |
| Labels in a [second language](#appearance) | `second-label` `second-title` (that of a window) |
| The other two with `beads`, on top of these | `window-button-minimize` `window-button-minimize-inactive` `window-button-minimize-hover` `window-button-minimize-pressed` `window-button-maximize` `window-button-maximize-inactive` `window-button-maximize-hover` `window-button-maximize-pressed` |
| The button that closes, on top of these | `window-button-close` `window-button-close-inactive` `window-button-close-hover` `window-button-close-pressed` |
| Behind windows that fill the screen, and around the title | `window-frame-filled` `titlebar-title` `titlebar-title-active`, and with `titlebar-shape=bubble` also `titlebar-bubble` `titlebar-bubble-active`, or instead with `wide` `titlebar-wide` `titlebar-wide-active` (up to the edge of the window), `titlebar-wide-sides` `titlebar-wide-sides-active` (on top of that and of the frame, for lines all the way down) and `titlebar-wide-bar` `titlebar-wide-bar-active` (only between them) |
| Their buttons, as dots | `window-tray` `window-dot` `window-dot-active` `window-handle` `window-handle-resting` |
| Going from one to another | `switcher` `switcher-item` `switcher-item-active` `switcher-text` `switcher-text-active` `overview` `overview-name` `overview-name-current` `overview-title` `overview-title-text` `overview-close` `overview-mini` `overview-ring` `overview-space` `overview-space-current` `overview-space-over` `overview-new-space` |
| Halves of the screen, and dragging | `snap` `snap-picker` `snap-tile` `snap-tile-chosen` `snap-tile-other` `drag-file` `shelf` `shelf-over` `shelf-glow` `shelf-slot` |
| Scroll bars | `scroll-bar` `scroll-bar-horizontal` (behind all of one that is always there, for what a track with a margin leaves free) `scroll-track` `scroll-track-idle` `scroll-thumb` `scroll-thumb-hover` `scroll-thumb-pressed` `scroll-thumb-hidden` `scroll-button` `scroll-button-horizontal` `scroll-button-pressed` `scroll-sign`. If there is nothing to scroll, `scroll-track-empty` `scroll-button-disabled` `scroll-sign-disabled`. For each direction, `scroll-sign-up` `scroll-sign-down` `scroll-sign-left` `scroll-sign-right`, which are turned as the usual sign needs, unless they have `rotate-0`. In the thumb, `scroll-grip`, also with `scroll-grip-horizontal`. Between two of them, `scroll-corner`. With `scroll-arrows=thumb`, also `scroll-knob` `scroll-knob-pressed` `scroll-anchor` (at the ends) `scroll-track-horizontal` `scroll-thumb-horizontal` |

A name that nobody uses does nothing.
