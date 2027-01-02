# Windows

The compositor knows nothing about windows of apps. This daemon claims `app-window`, draws
the frame, and decides where a window is. The app puts its content into it like into any
other object:

```
+app-window notes title="Notes" width=420 height=260 {
  +view body class="w-full h-full bg-zinc-900"
}
```

[`examples/windows/notes.py`](../../examples/windows/notes.py) is a complete app.

| Prop                        | Meaning                                                    |
|-----------------------------|------------------------------------------------------------|
| `title`                     |                                                            |
| `path`                      | The file that it shows. [Its icon](#files-in-titles) is next to the title |
| `from`                      | `x y width height` on the screen, which it [comes out of](#where-windows-come-from), and goes back into when it is closed. If it is empty, the window fades |
| `width`, `height`           | Size of the content, without the frame                     |
| `min-width`, `min-height`, `max-width`, `max-height` | Limits for resizing               |
| `fixed`                     | It can't be resized                                        |
| `fit-height`                | With `fixed`, or for a sheet: it is [as high as its content](#windows-as-high-as-their-content) |
| `app-id`                    | The name of the app, as in `org.gnome.Calculator`          |
| `unlisted`                  | A flag: docks don't show it, as it belongs to the desktop itself |
| `over`                      | A flag, only for alerts: a question of the desktop itself, which is `unlisted`, and which windows of apps don't cover. The menu bar stays that of the app |
| `tool`                      | A flag: it has tools for its `parent`, such as a palette. It has a small title bar with only a button to close it, and isn't in the overview, the dock, or the list when people switch windows. Our own apps use a [`floating-panel`](#floating-panels) for that. It counts when the window opens |
| `attention`                 | A flag: the app wants someone to look at the window. Docks show that until someone does. To do it again, take it away first |
| `icon`                      | An image, for apps that aren't [installed](../apps/APPS.md) |
| `parent`                    | The window that a dialog is about. It stays above that     |
| `heading`                   | The content begins with the title. If it has a title bar, that has the name of the app instead |
| `modal`                     | The parent waits for it, so it gets the focus in its place |
| `sheet`                     | With a `parent`: it is a [sheet](#sheets)                  |
| `decorations=overlay`       | There is no title bar, unless a [theme](#themes) wants one. [Our buttons](#our-buttons-on-your-content) are on top of the content |
| `bar-height`                | With that: how high the part with the buttons is. 36 without it. With `toolbar`, `toolbar-md` or `toolbar-sm`, it is as high as the theme wants (52, 48 and 44 without one), as is `h-safe-top-or-toolbar` and so on in classes |
| `menus=bar` or `button`     | What fits better if the theme leaves it open, see [Menus in windows](#menus-in-windows). Most need nothing: `bar` is for apps whose menus have what one always needs |
| `decorations=none`          | The app draws the frame itself                             |
| `picture`                   | A flag: a program draws the content by itself, in a [buffer](../../system/compositor/BUFFERS.md), so it can't be laid out again [on the way](#how-windows-move) to another size. `byo-wayland` says that |
| `controls`                  | With that: a place in it for our buttons, as `"x y width height"` |
| `buttons`                   | Which there are, if not all of `"close,minimize,maximize"` |
| `zoom=fill`                 | Its content is as large as it can be, such as a map or a terminal, so [Zoom](#zoom) fills the screen |
| `shape`                     | With `decorations=none`: `rect` if it fills its whole size, or `alpha` if it has the shape of what is drawn. It gets a shadow and an outline like that. Without it, the app draws its own |
| `keep-size`                 | Flag: its size is that of what is in it, such as the field of a game, so [themes](#sizes-in-themes) don't change it |
| `status-bar=light` or `dark` | On a [phone](#on-a-phone): the color of what is in the status bar, if it isn't right for what the app has below it. It is passed on in `window-info` |
| `orientation=landscape` or `portrait` | On a [phone](#on-a-phone): how the screen should be turned while one sees this window, such as for a video. See [Orientation](../../system/compositor/SCREENS.md#orientation) |
| `closable=false`            | A dialog that can't be closed right now, as something would be lost. On a phone, dragging it down only makes it give way a bit |
| `detents="medium large"`    | On a phone, a sheet opens at half the height of the screen, and can be dragged to the full one |
| `x`, `y`                    | Where the content should be. Otherwise the daemon finds a place |

## Sizes

Only the app changes the size of a window. When someone drags its edge, the daemon says how
large it should be, and the app answers by drawing that and setting `width` and `height` in
the same batch. So the frame never has another size than what is in it.

```
!configure 3 notes max-width=1280 max-height=684 width=500 height=300 x=120 y=136 radius=12 mode=floating active resizing
@app-window notes width=500 height=300 …
```

- Without `width` and `height`, the size is up to the app.
- `direction` is `rtl` or `vertical` if the interface is laid out for such a language, as `appearance` says. It comes again if that changes.
- `max-width` and `max-height` are how large it can be to fit on the screen. A new window
  that is larger is asked to be smaller.
- `x` and `y` are where its content is on the screen.
- `radius` is that of the corners at the bottom, which the app has to round, or of all of them with
  `decorations=overlay`. `rounded-b-concentric` or `rounded-concentric` does that by itself.
- `mode` is `floating`, `maximized`, `fullscreen`, `left` or `right`.
- `active`, `resizing` and `minimized` are flags.
- `device=phone` and the flag `sheet` are only there on a [phone](#on-a-phone).

### Windows as high as their content

How high the content is depends on the theme, the size of texts and the language, so apps shouldn't guess it for sheets and other
windows that are `fixed`. With the flag `fit-height`, the window is as high as all that is in it, up to `max-height`, also after that
or the content has changed:

```
+app-window ask parent=w sheet modal fixed fit-height width=360 height=140 {
  +view ask-body class="w-full h-full flex-col gap-3 p-dialog" {
    +dialog ask-dialog title="Export" actions="confirm=Done" { … ::confirm { … } }
  }
}
```

- Something in it has to scroll, such as all but the title and the buttons, as in a [`dialog`](../controls/DIALOGS.md). That is what doesn't fit on a low screen, and without it,
  nobody knows how high the content is, so `height` counts, or the last height that was known.
- What fills the space that there is, with `h-full` or `flex-1`, only counts as high as what is in it. Give a list or a picture that should
  be larger a height of its own, such as `min-h-[200px]`.
- The `scroll-view` has the flag `fits`, so that a bar doesn't come for a moment when there is more in it. In Rust, use `byo_kit::page::Sheet`.
- `height` is only for when nothing says how high it should be, and can be left out. Once the height is known, whatever the app says is ignored. The width is always
  up to the app.
- `!configure` says the size, as always, but the app doesn't have to answer.
- A new window can't be seen until its height is known, for 250 ms at most, and then opens as always. Until then, its content is laid out as
  high as it could get, so that no scroll bars are there for a moment. `!configure` doesn't say so. Later, they [grow or shrink](#sheets) as if the app had changed `height`.
- People choose the size of windows without `fixed`, so the flag does nothing for them. The exception are sheets, whatever the theme makes of
  them. Those can't be resized then.

The content view asks the compositor for [`!fit`](../../system/compositor/INPUT.md), and `fitted.rs` does the rest.

## Sheets

A dialog that is about one window only can be a sheet of it, with the flag `sheet`. It slides out from below the title bar or
toolbar of its `parent`, moves with that, and slides back when it is destroyed. It has no title bar and no buttons, so there should be one in it to close it,
and Escape should do that, too.

```
+app-window ask parent=w sheet modal width=360 height=140 {
  +view ask-body class="w-full h-full flex-col gap-3 p-4 bg-surface rounded-concentric overflow-clip" { … }
}
```

- With `modal`, nothing else in the window can be used. Without it, everything can, such as the toolbar while that is
  changed.
- It only gets narrower on the way out, like a page through a slot, if it is wider than its window (`emerge-flat` in
  [`LAYERS.md`](../../system/compositor/LAYERS.md)). Otherwise it keeps its width.
- It can't be moved, maximized or minimized by itself. That is done to its window instead.
- `max-height` in `!configure` is how much space there is below the bar. A sheet that is higher is asked to be smaller, and
  cut off there until it is.
- `title` is still what screen readers and so on know it as.
- If its parent isn't there, it is an ordinary window.

To change its size, such as for each step of an assistant, patch `width` and `height` in the same batch as what is in it:

```
@app-window ask height=320 { … }
```

With [`fit-height`](#windows-as-high-as-their-content), changing what is in it is enough.

The frame goes from the old size to the new one within 200 ms, and stays in the middle below the bar. What is in it has its
final size at once, and is uncovered or covered from the bottom, so nothing is laid out again on the way, or stretched. The app
doesn't have to do anything for that, and shouldn't change the size in steps. It can change it again before that is over, or
while the sheet still slides out. No `!configure` comes back for it, unless the new size is too large. While the frame is larger
than what is in it, the rest is `bg-surface`. People who want less motion see the new size at once.

It is the same for other windows that are `fixed`, except for those with `decorations=none`. Their top left corner stays where it
is, as long as they fit on the screen. Windows that people can resize always have the size that they get at once. See
`growth.rs`.

File dialogs with a `parent` are sheets, and so are modal dialogs of apps for Wayland and X11. If those have a title bar of
their own, that is a part of it, with a button to close it. Those with ours have to do without, so they have to be
closed with their own buttons or a key.

### In themes without sheets

`sheet-look` in the `appearance` object says what these dialogs are. Apps don't have to know about it, and keep the flag `sheet`:

- `sheet`, or nothing: as described above.
- `window`: an ordinary window with a title bar, which has the `title`, or the name of the app, and a button that sends `!close`. So
  apps have to take that like Cancel. It opens in the middle of its parent, and can be moved without it. People can also resize it if it has
  `min-width` and `min-height`, and isn't `fixed`. If someone presses the parent while it waits, the title bar flashes. If the app draws its frame
  itself (`decorations=none`), it still does.
- `box`: a frame without a title bar (the skin `window-frame-box`), in the middle of the screen and a bit above that. It can't be moved or resized.
  If it is larger than the screen, it is asked to be smaller, and scrolls until then, or always if it is `fixed`. One that isn't `modal` is a
  `window` instead, as people need what is behind it, such as when they change a toolbar. The skin `window-scrim` can make the window that waits darker.

All of them stay in front of their parent and belong to it: they are minimized with it, and aren't shown on their own in the overview. If the theme changes
while one is open, only its frame does. What is in it should be fine with all four corners, such as with `rounded-concentric`.

## The menu Window

Every app has it, from [`byo-menus`](../menus/MENUS.md): Minimize, Zoom (as large as its content, and back, see [Zoom](#zoom)), Fill, Center, halves,
quarters and thirds, Return to Previous Size, Full Screen, other spaces, Close, tabs, Bring All to Front, and a list of its windows. Those that are
minimized or in another space are in the list, too, and say so. `.activate` brings them back, or goes there. It is made of the objects
and [messages](#messages) on this page, so nothing here is only for that menu. Apps can
[add to it](../DESKTOP.md#edit-and-window).

## Our buttons on your content

Usually, there is a title bar above the content. That is right for apps that know nothing about
any of this, such as those for X11. With `decorations=overlay`, the content fills the whole
window, and our buttons are on top of it, so that they can be in the toolbar of the app:

```
+app-window files title="Files" width=800 height=500 decorations=overlay bar-height=toolbar-sm {
  +view body class="w-full h-full flex-col rounded-concentric overflow-clip bg-surface" {
    +view bar class="w-full h-safe-top-or-toolbar-sm px-safe-top-or-2 shrink-0"
    +view rest class="w-full flex-1 pb-safe"
  }
}
```

- How much they cover is the [safe area](../../system/compositor/SAFE_AREAS.md) of what is in the
  window. For apps that draw by themselves, it is in `!configure`, as `safe-area` and `safe-corners`.
  It changes with the mode, the settings and when someone starts to use touch, so don't count on
  any numbers.
- What the app does nothing with at the height of the buttons is for the window: it can be dragged
  there, and a double click makes it larger. Buttons of the app work as always. A `text-field` with
  `variant=bubble` lets it be dragged as well, until it has the focus.
- `title` is still there for docks and so on.

The buttons are three dots, until the pointer is there, or a finger touches them. Then they
become ×, ▽ and ○ on a tray, which is a [bubble](../../system/compositor/RELIEF.md#bubbles). The triangle points to the dock. The circle is the
same whatever [the button does](#the-button-for-the-size), and has a dot in it while someone holds ⌥ (Alt), as it does the opposite then.

In the full screen, there is a [bar at the bottom for fingers](#for-fingers). Usually it is only there
once someone has used touch.

`byo-settings write windows buttons right` puts the buttons on the other side, and `handle` is `auto`,
`always` or `never`, for the bar.

The button for the size has a menu with the full screen, halves and other desktops. It opens with the
second button of the pointer, by holding the first one, or by pointing at it for a second. The buttons stay
as they are while it is open. The title bar has the same menu, as does the strip with our buttons, if the
content does nothing with that click. Only there, it also has what the buttons do: minimize and close, and maximize
if that is what the button does.

## Themes

What frames look like is in classes such as `skin-titlebar`, which a theme can change (see
[`THEME.md`](../../system/compositor/THEME.md)). What there is, and where, is in these props of the `appearance` object. Without
them, everything is as described above:

| | |
|---|---|
| `titlebars=always` | Windows with `decorations=overlay` also have a title bar, above their content. Nothing is on top of that then, so its safe area is 0, and its toolbar is an ordinary row, which doesn't move the window |
| `window-buttons=left`, `right`, `split`, `menu` or `menu-only` | Where the buttons are. With `menu`, the only one on the left opens the menu of the window, and two presses close the window. `menu-only` has none on the right. Dialogs with a title bar have a cross there, as they have no menu. With `split`, the one that closes the window is on the left, and the others on the right. `split-minimize` only has one that minimizes on the left, and one that closes on the right, and `split-zoom` one that closes on the left, and one that maximizes on the right. A double click on the title bar does what has no button then: it maximizes with `split-minimize`, and minimizes with `split-zoom`. It counts instead of the setting `buttons`. What someone has chosen in the settings counts more than what the theme says |
| `titlebar-shape=bar`, `wide`, `tab` or `bubble` | Unless the signs are `dots` or `flat`. A `wide` one also covers the frame at its sides and above it. A `tab` is only as wide as the title and the buttons, stands on the frame, and can be moved along the window by dragging it with Shift. What is next to it belongs to what is behind the window. With `bubble`, the title is in something that is higher than the title bar by `titlebar-raise` (up to 10) |
| `menu-bar=window`, `menu-bar-style=button` or `auto`, `menu-bar-height` | [Menus in windows](#menus-in-windows), in a row of 18 to 40 pixels |
| `window-title=center` or `left` | With `left`, the icon of the app is before the title, except with `window-signs=boxes` |
| `window-signs=dots`, `squares`, `flat`, `boxes`, `arrows`, `blocks`, `wedges`, `strip` or `beads` | `beads` are round, usually on the left, and show their signs while the pointer is over any of them. `squares` are buttons with a line, a window and a cross, usually on the right. `boxes` have space between them, usually at both sides, with lines next to the title. `arrows` and `blocks` touch the ends of the title bar, with triangles down and up, or a small and a large block, usually with `window-buttons=menu`. `wedges` are `squares` with a triangle and a bar for the full size. A `strip` hangs from the upper edge of the frame, and its buttons share the lines between them. All of these always show what they do. With `boxes`, the frame moves the window, too, and only its corners resize it. `flat` signs are at most 12 pixels large, whatever the size of the button is, and have nothing around them by themselves. They are the only ones besides `dots` where windows have round corners and a shadow instead of a frame. After a title at the left, there is a sign that opens the menu of the window |
| `titlebar-height` | In pixels, from 16 (28 with dots) to 48. It is higher if larger text needs that |
| `sheet-look=sheet`, `window` or `box` | What [sheets](#in-themes-without-sheets) are |
| `sheet-backdrop=recede` or `still` | Whether a page gets smaller behind a sheet on a phone |
| `window-animation=zoom`, `fade`, `glass`, `outlines`, `minimize-outlines`, `title` or `none` | How windows come and go, see [As themes want it](#as-themes-want-it). It is `zoom` if nothing says anything |
| `window-drag=live`, `outline` or `frame` | What follows the pointer while someone [moves or resizes](#moving-and-resizing) a window |
| `window-zoom=full`, `fill` or `fit` | What the [button for the size](#the-button-for-the-size) does, and two clicks on the title. It is `full` if nothing says anything |
| `window-frame-corners=plain`, `notches` or `arms` | Marks at the corners of the frame, where it can be resized to both sides: lines across it, or two bars. They are only there to be seen |
| `window-button-width`, `window-button-height`, `window-close-width` | Of squares and boxes, from 11 to 48 wide, 11 to 32 high, and lower than the title bar. The one that closes can be wider than the others, up to 64. The signs in them are drawn for that size. One can hit a button up to 6 pixels next to it, and the space between two belongs to both |
| `toolbar-size`, `toolbar-md-size`, `toolbar-sm-size` | How high toolbars are, for windows that say so in `bar-height` |
| `window-frame-width`, `window-frame-top`, `window-frame-bottom` | How wide the frame around windows is, and how high above the title bar and below the window, from 1 to 40 |
| `window-labels=frame` | The frame says below the window which app it is, whether it is active, and how large it is, if there is enough space |
| `window-words=none`, `usual` or `stern` | Words on the buttons instead of signs: Minimize, Maximize and Close, or Terminate if it is `stern`. They are in the language of the person |
| `window-box-width` | The same for dialogs without a title bar, if it is something else |

Sizes that are too small or too large get the closest one that works.

If [everything gets larger](../../system/compositor/SCALE.md), windows that are too large for the screen then get smaller. If only the
screen gets smaller, they keep their size.

With `squares` or `boxes`, title bars are 26 pixels high instead of 36, corners aren't round, and there is a frame 4 pixels wide around
windows, instead of a shadow and lines (`skin-window-frame`). It takes nothing from the size of the window, and isn't there if
the window fills something.

All of this can change while windows are open. Their content stays where it is, and the title bar is added above it. If there is no space
for that at the top of the screen, the content moves down, and only gets smaller if it is too large for the screen then. Those that fill
the screen or a part of it get another size with `!configure`. Windows with `decorations=none` or in the full screen don't get a title bar.

A theme can hide the buttons of windows that aren't active, with `window-button-inactive` and `window-sign-inactive`. These don't count
while someone points at any of the buttons, and a finger that touches hidden boxes only shows them first.

`byo-settings write appearance titlebars always` works without a theme, too. These title bars look like those of windows without
`decorations`, with dots. The corners of the content are only round at the bottom then, which `rounded-concentric` does by itself.

The setting `buttons` still counts if a theme says nothing about buttons and signs.

| Skins | For |
|---|---|
| `window`, `window-active`, `sheet` | the whole window |
| `window-frame`, `window-frame-active`, `window-frame-box` | the frame around it, and what is different about it for a [dialog in a box](#in-themes-without-sheets) |
| `window-label`, `window-label-active` | what the frame says with `window-labels=frame` |
| `window-button-word`, `window-button-word-inactive`, `window-button-close-word` | the words on the buttons with `window-words` |
| `second-title` | the title in the [second language](../localization/LOCALIZATION.md#labels-in-two-languages), after the other one |
| `titlebar`, `titlebar-text`, `titlebar-lines`, each also with `-active` | the title bar |
| `titlebar-menu`, `titlebar-menu-sign`, `titlebar-menu-sign-active` | the sign after the title with `window-signs=flat` |
| `titlebar-wide`, `titlebar-wide-sides`, `titlebar-wide-bar`, each also with `-active` | what is there instead with `titlebar-shape=wide`: the title bar up to the edge, lines at the sides of the whole window, and what is only between those |
| `titlebar-bubble`, `titlebar-bubble-active` | what the title is in with `titlebar-shape=bubble` |
| `window-menu-bar`, and `menu-bar-item`, `menu-bar-item-active`, `menu-bar-label` | the row of menus in a window |
| `window-frame-filled` | after these, if the window fills the screen or a part of it. Usually, there is nothing then |
| `titlebar-title`, `titlebar-title-active` | around the title, such as something bright behind it |
| `window-button-close`, also with `-inactive`, `-hover` and `-pressed` | what is different about the button that closes, after the ones below |
| `window-button`, also with `-inactive`, `-hover` and `-pressed`; `window-sign`, `window-sign-inactive` | squares and boxes, and the lines in them |
| `window-tray`, `window-dot`, `window-dot-active` | the dots |
| `window-handle`, `window-handle-resting` | the bar at the bottom for fingers |
| `overview`, `overview-space` (`-current`, `-over`), `overview-new-space`, `overview-name` (`-current`), `overview-ring`, `overview-close`, `overview-mini`, `overview-title`, `overview-title-text` | the overview |
| `switcher`, `switcher-item`, `switcher-text`, the last two also with `-active` | the window switcher |
| `snap`, `snap-picker`, `snap-tile` (`-other`, `-chosen`) | what is shown when someone drags a window to an edge |
| `drag-file` | the file that someone drags out of a title bar |

## Sizes in themes

`width` and `height` are for our own sizes of text, buttons, rows and toolbars. If a theme has others, which is in the
[`theme`](../../system/compositor/THEME.md) object, windows get smaller or larger with them, or there would be a lot of empty space. The width is about the size of text, and
the height the mean of `font-size`, `control-size`, `item-size` and `toolbar-size`, from 0.6 to 1.5 times as much. The app hears of it as always, with `!configure`,
and new windows are asked for that size when they open. If the theme changes, windows that are open do so, too, and are as before when it changes back.

- That is only for windows whose size is still up to the app and the theme. As soon as someone drags an edge, or the app wants another size, it stays as it is.
- Those that fill something get the other size when they don't any more.
- Never smaller than `min-width` and `min-height`, nor larger than the screen.
- `fixed` windows, a `picture`, dialogs that belong to a window, and those with `decorations=none` have the size that the app says, and so has one with the flag `keep-size`. That
  is for windows whose content has a size in pixels.

If all of a window was in the area that panels leave, it stays there: when there are more panels or larger ones, or when its title bar gets higher, it is moved, and gets
smaller if nobody has resized it. One that someone has put halfway off the screen stays there. See `density.rs`.

## Menus in windows

With `menu-bar=window` in the `appearance` object, a window has its [menus](../DESKTOP.md#menu-bars) in a row below its title bar. Titles
that don't fit are behind a button at the end. With `menu-bar-style=button`, there is only one button for all of them, in the title bar
or next to our buttons. The content gets less space at the top for that, never more to do: apps don't know about it.

With `menu-bar-style=auto`, it depends on the window. If it has a toolbar of its own (`decorations=overlay`), that is at the top, without a title
bar, with a button for the menus. Others have a title bar and a row. An app can say `menus=bar` or `menus=button` in its `app-window` for what
fits better. People have the last word: “Menu Bar” is at the end of what the button opens, and in the menu of the row (with the second
button). It is remembered for each app, in the setting `menu-bars`.

The menu with the name of the app isn't one of them, as desktops with menus in windows have none. What is in it is at the end of the others, after a
line: Quit in File (or the first menu, if there is no File), Settings in Edit, About in Help, and what hides or shows windows in Window. Everything else is in a menu “Tools”, which
is only there for that. A menu that is missing is made if it is needed. Behind a button, all of these are at the end of the menu with the titles. What the app has
in its own menus already, such as “Exit”, isn't there twice. Apps don't have to know about this: the items are found by their names in `byo-menus`, by `standard`, and by
their keys (`Ctrl+,` and `Ctrl+Q`), and still belong to whoever made them. See `appmenu.rs`.

`.show-menu notes-app:notes seat=compositor:seat` opens the first menu of a window, such as after a key. The panel sends it.

## Files in titles

The icon of the `path` stands for the file. It can be dragged to a folder or another app, once it was pressed for
a moment. Whoever moves it at once moves the window. The second button on it or on the title, or a click with ⌘, opens
a menu with the folders that the file is in, which open in Files.

Apps with `decorations=overlay` have the same in their toolbar, with a `document-title`:

```
+toolbar-item title label="Title" min-width=90 flexible always {
  +document-title doc window=w path="/home/ana/a.png" note="3 of 12"
}
```

| Prop | |
|---|---|
| `path` | The file or folder. Without one, there is only text |
| `title` | Usually, it is the name of the file |
| `note` | Small, below the title |
| `edited` | There are changes that aren't saved, which the note says then |
| `on-dark` | It is on a picture, so it is white |
| `window` | The window whose toolbar it is in. While that has a [title bar](#themes), it is hidden, and its icon, title and note are there instead |
| `class` | |

In Rust, `byo_kit::titles::item("w", path, title, note)` is this item, or space if there is neither a file nor a title.

What it does nothing with, such as moving the window, is for whatever it is in. See `proxy.rs`.

## Windows of other computers

An app that [`byo-remote`](../remote/REMOTE.md) shows has a badge with the name of its computer at the right of the title bar. If
there are only our buttons on its content, the badge is next to them, and `safe-corners` has space for it. It depends on
the name of the process and on the `remote-app` object that `byo-remote` has for it, so an app can neither hide it nor have another name in it. It is
only gone in the full screen. If the connection is lost, the content is covered by what one can do then: Reconnect, Open Again or Close.

## Other events

- `!close`: someone wants to close it. The app destroys the window, or asks first.
- `!activate`: it came to the front, or is new. The app gives the focus to something in it,
  with `.focus`, for the `seat` if there is one.

## Messages

Anyone can send these to a window: `.move`, `.resize edges=bottom-right`, `.maximize`,
`.unmaximize`, `.toggle-maximize`, `.zoom`, `.tile to=left-third`, `.fullscreen`, `.unfullscreen`, `.minimize`, `.activate`
and `.close`.

`.tile` lets a window fill a part of the screen: `left`, `right`, `top`, `bottom`, `top-left`,
`top-right`, `bottom-left`, `bottom-right`, `left-third`, `center-third`, `right-third`,
`left-two-thirds`, `right-two-thirds` or `center`. That is its `mode` then. People get there with
[keys](#keys), with the menu Window, or by dragging it to an edge or a corner of the screen, which
shows what it will fill. Close to the middle of the top edge, there is a picker with layouts to drop
it on.

`.switch-next`, `.switch-previous`, `.switch-done` and `.switch-cancel` to `windows:manager` are the window switcher for those without a key to hold, such as
[controllers](../controllers/CONTROLLERS.md#without-a-game).

`.move` and `.resize` follow the pointer until its button is released, so they are for apps
that draw their own title bar: send them when it is pressed.

### Moving and resizing

- An edge that gets to that of another window, the dock, the menu bar or the screen stays there for the next 5 pixels
  that the pointer moves. So does one that gets in line with a window next to it. Not if the pointer is fast, or while ⌘
  (Super) is held.
- With ⌥ (Alt), both sides of a window move, so its middle stays where it is. With ⇧, its content keeps its
  proportions. Both count from the next movement of the pointer on.
- A window that fills the screen or a part of it gets its old size below the pointer if it is dragged away.
- A window that waits for a sheet or another dialog can still be moved and resized. Its sheets go along.
- With `window-drag=outline` or `frame` in the `appearance` object, as many desktops of the nineties did it, only an outline follows the
  pointer, as thin as can be or as wide as the frame of windows. The window gets there when the button is released, and the app only hears of
  the last size. So nothing else has to be drawn on the way, which helps on slow computers, mostly with
  [`--software=direct`](../../system/compositor/SOFTWARE.md). A window that filled the screen gets its old size below the pointer as
  always, and follows it until the button is released. Windows follow the pointer if nothing says anything (`live`). See `outlines.rs`.

## Samples

A `window-sample` only looks like a window, such as in Settings, which show what a theme does. It is in the views of whoever
makes it, has the frame that windows have now, and nobody can use it. What is in it is below its title bar.

```
+window-sample one width=520 height=340 title=Documents app-id=byo-explorer menus="File\nEdit" active { +view … }
```

| Prop | Meaning |
|---|---|
| `width`, `height` | its size with the frame |
| `left`, `top` | where it is in what is around it. Otherwise, it takes part in the layout |
| `title`, `app-id`, `accent`, `decorations` | as for an `app-window` |
| `active` | whether it looks like the active one |
| `menus` | the titles of its menus, one in each line. They are only there if windows have menus |
| `window-buttons`, `menu-bar`, `menu-bar-style` | what it has instead of what `appearance` says |

## Floating panels

A `floating-panel` is a small one next to something, such as what a word means, or how to write a sentence differently. It has a
title bar like small windows of the theme, and people can move it by that or by its background. It isn't a window: no dock and no
switcher shows it, it isn't in the overview, and the window below it stays the active one.

```
+floating-panel meaning title=Dictionary width=380 max-height=340 anchor="412 300 1 20" transient {
  +view meaning-content class="w-full min-h-0 flex-auto flex-col" focusable events="keydown capture" { … }
}
```

| Prop | Meaning |
|---|---|
| `title` | what the title bar says |
| `width`, `height` | the size of the content. Without `height`, the content decides how high it is |
| `max-height` | how high it can be then. If there is less space, the content gets less, so a `scroll-view` in it needs `min-h-0 shrink` |
| `anchor` | what it is next to on the screen: left, top, width and height. It is below that, or above it if there is more space, and never covers it |
| `at`, `index` | an object that it is next to instead, and maybe a character in that. The daemon asks for that with `?measure`, once |
| `place` | where it is without these: `middle`, `top`, `bottom` or `top-right` of the screen |
| `transient` | a press next to it closes it, until someone has moved it |
| `parent` | a window that it is in front of, instead of all of them |

| Event | Meaning |
|---|---|
| `!close` | someone has pressed the button that closes it, Escape, or something next to it. It only goes away if you remove it |
| `!moved` | someone has moved it. It stays there from now on, whatever `anchor` says, so don't close it any more because something else has the focus |

- It is `focus-over`: if something in it gets the focus, the app below doesn't notice, and has it again once the panel is gone.
- What handles `!pointerdown` in it doesn't move it. For the rest, answer `handled=false`, or don't ask for it.
- One without `anchor` and `at` is where people have put it before if it is opened again with the same ID.
- On a phone, it comes from below, is as wide as the screen, and can be pulled down.
- The panels of apps (clients `app-…` and `attached-…`) are only in front of windows of the same app, and hidden with them, so they can't
  cover others. `parent` has to be one of those then. Without one, it is the last one that was used.

In Rust, `byo_kit::floating` writes these props. Look at `services/dictionary/src/panel.rs` for an example. It is drawn in `panels.rs`.

## Panels

A bar or dock that windows shouldn't cover makes an object that says how much space it
takes at the edges of the screen. Maximized windows stay out of it. Those that are
`fullscreen` cover the panels, which should have an `order` from 500000 to 599999.

```
+reserve dock bottom=64 dock
```

On a [phone](#on-a-phone), what covers something at the edges doesn't make windows smaller. The status bar has the flag `safe`, and a
keyboard on the screen the flag `keyboard`:

```
+reserve space top=44 safe
+reserve space bottom=273 keyboard
```

A keyboard that is always there makes the [screen](../../system/compositor/SCREENS.md#a-part-that-is-taken-away) lower instead. Windows that no
longer fit move up and get lower, and are as before once it is gone, unless someone has moved or resized them meanwhile.

What is above a keyboard moves as fast as that when it comes, leaves or has another height (`FIRM` of `byo_kit::motion`). While a finger
pulls it down, it says `pulled` and how high it still is, and all is right above it at once.

The flag `dock` is for the one that minimized windows go to. If it doesn't take any space, as it is
hidden, `side` says where it is: `left`, `top`, `right` or `bottom`. With the flag `always`, windows
don't cover the panel in the full screen either.

The flag `covers-desktop` says that whoever has the `reserve` shows something else on the desktop than files, as our launcher does with
[pinned apps](../../apps/launcher/ALL-APPS.md#on-the-desktop). `byo-desktop` has none then.

A panel at the top that comes to the front of a window in the full screen, as the pointer is at that edge, says
how high it is with `over=32` for as long as it is there. The window then has a title bar right below it, with its buttons,
on top of its content, which stays where it is. One with `decorations=overlay` has its toolbar there already, so nothing is drawn on top of
that, unless the theme wants title bars for all: all that is in it is moved down by that height, without another layout, and the buttons are at the start of
the toolbar for that long. `safe-area` and `safe-corners` say so, bit by bit, and `!configure` once, without a size (`pushed.rs`). If no panel does that, such as with a taskbar, the title bar comes by itself, at the
upper edge, when the pointer stays there for a moment (`fullbar.rs`). While someone uses it, the [`window-manager`](#all-windows-at-once) has
the flag `title-bar-used`, so the panel should stay. That is also so while the pointer is at such a toolbar.

A dock can say where exactly each window goes, in pixels of the screen:

```
+dock-place place-3 window=notes-app:notes x=412 y=722 width=80 height=50 shows
```

With `shows`, the window doesn't fade there. It is drawn that small for as long as it is minimized, so
one still sees what happens in it. It has an `order` from 651000 to 652000, so what the dock draws over
it, or whatever should get clicks there, needs a higher one.

If the place of such a window changes, it is at the new one at once, as when the dock gets to another edge. With `takes=300`,
it takes 300 ms to get there, and slows down (`ease-out`), such as if the dock does the same to make space for another window.

With `draws`, nobody sees it there, but it goes on being drawn, for whoever
[shows it elsewhere](../../system/compositor/LAYERS.md#pictures-of-views). Our dock does that while its previews are open.

Where ours are is a setting. In the domain `dock`, `position` is `bottom`, `left` or `right`, `style` can make it
a [taskbar](../../apps/launcher/TASKBAR.md), `autohide` hides the dock until the pointer is at that edge, and with `minimize-into-app`, windows that are minimized
are only in the icon of their app. In the domain `panel`, `hide` is `never`, `fullscreen` or `always`: when
the menu bar is only there if the pointer is at the top. Both can be reached like that in the full screen.
The keys for the menu bar (⌘F10 and ⌃F2) show it, too.

What has to be in front of everything, such as the candidates of an input method, should have
an `order` of more than 1000000.

There is a `window-info` for each window, for docks, task switchers and so on. An `app-window`
can't be observed, as this daemon draws something else in its place.

```
+window-info notes-app_-notes-info window=notes-app:notes title="Notes" app-id=org.notes
  mode=floating order=1010 active
```

`parent` is there for dialogs, `minimized` is a flag, `only-people` is one for those in which programs can’t press anything, and those with a higher `order` are in
front of others. `view` is the ID of the view that it is drawn in, which is one of this daemon.
`attention` is there until someone looks at a window whose app wants that. If the app isn't a program of the
orchestrator, such as those of Wayland, the window says its process as `pid`. It can have an `icon` too, such as `$img(3)`, which docks show if
nobody knows the app. The [messages](#messages) go to the `window`: `.activate notes-app:notes`.

`screen` is the object of the screen that it is on, and `device` what that is, unless it is a desktop. Exactly one window of each screen has the flag `front`: the
topmost one there, or none, if there are none or the home screen of a phone is shown. It is the window itself, even if a dialog of it is on top. Only one window of
all is `active`.

## Spaces

A space has its own windows. There is at least one desktop, and people can add more. A window that
gets `fullscreen` has a space for itself and its dialogs, next to the desktop that it is from, until
it leaves the full screen. If a window is activated that is somewhere else, its space is shown.
There is an object for each, for whoever wants to show them:

```
+space windows:space-2 number=2 name="Desktop 2" order=1 current
```

`window` is the one that has it for itself. Send `.activate` to go to one. The `space` of a
`window-info` is the `number`, and `.to-space notes-app:notes to=2` puts a window there, or `to=next`,
`previous` or `new`.

The overview shows all windows of a space next to each other, with the spaces above them. One picks
a window, or drags it to another space. Those that are minimized are below the others. Arrow keys
and Tab choose, and Enter picks. Scrolling to the side goes to the space there.

## Several screens

Each [`screen`](../../system/compositor/SCREENS.md) has spaces of its own, and shows one of them. A window belongs to the screen that its
space is on, which is the one that the pointer drags it to. It fills, or has as its full screen, only that one, and what panels
[reserve](#panels) counts for the one in their `screen`, or for the main one without that.

New windows open on the screen that someone uses: the one with the active window, or where something was pressed last. If an app says `x` and `y`, they are
in the plane of all screens. `space` and `window-info` have a `screen`. If there are several, so has the
`window-manager`, for the one that someone uses. The flag `shown` is on all spaces that a screen shows, but `current` only on one.

`.to-screen notes-app:notes to=compositor:dp-1` moves a window to a screen, or `to=next` or `previous`, as do the menu Window, the menu of the title bar and
⌃⌥⌘← and → (Ctrl+Alt+Super+left and right). It stays maximized if it was.

If a screen vanishes, what one saw on it goes to the main one, and its other spaces are next to those there. All of that goes back if
the screen is there again, but for windows that someone has moved since then. See [`screens.rs`](src/screens.rs).

The overview is on the screen that someone uses, and corners of the screen are those of the main one. Spaces fade instead of moving to the side,
as there may be another screen.

With `spaces=together` in the domain `windows` (`separate` by default), all screens change space at the same time: the first desktops of all of them are one set, and so are the
second ones, and so on. All screens have as many desktops then, and show those of the same set. `.next-space`, swipes and the overview are still those of the screen that someone
uses, and the others follow. Windows stay on their screen, also with `.to-space`. A window that gets the full screen has a space on its own screen only, next to its desktop, and
the other ones go on showing theirs. One sees it again whenever one goes to that set. Adding or removing a desktop does that on all screens, and if a screen vanishes, its windows
are in the same set on the main one.

### Handing over

A [phone](#on-a-phone) can have a monitor, and a computer a small screen that is used as a phone. Each `screen` says what it is with `device`, and windows are what fits the one that they
are on. See [`DEVICES.md`](../DEVICES.md) and [`devices.rs`](src/devices.rs). All that is about several desktops, such as spaces that change together, snapping, the overview, and `next` and `previous`,
ignores phones and what is on them. Nothing can be dragged from one device to another, as windows work so differently there.

Instead, `.to-screen notes-app:notes to=compositor:dp-1` hands a window over: it fades out with its sheets, dialogs and panels, and comes up on the other device, with the focus if it
had that. `!configure` comes again, with or without `device=phone`. A window remembers its place, size and `mode` for each device, and gets them back.

New windows open on the screen where someone has asked for them, which `screen` in [`.opens`](#where-windows-come-from) says, and otherwise where the active window of their app is. If a screen goes
away, its windows are on another one, if possible one of the same kind, and go back when it is there again. The same happens if someone changes what a screen is used as.

The window at the front of the other device is where people change apps: as a small card at the edge of the [cards](#on-a-phone) on the phone, and last in what ⌘Tab shows on the
desktop. A small display or phone at its icon says where it is, and choosing it hands it over. Those with `decorations=none` or `unlisted` aren't there.

What is drawn at the top level says its `device` if it isn't that of the main screen, so it is also `desktop` if the main one is a phone.

### Which one is which

`.identify windows:manager` shows a card in the middle of each screen for 3 seconds, with its number and name. The main one is number 1, and the others are ordered by their IDs,
as in Settings > Display, which has a button for it. Screens that nobody at the computer sees have none. See `identify.rs`.

## All windows at once

What people do with all windows can be done by any program, as many of the keys for it belong to
something else, such as the Mac that the desktop runs on. There is one object that takes messages:

```
+window-manager windows:manager overview

.show-windows windows:manager seat=compositor:seat
```

| Message             | What it does                                                         |
|---------------------|----------------------------------------------------------------------|
| `.show-windows`     | Opens the overview, or closes it if it is open                       |
| `.show-app-windows` | The same with the windows of the active app only                     |
| `.show-desktop`     | Moves all windows out of the way, or back to exactly where they were |
| `.next-space`, `.previous-space` | Goes to the space there                                 |
| `.new-space`        | Adds a desktop, and goes there                                       |
| `.go-home`          | On a [phone](#on-a-phone): the window goes back into its icon         |
| `.identify`         | Shows the number and name of [each screen](#which-one-is-which) on it |
| `.deactivate`       | Has no window be the active one, as someone uses the desktop. `byo-desktop` sends it |

The flags `overview` and `desktop-shown` say what is shown now, and `title-bar-used` that someone uses the
title bar of a window [in the full screen](#panels). `desktop-used` says that no window is active because someone uses the desktop. The active window stays active while
the desktop is shown. As soon as another one is used, all of them are back. On a phone, `home` says that one sees the home screen, and `cards`
that one sees the cards. `overview` is there with the cards as well, but next to a desktop, it is only about that one.

If there are a phone and a desktop, these messages are about the one that someone uses, or that of `screen=<id>`.

`byo-panel` has a menu for this, and `byo-launcher` the menu of the dock and two
[entries](../apps/APPS.md#entries-that-send-a-message) among the apps, which can be kept in the dock.

Corners of the screen can do it, too. `corner-top-left`, `corner-top-right`, `corner-bottom-left` and
`corner-bottom-right` in the domain `windows` are `none`, `windows`, `app-windows` or `desktop`. With `screensaver` or `display-off`, they start
a [screen saver](../screensaver/SCREENSAVER.md) or turn the display off.

## How windows move

`left`, `top` and the size are where a window is. What is seen in the overview, in the dock or while the space
changes is only `translate-x`, `translate-y`, `scale-x` and `scale-y`, so nothing has to be laid
out again (see `views.rs`). They are springs of the compositor, which go on from where they are if
there is a new target. People who want less motion see everything jump.

If a window gets another size at once, such as when it is maximized, it stays what it was until the
app has drawn that size, but at most for 250 ms. Then its edges move to where they belong, with springs, and
what is in it is laid out again for every step. The app gets only one `!configure`, with the size at the end. If there
is another size before that is over, the edges go on from where they are. Windows with the flag `picture` can't
do that: the new picture starts as large as the old one was, stretched, and grows. See `morph.rs`.

What is behind the windows in the overview gets out of focus and darker, bit by bit, and back the same way.

### Where windows come from

A window that someone opens from an icon grows out of that. Whoever has the icon asks where it is with
`?measure`, or knows it from [what was pressed](#what-was-pressed), and says so with `from="x y width height"` in `?open` or `?launch`.
`byo-apps` tells this daemon, and gives the app only a [token](#tokens) for it:

```
.opens windows:manager app=apps:org_byo_Viewer paths="/home/ana/a.png" from="100 200 64 64" token=9f2c51d07be3a846
!open 3 main paths="/home/ana/a.png" token=9f2c51d07be3a846
+app-window w title="a.png" path="/home/ana/a.png" token=9f2c51d07be3a846
```

For apps that don't pass it on, it can only be guessed which window is meant: the next one with one of these as `path`, or of that app without any `path`, comes from there. If an app is started without files, there are no
`paths`, and its next window is meant, whatever it shows. So all that apps
have to do is to say the `path` of their windows at once. After 2 seconds, windows appear as always, as `window-animation` says.
With `client=notes-app` instead of `app`, it is the next window of that program. That is how a [tab](../controls/TABS.md#dragging-tabs) that was
dragged out of a window becomes one.

`screen=<id>` says where it should open if there are [a phone and a desktop](#handing-over), with or without `from`. That has nothing to do with the 2 seconds: it counts for the next window without a `parent`
that the app shows, however long that takes. It is forgotten if the app ends, the screen goes away, someone opens something else in that app, or the app is asked to show a window that it
already has.

A window with a `from` of its own also goes back there. As the icon may be somewhere else by then, patch it before you
destroy the window, in a batch of its own. That is how `byo-files` looks into files. See `origin.rs`.

#### Tokens

A token stands for one thing that someone has opened. It is random, 16 hexadecimal digits, so nobody can guess one.

- Whoever sends `.opens` makes it: `byo-apps` for all that is launched or opened, `byo-controls` for tabs, and `byo-panel` for notifications,
  tasks and icons of apps that already run. [Nobody else may](../../system/orchestrator/FIREWALL.md#where-windows-come-from). Those who open
  something only say `from` and `screen`.
- The app gets it with the event that tells it what to do (`!activate`, `!open`, `!action`, `!share`, `!run`, `!detach`), or in the variable
  `BYO_TOKEN` if it is started for that. It puts it on the `app-window` that it makes, or on its `.activate` if it shows one that is
  there. Apps in Rust do nothing for that: `byo_kit::opening` adds it to the next window, once, unless someone does something else in
  the app before.
- There is no time limit. The window with the token is the one that was meant, whatever other windows the app opens in between.
- It is used up by its first window. If there were several `paths`, it counts for as many windows as those.
- A window without a token may still be guessed, as above, but the token isn't used up by that. One with a token is never guessed, so
  one that nobody knows does nothing.
- They are only in memory, at most 64. The oldest go first. Those of a program that has ended are kept until then, as another process of the app may
  show the window.
- `.activate` with `token` and `needs-token` does nothing if the token isn't known. `byo-wayland` uses that for apps that ask to
  come to the front.

Programs that don't use the protocol get it as `XDG_ACTIVATION_TOKEN` and `DESKTOP_STARTUP_ID`, see
[`WAYLAND.md`](../wayland/WAYLAND.md#what-becomes-what).

#### What was pressed

Whatever opens a window of another program should say where one has pressed. As it may be a panel that closes at once, that comes with the event:
`!press` of buttons, `!activate` of what was chosen in a menu, and `!open` of lists have `from="x y width height"`. For a menu, it is the button or
title that has opened it. Events of the pointer have the same in other props. With keys, there is none, and the window appears as usual.

In Rust, `byo_kit::opening::asked_by(props)` makes `seat` and `from` for `?launch` and `?open` from any of these events:

```rust
let mut wish = opening::asked_by(props);
wish.push(val("url", url));
self.ask("launch", "apps:byo-lexicon", &wish);
```

### As themes want it

`window-animation` in the `appearance` object says how windows appear and vanish:

| | |
|---|---|
| `zoom` | As described above. Windows that don't come from an icon fade, and start and end a little smaller |
| `fade` | The same, but these only fade |
| `glass` | They fade in while they get as large as they are, from 0.9 of that, and a bit lower at first, as if they were tilted. Closing them does the reverse. Minimized ones get smaller, and are gone halfway to the taskbar. Icons don't matter |
| `outlines` | Four outlines follow each other from the icon to the window, which is there when they are. Closing and minimizing it does the reverse. Without an icon, a window opens and closes at once, and it is always maximized at once |
| `minimize-outlines` | The same, but only for windows that are minimized or come back from that. Everything else happens at once |
| `title` | A title bar flies from the window to its button in the taskbar, and back, and to where a window is maximized. Windows open and close at once |
| `none` | Nothing moves |

With the last four, windows themselves never move by themselves. Outlines have the [opposite color](../../system/compositor/THEMES.md) of what is behind them. They and title bars are views in front of all windows (`flights.rs`), which nothing
depends on: whatever happens meanwhile, a window is where it would be without them. A second flight of the same window ends the first one. With
`reduced-motion`, `glass` is `fade`, and those with something that flies are `none`. Views can't be tilted, as only layers are in 3D, so `glass` only makes windows a bit
less high than wide on the way.

## The button for the size

It is “Maximize button” in Settings > Appearance, and `window-zoom` in the domain `appearance` and in themes:

| `window-zoom` | The button | With ⌥ (Alt) | Two clicks on the title |
|---|---|---|---|
| `full`, without a theme | Full screen | Maximizes | Maximize |
| `fill` | Maximizes | Full screen | Maximize |
| `fit` | [Fits the content](#zoom) | Full screen | Fit the content |

- The second time, a window is as before. In the full screen, the button always leaves that, as do two clicks on the title bar that comes
  at the top, and ⌃⌘F.
- With `full`, a window with a `parent` is only maximized, as it stays with that one, and one with a `max-width` or
  `max-height` gets as large as its content. `fixed` ones have no such button. With ⌥, those two never get the full screen either: they are
  maximized, or fit their content if they would be maximized otherwise.
- A window in the full screen has a [space](#spaces) for itself. One that is maximized stays in its space.

## Zoom

`.zoom`, which the menu Window has, makes a window as large as what is in it, so that as little as possible has to be scrolled,
and then as it was before. The app doesn't have to do anything for that: the compositor does the layout of the content once more
without anything that scrolls (`?measure` with `fit`, see [`INPUT.md`](../../system/compositor/INPUT.md)). The width only changes if
something is hidden at the right. If nothing scrolls, or the window has `zoom=fill`, it fills the screen instead,
as always with `window-zoom=fill`. Fill in the menu Window does that for all. See `zoom.rs`.

## For fingers

Windows in the full screen have a bar at the bottom, as there is nothing else of the desktop to touch then. It
does what one sees while the finger moves:

- Up shows all windows, which get smaller as the finger goes up.
- Sideways goes to the space there, which is next to this one. Where there is none, it only gives way a bit.

Whether it was far enough depends on where the finger would have come to rest, so a short and fast swipe is as good
as a long one. If it wasn't, everything goes back. The bar does nothing else, and fades if nobody has used
it for 3 seconds. See `swipe.rs`.

## On a phone

If the screen has `device=phone` (see [`PHONES.md`](../PHONES.md)), windows are something else on it. If no screen says what it is, `appearance` does. Apps still make the same objects, and get the same events.
It can change at any time. What a window was on the desktop is kept, so it gets its old place, size and `mode` back.

**Windows** fill the screen, without a frame, buttons or a shadow. `fixed` and the smallest size don't count for that. `!configure` has `device=phone`,
the size of the content, and `mode=maximized`, or `fullscreen` after `.fullscreen`, when the status bar is covered as well.

| The window | Its content |
|---|---|
| `decorations=overlay` | is as large as the screen. The status bar, the bar at the bottom and the keyboard are its [safe area](../../system/compositor/SAFE_AREAS.md): use `pt-safe`, `pb-safe` and so on |
| with a title bar otherwise | is between the status bar and the bar at the bottom, below a row with the title and a button for the menus of the app. Only the keyboard is a safe area |
| `decorations=none` | is there, too, but without that row |
| `fixed`, or a `picture` | is in the middle, and made smaller if it doesn't fit |

If the phone is on its side, content stays beside a camera (`left` and `right` of a `reserve` with `safe`), unless the window is in the full screen, and sheets are 640 px wide at most.

A keyboard never changes the size of a window, unless it is always there, as the screen ends above it then. The safe area at the bottom is as high as the keyboard or the bar, whichever is higher.

**Sheets** come from below, as wide as the screen and as high as what is in them, up to nearly all of it. The app says how high it wants to be with `height` or `fit-height`, as always, and is
asked for the width of the screen. All windows with a `parent` are one, also Settings or a color panel, and so is a question (`heading` and `fixed`) without one, if its app has
another window. All other windows are pages of their own. What is behind a sheet gets smaller and darker, unless the sheet is small and nothing waits for it.

One closes a sheet by pulling it down: by its grip, by whatever in it doesn't handle `!pointerdown`, or by a list that is at its top, as the `!scroll` that is left bubbles up. That is `!close`, which the app takes like
Cancel. If the window is still there after 700 ms, it comes back. `closable=false` only gives way.

**The bar at the bottom** is in front of everything, also of the keyboard (`order` 896000), but for menus:

- Up goes home. The window follows the finger, and shrinks into its icon.
- Up, and stop, shows all windows as cards. They can be moved to the side, tapped, and pushed up, which is `!close`.
  Two fingers on a touchpad move them, too, and push up the one below the pointer. A wheel goes from one to the next.
- Sideways goes to the window that was used before, and back.

Several phones have a home screen, cards and a bar each. Next to a desktop, the window at the front there is a small card at the edge, see [Handing over](#handing-over).

A finger can catch everything that still moves. The one place where the row of windows is drawn is `Pose` in `cards.rs`. `drag_sheet.rs` has the sheets, and `phone.rs` where windows are.

**Icons** are [`dock-place`](#panels) objects. One with `window` is for that window, and else one with `app` and no `window` for all windows of an app. If there is none, as
the icon is on another page of the home screen, the window fades.

```
+dock-place home-place-3 app=apps:org_byo_Notes x=20 y=100 width=60 height=60
```

There are no spaces, no minimized windows, tiles, corners of the screen or menu Window. `.minimize` goes home, `.maximize`, `.move`, `.resize` and `.tile` do nothing, and
`.show-windows` shows the cards.

## Without a desktop

`byo-windows --alone` is for a session with only one app, see [`PLATFORMS.md`](../../platforms/PLATFORMS.md). Each `app-window` is a real window of the system then, and apps
don't have to know: they make the same objects, and get the same events. Instead of a frame, there is a `native-window` around the content, which the compositor makes a
window with a `screen` of its own for. The code is in `alone.rs`.

```
+native-window app_-main-native title=Notes app-id=org.byo.Notes width=900 height=628 min-width=400 min-height=328 { … }
```

| Prop | |
|---|---|
| `width`, `height` | how large all of it should be, with the row for the menus. They only change if the app or the theme wants another size, or some time after people have changed it |
| `min-width`, `min-height`, `max-width`, `max-height`, `resizable=false` | as the app says |
| `parent`, `modal`, `sheet` | the `native-window` that a dialog belongs to, and what it is. One that isn't `modal` is a panel, such as for colors, which platforms can show above the others, with a smaller title bar |
| `minimizable=false` | for dialogs, and those whose `buttons` don't have it |
| `close-label` | what the button for closing is called, if the platform has no word for it itself |
| `decorations` | `overlay` if the buttons of the system are on top of the content, or `none` |

- `!resize width= height= state=` becomes `!configure`. The `state` is `normal`, `maximized`, `fullscreen` or `minimized`. The first three are the `mode`, which only changes once the
  compositor says so. `minimized` is a flag in `!configure`, and the size and `mode` stay.
- `safe-area` (top, right, bottom and left) and `safe-corners` (from the top left one clockwise) in `!resize` say what the platform has on top of the window, such as its
  buttons. Without them, that is nothing. The view with the content has them, without what is above it in the row for the menus, and so has `!configure`. On a phone, they count like the status bar.
- `!close` becomes `!close`, `!focus` `!activate`,
  and `!blur` `!configure` without `active`.
- `.minimize`, `.maximize`, `.fullscreen`, `.move`, `.resize` and `.activate` are passed on as `.minimize`, `.maximize`, `.fullscreen`, `.move`, `.resize edge=top-left` and
  `.raise`. `.unmaximize` and `.unfullscreen` are `.restore`. `.tile`, `.to-space` and `.to-screen` do nothing.
- Menus are in a row at the top of the window, unless `native-widgets` has `menu-bar`. If it has `menu-button` and the theme wants a button (`menu-bar-style=button`), a window gets
  the flag `menu-button`, and `!menu x= y= width= height=` says that someone has pressed it, and where it is in the content. With a row, `decorations=overlay` gets a title bar.
- A window has the flag `waiting` while a dialog that is a box in it has to be answered first. Its content is darker and covered then, so the platform does the same with what it has around that, such as
  a title and a menu bar.
- Sheets, panels and menus are drawn in the window that they belong to, as always. If `native-widgets` has `sheet`, sheets are windows with that flag, which the platform shows in its own way, as AppKit does. Themes with another `sheet-look` have windows for them anyway.
- On a phone, there is one `native-window`, `native`, and all windows are in it as [above](#on-a-phone), without a home screen, cards and the bar at the bottom. `!close` of it goes to the
  window that one sees, and `.minimize` to it.
- Spaces, the overview, snapping, the switcher, corners of the screen, flying windows and their keys aren't there. Nothing remembers where windows were but the system.

## Keys

| Key                   |                                       |
|-----------------------|---------------------------------------|
| Alt+Tab, Alt+Shift+Tab | The app that was used before, and others while Alt is held. Escape goes back |
| Alt+`                 | The next window of the app            |
| Super+Tab, Super+`    | All windows, or those of the app      |
| Ctrl+Super+left, right | Another space                         |
| Super+D               | Show the desktop, and back. Escape goes back, too |
| Alt+F4                | Close                                 |
| Super+arrows          | Maximize, restore, left and right half. Two after each other are for a quarter |
| Alt+Super and letters | The other places, with the letters from the table below. Ctrl+Alt is for menus of apps |
| Ctrl+Super+F          | Full screen, and back to the size before that |
| Super and dragging    | Move the window, wherever it is grabbed. It stays behind others |

If the `key-bindings` object has `style=mac`, which it does by default (see
[`SETTINGS.md`](../settings/SETTINGS.md)), these are different, and ⌘ is Super:

| Key                   |                                       |
|-----------------------|---------------------------------------|
| ⌘Tab, ⇧⌘Tab, ⌘`       | As with Alt, which works as well      |
| ⌃↑, ⌃↓                | All windows, or those of the app      |
| ⌃←, ⌃→                | Another space                         |
| ⌘F3                   | Show the desktop, and back. Escape goes back, too |
| ⌘M                    | Minimize                              |
| ⌘H                    | Minimize all windows of the app       |
| ⌘Q                    | [Quit](../apps/APPS.md#one-app-however-many-processes) the app |
| ⌃⌘F                   | Full screen, and back. Also F11 in apps on their own on Windows, GNOME and KDE |
| ⌃⌥ and arrows         | Maximize, restore, left and right half. Two after each other are for a quarter |
| ⌃⌥ and U, I, J, K     | Quarters                              |
| ⌃⌥ and D, F, G        | Thirds                                |
| ⌃⌥ and E, T           | Two thirds, at the left or right      |
| ⌃⌥C, ⌃⌥↩, ⌃⌥⌫         | Center, maximize, restore             |

⌘ with arrows is for moving in text then.
