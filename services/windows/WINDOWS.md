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
| `path`                      | The file that it shows. Its icon is next to the title, and can be dragged to a folder or another app |
| `width`, `height`           | Size of the content, without the frame                     |
| `min-width`, `min-height`, `max-width`, `max-height` | Limits for resizing               |
| `fixed`                     | It can't be resized                                        |
| `app-id`                    | The name of the app, as in `org.gnome.Calculator`          |
| `unlisted`                  | A flag: docks don't show it, as it belongs to the desktop itself |
| `icon`                      | An image, for apps that aren't [installed](../apps/APPS.md) |
| `parent`                    | The window that a dialog is about. It stays above that     |
| `modal`                     | The parent waits for it, so it gets the focus in its place |
| `sheet`                     | With a `parent`: it is a [sheet](#sheets)                  |
| `decorations=overlay`       | There is no title bar, unless a [theme](#themes) wants one. [Our buttons](#our-buttons-on-your-content) are on top of the content |
| `bar-height`                | With that: how high the part with the buttons is. 36 without it |
| `decorations=none`          | The app draws the frame itself                             |
| `controls`                  | With that: a place in it for our buttons, as `"x y width height"` |
| `buttons`                   | Which there are, if not all of `"close,minimize,maximize"` |
| `shape`                     | With `decorations=none`: `rect` if it fills its whole size, or `alpha` if it has the shape of what is drawn. It gets a shadow and an outline like that. Without it, the app draws its own |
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
- `max-width` and `max-height` are how large it can be to fit on the screen. A new window
  that is larger is asked to be smaller.
- `x` and `y` are where its content is on the screen.
- `radius` is that of the corners at the bottom, which the app has to round, or of all of them with
  `decorations=overlay`. `rounded-b-concentric` or `rounded-concentric` does that by itself.
- `mode` is `floating`, `maximized`, `fullscreen`, `left` or `right`.
- `active`, `resizing` and `minimized` are flags.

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
- It can't be moved, maximized or minimized by itself. That is done to its window instead.
- `max-height` in `!configure` is how much space there is below the bar. A sheet that is higher is asked to be smaller, and
  cut off there until it is.
- `title` is still what screen readers and so on know it as.
- If its parent isn't there, it is an ordinary window.

To change its size, such as for each step of an assistant, patch `width` and `height` in the same batch as what is in it:

```
@app-window ask height=320 { … }
```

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

## The menu Window

Every app has it, from [`byo-menus`](../menus/MENUS.md): Minimize, Zoom (as large as it can be, and back), Fill, Center, halves,
quarters and thirds, Restore, Full screen, other spaces, Close, tabs, Bring all to front, and a list of its windows. Those that are
minimized or in another space are in the list, too, and say so. `.activate` brings them back, or goes there. It is made of the objects
and [messages](#messages) on this page, so nothing here is only for that menu. Apps can
[add to it](../DESKTOP.md#edit-and-window).

## Our buttons on your content

Usually, there is a title bar above the content. That is right for apps that know nothing about
any of this, such as those for X11. With `decorations=overlay`, the content fills the whole
window, and our buttons are on top of it, so that they can be in the toolbar of the app:

```
+app-window files title="Files" width=800 height=500 decorations=overlay bar-height=44 {
  +view body class="w-full h-full flex-col rounded-concentric overflow-clip bg-surface" {
    +view bar class="w-full h-safe-top-or-11 px-safe-top-or-2 shrink-0"
    +view rest class="w-full flex-1 pb-safe"
  }
}
```

- How much they cover is the [safe area](../../system/compositor/SAFE_AREAS.md) of what is in the
  window. For apps that draw by themselves, it is in `!configure`, as `safe-area` and `safe-corners`.
  It changes with the mode, the settings and when someone starts to use touch, so don't count on
  any numbers.
- What the app does nothing with at the height of the buttons is for the window: it can be dragged
  there, and a double click makes it larger. Buttons of the app work as always.
- `title` is still there for docks and so on.

The buttons are three dots, until the pointer is there, or a finger touches them. Then they
become ×, ▽ and ○ on a tray, which is a [bubble](../../system/compositor/RELIEF.md#bubbles). The triangle points to the dock.

For fingers, there is a bar at the bottom as well. It moves the window. Tapping it opens the same
buttons, and those for the halves of the screen. If the window fills the screen, swiping up
minimizes it. Usually it is only there once someone has used touch.

`byo-settings write windows buttons right` puts the buttons on the other side, and `handle` is `auto`,
`always` or `never`, for the bar.

The button for the size has a menu with the full screen, halves and other desktops. It opens with the
second button of the pointer, by holding the first one, or by pointing at it for a second. The title
bar has the same menu, as does the strip with our buttons, if the content does nothing with that click.

## Themes

What frames look like is in classes such as `skin-titlebar`, which a theme can change (see
[`THEME.md`](../../system/compositor/THEME.md)). What there is, and where, is in these props of the `appearance` object. Without
them, everything is as described above:

| | |
|---|---|
| `titlebars=always` | Windows with `decorations=overlay` also have a title bar, above their content. Nothing is on top of that then, so its safe area is 0, and its toolbar is an ordinary row |
| `window-buttons=left`, `right` or `split` | Where the buttons are. With `split`, the one that closes the window is on the left, and the others on the right. It counts instead of the setting `buttons` |
| `window-title=center` or `left` | With `left`, the icon of the app is before the title |
| `window-signs=dots`, `squares` or `boxes` | `squares` are buttons with a line, a window and a cross, usually on the right. `boxes` have space between them, usually at both sides, with lines next to the title. Both always show what they do |
| `titlebar-height` | In pixels, from 16 (28 with dots) to 48. It is higher if larger text needs that |
| `window-button-width`, `window-button-height` | Of squares and boxes, from 11 to 24, and lower than the title bar. The signs in them are drawn for that size. One can hit a button up to 6 pixels next to it, and the space between two belongs to both |
| `window-frame-width`, `window-frame-top` | How wide the frame around windows is, and how high above the title bar, from 2 to 8 |

Sizes that are too small or too large get the closest one that works.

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
| `window-frame`, `window-frame-active` | the frame around it |
| `titlebar`, `titlebar-text`, `titlebar-lines`, each also with `-active` | the title bar |
| `window-button`, also with `-inactive`, `-hover` and `-pressed`; `window-sign`, `window-sign-inactive` | squares and boxes, and the lines in them |
| `window-tray`, `window-dot`, `window-dot-active` | the dots |
| `window-handle`, `window-handle-resting` | the bar at the bottom for fingers |
| `overview`, `overview-space` (`-current`, `-over`), `overview-new-space`, `overview-name` (`-current`), `overview-ring`, `overview-close`, `overview-mini`, `overview-title`, `overview-title-text` | the overview |
| `switcher`, `switcher-item`, `switcher-text`, the last two also with `-active` | the window switcher |
| `snap`, `snap-picker`, `snap-tile` (`-other`, `-chosen`) | what is shown when someone drags a window to an edge |
| `drag-file` | the file that someone drags out of a title bar |

## Other events

- `!close`: someone wants to close it. The app destroys the window, or asks first.
- `!activate`: it came to the front, or is new. The app gives the focus to something in it,
  with `.focus`, for the `seat` if there is one.

## Messages

Anyone can send these to a window: `.move`, `.resize edges=bottom-right`, `.maximize`,
`.unmaximize`, `.toggle-maximize`, `.tile to=left-third`, `.fullscreen`, `.unfullscreen`, `.minimize`, `.activate`
and `.close`.

`.tile` lets a window fill a part of the screen: `left`, `right`, `top`, `bottom`, `top-left`,
`top-right`, `bottom-left`, `bottom-right`, `left-third`, `center-third`, `right-third`,
`left-two-thirds`, `right-two-thirds` or `center`. That is its `mode` then. People get there with
[keys](#keys), with the menu Window, or by dragging it to an edge or a corner of the screen, which
shows what it will fill. Close to the middle of the top edge, there is a picker with layouts to drop
it on.

`.move` and `.resize` follow the pointer until its button is released, so they are for apps
that draw their own title bar: send them when it is pressed.

## Panels

A bar or dock that windows shouldn't cover makes an object that says how much space it
takes at the edges of the screen. Maximized windows stay out of it. Those that are
`fullscreen` cover the panels, which should have an `order` from 500000 to 599999.

```
+reserve dock bottom=64 dock
```

The flag `dock` is for the one that minimized windows go to. If it doesn't take any space, as it is
hidden, `side` says where it is: `left`, `top`, `right` or `bottom`. With the flag `always`, windows
don't cover the panel in the full screen either.

A dock can say where exactly each window goes, in pixels of the screen:

```
+dock-place place-3 window=notes-app:notes x=412 y=722 width=80 height=50 shows
```

With `shows`, the window doesn't fade there. It is drawn that small for as long as it is minimized, so
one still sees what happens in it. It has an `order` from 651000 to 652000, so what the dock draws over
it, or whatever should get clicks there, needs a higher one.

Where ours are is a setting. In the domain `dock`, `position` is `bottom`, `left` or `right`, `autohide`
hides the dock until the pointer is at that edge, and with `minimize-into-app`, windows that are minimized
are only in the icon of their app. In the domain `panel`, `hide` is `never`, `fullscreen` or `always`: when
the menu bar is only there if the pointer is at the top. Both can be reached like that in the full screen.

What has to be in front of everything, such as the candidates of an input method, should have
an `order` of more than 1000000.

There is a `window-info` for each window, for docks, task switchers and so on. An `app-window`
can't be observed, as this daemon draws something else in its place.

```
+window-info notes-app_-notes-info window=notes-app:notes title="Notes" app-id=org.notes
  mode=floating order=1010 active
```

`parent` is there for dialogs, `minimized` is a flag, and those with a higher `order` are in
front of others. If the app isn't a program of the orchestrator, such as those of Wayland, the
window says its process as `pid`. It can have an `icon` too, such as `$img(3)`, which docks show if
nobody knows the app. The [messages](#messages) go to the `window`: `.activate notes-app:notes`.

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

The flags `overview` and `desktop-shown` say what is shown now. The active window stays active while
the desktop is shown. As soon as another one is used, all of them are back.

`byo-panel` has a menu for this, and `byo-launcher` the menu of the dock and two
[entries](../apps/APPS.md#entries-that-send-a-message) among the apps, which can be kept in the dock.

Corners of the screen can do it, too. `corner-top-left`, `corner-top-right`, `corner-bottom-left` and
`corner-bottom-right` in the domain `windows` are `none`, `windows`, `app-windows` or `desktop`.

## How windows move

`left`, `top` and the size are where a window is. Everything that is seen on the way there, or
in the overview, is only `translate-x`, `translate-y`, `scale-x` and `scale-y`, so nothing has to be laid
out again (see `views.rs`). They are springs of the compositor, which go on from where they are if
there is a new target. People who want less motion see everything jump.

If a window gets another size at once, such as when it is maximized, it stays what it was until the
app has drawn that size, but at most for 250 ms. Then the new one starts as large as the old one was,
and grows (`morph.rs`).

## For fingers

If a window fills the screen, it follows a finger on the bar at the bottom from the first pixel, and
gets smaller around it:

- Up puts it away, and shows the desktop.
- Up, and staying there for a moment, shows the overview. At the left or right, the window fills that
  half instead, and one picks what goes into the other.
- To the right is the window that was used before, and to the left the one after it. All that fill the
  screen take part, also those that were put away.

What counts is where the finger would have come to rest, so a short and fast swipe is as good as a long
one. The window goes on with the speed that it had. Until it has arrived, one can grab it again, or
swipe on to the next one. The bar fades if nobody has used it for 3 seconds. See `swipe.rs`.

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
| ⌃⌘F                   | Full screen, and back                 |
| ⌃⌥ and arrows         | Maximize, restore, left and right half. Two after each other are for a quarter |
| ⌃⌥ and U, I, J, K     | Quarters. All of these with ⌃⌥ work in either style |
| ⌃⌥ and D, F, G        | Thirds                                |
| ⌃⌥ and E, T           | Two thirds, at the left or right      |
| ⌃⌥C, ⌃⌥↩, ⌃⌥⌫         | Center, maximize, restore             |

⌘ with arrows is for moving in text then.
